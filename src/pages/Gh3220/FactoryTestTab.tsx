import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  Button,
  Card,
  Empty,
  Progress,
  Space,
  Table,
  Tag,
  Typography,
  message,
} from 'antd';
import type { ColumnsType } from 'antd/es/table';
import {
  ExperimentOutlined,
  FolderOpenOutlined,
  PlayCircleOutlined,
  ReloadOutlined,
  StopOutlined,
} from '@ant-design/icons';
import { open } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { gh3220Api } from '../../api/gh3220';
import type {
  Gh3220FactoryProgress,
  Gh3220FactoryResult,
  Gh3220FactoryStatus,
  Gh3220ValidateReport,
} from '../../types/gh3220';
import { formatErrorMessage } from '../../utils/errorMessage';
import FactoryResultPanel, {
  type FactoryResultModel,
} from '../../components/device/parts/FactoryResultPanel';

const { Text, Paragraph } = Typography;

/** 终态：轮询可以停 */
const TERMINAL_STATUSES: Gh3220FactoryStatus[] = ['completed', 'failed', 'stopped'];

/**
 * GH3220 产测页（S7）。
 *
 * 内容与流程与 GH3036 一致：
 * Prepare→ChipInit→Uuid→BaseNoise→PpgNoise→Lpctr→**EnvironmentSwitch**→Lplctr→Cleanup
 *
 * GH3220 特有的输入：
 * - 卡控 YAML（`config/factory/factory_config_GH3220.yaml`）
 * - 测试配置目录（内含 Base_Noise / PPG_Noise / LPCTR / LPLCTR 四份 ini）
 */
const Gh3220FactoryTestTab: React.FC = () => {
  const { t } = useTranslation('gh3220');

  const [configPath, setConfigPath] = useState<string | null>(null);
  const [configDir, setConfigDir] = useState<string | null>(null);
  const [report, setReport] = useState<Gh3220ValidateReport | null>(null);
  /**
   * `running` 不再单独维护：它是 `progress.status` 的派生值。
   * 两个真相源会导致「点了中止但 UI 仍显示运行中」「切页签回来按钮全灰」等问题。
   */
  const [progress, setProgress] = useState<Gh3220FactoryProgress | null>(null);
  const [result, setResult] = useState<Gh3220FactoryResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** 本轮产测耗时（毫秒）：只在结果返回时冻结，不随重渲染变化 */
  const [durationMs, setDurationMs] = useState<number | null>(null);

  const pollTimer = useRef<number | null>(null);
  /** 组件是否仍挂载：避免卸载后 setState */
  const alive = useRef(true);
  /** 轮询请求是否在途：避免慢响应导致进度回跳 */
  const inFlight = useRef(false);

  const stopPolling = useCallback(() => {
    if (pollTimer.current !== null) {
      window.clearInterval(pollTimer.current);
      pollTimer.current = null;
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      stopPolling();
    };
  }, [stopPolling]);

  const statusOf = progress?.status;
  const waitingSwitch = statusOf === 'waiting_for_environment_switch';
  const running = statusOf === 'running' || waitingSwitch;
  const stopped = statusOf === 'stopped';

  /** 拉一次后端状态（带 catch 与在途去重） */
  const syncStatus = useCallback(async () => {
    if (inFlight.current) return null;
    inFlight.current = true;
    try {
      const next = await gh3220Api.factoryTestStatus();
      if (!alive.current) return null;
      setProgress(next);
      return next;
    } catch {
      // 设备断开 / 未托管时会 reject；不要让 interval 每秒刷未处理拒绝
      if (alive.current) stopPolling();
      return null;
    } finally {
      inFlight.current = false;
    }
  }, [stopPolling]);

  /**
   * 页签切回来时同步一次后端状态。
   *
   * `DevicePage` 按页签卸载重挂组件，若不同步，产测在后台停在
   * `waiting_for_environment_switch` 时用户回来会看到「继续」按钮不可用，
   * 却没有任何入口确认 —— 后端一直阻塞到超时。
   */
  useEffect(() => {
    void syncStatus().then((next) => {
      if (!next) return;
      if (next.status === 'running' || next.status === 'waiting_for_environment_switch') {
        void gh3220Api.factoryTestGetResult().then((r) => {
          if (alive.current && r) setResult(r);
        });
      } else {
        void gh3220Api.factoryTestGetResult().then((r) => {
          if (alive.current) setResult(r ?? null);
        });
      }
    });
    // 只在挂载时同步一次
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const validate = useCallback(
    async (config: string, dir: string) => {
      try {
        const next = await gh3220Api.factoryTestValidateConfig(config, dir);
        setReport(next);
        setError(next.errors.length > 0 ? next.errors.join('\n') : null);
        return next;
      } catch (err) {
        setError(formatErrorMessage(err, t('factory.validationFailed')));
        setReport(null);
        return null;
      }
    },
    [t]
  );

  const pickConfig = async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'YAML', extensions: ['yaml', 'yml'] }],
    });
    if (typeof selected !== 'string') return;
    setConfigPath(selected);
    if (configDir) await validate(selected, configDir);
  };

  const pickConfigDir = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected !== 'string') return;
    setConfigDir(selected);
    if (configPath) await validate(configPath, selected);
  };

  const handleStart = async () => {
    if (!configPath || !configDir) {
      message.error(t('factory.pickInputsFirst'));
      return;
    }
    setError(null);
    setResult(null);
    setDurationMs(null);
    setProgress({
      status: 'running',
      currentStep: '',
      progress: 0,
      message: '',
    });

    // 计时用 monotonic 时钟，且在结果返回时**冻结**：
    // 之前在渲染期用 Date.now() - result.timestamp 计算，导致产测结束后
    // 页面挂机时数字仍持续增长（挂 10 分钟显示 600s），用户会当成真实耗时。
    const startedAt = performance.now();

    pollTimer.current = window.setInterval(() => {
      void syncStatus().then((next) => {
        if (next && TERMINAL_STATUSES.includes(next.status)) {
          stopPolling();
        }
      });
    }, 500);

    try {
      const outcome = await gh3220Api.factoryTestStart(configPath, configDir);
      if (!alive.current) return;
      setResult(outcome);
      setDurationMs(performance.now() - startedAt);
      if (outcome.overallResult === 'PASS') {
        message.success(t('factory.finishedPass'));
      } else if (outcome.errorCode === 'FACTORY_BUSY') {
        message.warning(t('factory.busy'));
      } else {
        message.warning(t('factory.finishedFail'));
      }
    } catch (err) {
      if (alive.current) setError(formatErrorMessage(err, t('factory.runFailed')));
    } finally {
      stopPolling();
      await syncStatus();
    }
  };

  const handleStop = async () => {
    try {
      await gh3220Api.factoryTestStop();
      message.info(t('factory.stopRequested'));
      // 立刻反映「已请求中止」，不要让 UI 停在运行态直到本轮采集窗口结束
      setProgress((prev) => (prev ? { ...prev, status: 'stopped' } : prev));
    } catch (err) {
      message.error(formatErrorMessage(err, t('factory.runFailed')));
    }
  };

  const handleContinue = async () => {
    try {
      await gh3220Api.factoryTestContinue();
      message.success(t('factory.continueRequested'));
      // 状态由后端轮询回填，不在这里手工改
      await syncStatus();
    } catch (err) {
      message.error(formatErrorMessage(err, t('factory.runFailed')));
    }
  };

  const resultModel: FactoryResultModel | null = useMemo(() => {
    if (!result) return null;
    return {
      overallResult: result.overallResult,
      errorCode: result.errorCode,
      computeMode: result.computeMode,
      chipInitStatus: result.chipInitStatus,
      uuid: result.uuid,
      deviceInfo: result.deviceInfo,
      measurements: {
        base_noise: result.baseNoise,
        ppg_noise: result.ppgNoise,
        lpctr: result.lpctr,
        lplctr: result.lplctr,
      },
      steps: result.steps.map((s) => ({
        step: s.step,
        success: s.success,
        message: s.message,
      })),
      notes: result.notes,
      csvPath: result.csvPath,
    };
  }, [result]);

  const fileColumns: ColumnsType<{ test: string; file: string }> = [
    { title: t('factory.testItem'), dataIndex: 'test', width: 160 },
    { title: t('factory.configFile'), dataIndex: 'file' },
  ];

  const resolvedRows = (report?.resolvedFiles ?? []).map((entry) => {
    const [test, file] = entry.split(' → ');
    return { test, file: file ?? '' };
  });

  return (
    <div style={{ height: '100%', overflow: 'auto', padding: '8px 0' }}>
      <Space direction="vertical" size={8} style={{ width: '100%' }}>
        <Card size="small" title={t('factory.configTitle')}>
          <Space direction="vertical" size={8} style={{ width: '100%' }}>
            <Space wrap>
              <Text style={{ width: 96, display: 'inline-block' }}>{t('factory.testItems')}</Text>
              <Text code>{configPath ?? t('factory.notSelected')}</Text>
              <Button size="small" icon={<FolderOpenOutlined />} onClick={() => void pickConfig()}>
                {t('factory.selectFile')}
              </Button>
            </Space>
            <Space wrap>
              <Text style={{ width: 96, display: 'inline-block' }}>{t('factory.configDir')}</Text>
              <Text code>{configDir ?? t('factory.notSelected')}</Text>
              <Button size="small" icon={<FolderOpenOutlined />} onClick={() => void pickConfigDir()}>
                {t('factory.selectDir')}
              </Button>
            </Space>

            {resolvedRows.length > 0 && (
              <Table
                size="small"
                pagination={false}
                rowKey="test"
                columns={fileColumns}
                dataSource={resolvedRows}
                title={() => t('factory.resolvedFiles')}
              />
            )}

            {report && (
              <Space size={8} wrap>
                <Tag color="blue">
                  {t('factory.summary', {
                    total: report.totalTests,
                    enabled: report.enabledTests,
                  })}
                </Tag>
              </Space>
            )}

            {error && (
              <Alert
                type="error"
                showIcon
                message={t('factory.errorsPrefix')}
                description={
                  <pre style={{ margin: 0, whiteSpace: 'pre-wrap' }}>{error}</pre>
                }
              />
            )}
          </Space>
        </Card>

        <Card
          size="small"
          title={t('factory.runTitle')}
          extra={
            <Space>
              <Button
                size="small"
                type="primary"
                icon={<PlayCircleOutlined />}
                disabled={running || !configPath || !configDir}
                onClick={() => void handleStart()}
              >
                {t('factory.start')}
              </Button>
              {/*
                「继续」只在等待环境切换时出现，且**只出现在下方 Alert 里**。
                标题栏再放一个同样的主按钮会让用户犹豫点哪个。
              */}
              <Button
                size="small"
                danger
                icon={<StopOutlined />}
                disabled={!running}
                onClick={() => void handleStop()}
              >
                {t('factory.stop')}
              </Button>
              <Button
                size="small"
                icon={<ReloadOutlined />}
                onClick={() => {
                  void syncStatus();
                  void gh3220Api.factoryTestGetResult().then((r) => {
                    if (alive.current) setResult(r ?? null);
                  });
                }}
              >
                {t('factory.refresh')}
              </Button>
            </Space>
          }
        >
          <Space direction="vertical" size={6} style={{ width: '100%' }}>
            <Space size={8} wrap>
              <Tag
                color={
                  waitingSwitch ? 'warning' : running ? 'processing' : stopped ? 'default' : 'default'
                }
              >
                {t(`factory.status.${statusOf ?? 'idle'}`, {
                  defaultValue: statusOf ?? 'idle',
                })}
              </Tag>
              {progress?.currentStep && <Text type="secondary">{progress.currentStep}</Text>}
              {progress?.message && <Text type="secondary">{progress.message}</Text>}
            </Space>
            <Progress
              percent={Math.round((progress?.progress ?? 0) * 100)}
              // 等待人工操作时不能显示「还在跑」的流光动画
              status={running && !waitingSwitch ? 'active' : 'normal'}
              size="small"
              format={
                waitingSwitch
                  ? () => t('factory.waitingForSwitch')
                  : undefined
              }
            />
            {waitingSwitch && (
              <Alert
                type="warning"
                showIcon
                title={t('factory.envSwitchTitle')}
                description={t('factory.envSwitchHint')}
                action={
                  <Button size="small" type="primary" onClick={() => void handleContinue()}>
                    {t('factory.continue')}
                  </Button>
                }
              />
            )}
            {!configPath && !result && (
              <Empty
                image={Empty.PRESENTED_IMAGE_SIMPLE}
                description={
                  <Space direction="vertical" size={2}>
                    <Text>
                      <ExperimentOutlined /> {t('factory.pickInputsFirst')}
                    </Text>
                    <Text type="secondary" style={{ fontSize: 12 }}>
                      {t('factory.prereqHint')}
                    </Text>
                  </Space>
                }
              />
            )}
            {result && durationMs !== null && (
              <Paragraph style={{ margin: 0 }}>
                <Text type="secondary">{t('factory.runDuration')}: </Text>
                <Text>{(durationMs / 1000).toFixed(1)}s</Text>
              </Paragraph>
            )}
          </Space>
        </Card>

        <FactoryResultPanel result={resultModel} ns="gh3220" supportsUid={false} />
      </Space>
    </div>
  );
};

export default Gh3220FactoryTestTab;
