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
  Tooltip,
  Typography,
  message,
} from 'antd';
import type { ColumnsType } from 'antd/es/table';
import {
  ExperimentOutlined,
  FolderOpenOutlined,
  InfoCircleOutlined,
  PlayCircleOutlined,
  ReloadOutlined,
  StopOutlined,
} from '@ant-design/icons';
import { open } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { gh3220Api } from '../../api/gh3220';
import type {
  FactoryComputeMode,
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

/** GH3220 产测：模式以所选 YAML 的 compute_mode 为准；mcu 无需 ini 目录。 */
const Gh3220FactoryTestTab: React.FC = () => {
  const { t } = useTranslation('gh3220');

  const [configPath, setConfigPath] = useState<string | null>(null);
  const [configDir, setConfigDir] = useState<string | null>(null);
  // 对话框可能交错返回；回调必须使用最近已接受的完整输入，而非打开时的快照。
  const inputs = useRef<{ config: string | null; dir: string | null }>({ config: null, dir: null });
  const [report, setReport] = useState<Gh3220ValidateReport | null>(null);
  /** 后端状态与本地启动请求分别跟踪；请求结束前保持操作锁。 */
  const [progress, setProgress] = useState<Gh3220FactoryProgress | null>(null);
  const [result, setResult] = useState<Gh3220FactoryResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** 本轮产测耗时（毫秒）：只在结果返回时冻结，不随重渲染变化 */
  const [durationMs, setDurationMs] = useState<number | null>(null);

  const [starting, setStarting] = useState(false);
  const [validating, setValidating] = useState(false);
  const validationVersion = useRef(0);
  const resultVersion = useRef(0);
  const activeRun = useRef(false);

  const pollTimer = useRef<number | null>(null);
  /** 组件是否仍挂载：避免卸载后 setState */
  const alive = useRef(true);
  /** 轮询请求是否在途：避免慢响应导致进度回跳 */
  const inFlight = useRef(false);

  const computeMode: FactoryComputeMode | null = report?.computeMode ?? null;
  const isMcu = computeMode === 'mcu';
  /** 模式未知时既不要求 ini、也不跳过：按「配置要先校验通过」处理 */
  const modeKnown = computeMode !== null;

  /** 后端状态决定是否需要人工切换环境。 */
  const waitingSwitch = progress?.status === 'waiting_for_environment_switch';
  const running = starting || progress?.status === 'running' || waitingSwitch;
  const locked = running;
  const lockedRef = useRef(locked);
  lockedRef.current = locked;

  const loadResult = useCallback(async () => {
    const version = resultVersion.current;
    try {
      const next = await gh3220Api.factoryTestGetResult();
      if (alive.current && version === resultVersion.current && !activeRun.current) {
        setResult(next ?? null);
        setDurationMs(null);
      }
    } catch (err) {
      if (alive.current && version === resultVersion.current) {
        setError(formatErrorMessage(err, t('factory.runFailed')));
      }
    }
  }, [t]);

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

  /** 拉一次后端状态（带 catch 与在途去重） */
  const syncStatus = useCallback(async () => {
    if (inFlight.current) return null;
    inFlight.current = true;
    try {
      const version = resultVersion.current;
      const next = await gh3220Api.factoryTestStatus();
      if (!alive.current || version !== resultVersion.current) return null;
      setProgress(next);
      if (TERMINAL_STATUSES.includes(next.status) && !activeRun.current) {
        await loadResult();
      }
      return next;
    } catch {
      // 设备断开 / 未托管时会 reject；不要让 interval 每秒刷未处理拒绝
      if (alive.current) stopPolling();
      return null;
    } finally {
      inFlight.current = false;
    }
  }, [stopPolling, loadResult]);

  /**
   * 页签切回来时同步一次后端状态。
   *
   * `DevicePage` 按页签卸载重挂组件，若不同步，产测在后台停在
   * `waiting_for_environment_switch` 时用户回来会看到「继续」按钮不可用，
   * 却没有任何入口确认 —— 后端一直阻塞到超时。
   */
  useEffect(() => {
    void syncStatus().then((next) => {
      if (!alive.current || !next) return;
      if (next.status === 'idle') void loadResult();
      // 产测在后台仍在跑：恢复轮询，否则切回来按钮全可点，
      // 点「启动」只会拿到 FACTORY_BUSY
      if (
        next &&
        (next.status === 'running' || next.status === 'waiting_for_environment_switch') &&
        pollTimer.current === null
      ) {
        pollTimer.current = window.setInterval(() => {
          void syncStatus().then((s) => {
            if (s && TERMINAL_STATUSES.includes(s.status)) stopPolling();
          });
        }, 500);
      }
    });
    // 只在挂载时同步一次
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const validate = useCallback(
    async (config: string, dir: string | null) => {
      const version = ++validationVersion.current;
      setValidating(true);
      setReport(null);
      setError(null);
      try {
        const next = await gh3220Api.factoryTestValidateConfig(config, dir ?? '');
        if (!alive.current || version !== validationVersion.current) return null;
        setReport(next);
        setError(next.errors.length > 0 ? next.errors.join('\n') : null);
        return next;
      } catch (err) {
        if (!alive.current || version !== validationVersion.current) return null;
        setError(formatErrorMessage(err, t('factory.validationFailed')));
        setReport(null);
        return null;
      } finally {
        if (alive.current && version === validationVersion.current) setValidating(false);
      }
    },
    [t]
  );

  const pickConfig = async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'YAML', extensions: ['yaml', 'yml'] }],
    });
    if (!alive.current || typeof selected !== 'string' || lockedRef.current) return;
    // 对话框返回时重新检查锁，避免等待选择期间任务已启动。
    resultVersion.current += 1;
    inputs.current.config = selected;
    setConfigPath(selected);
    setResult(null);
    setDurationMs(null);
    await validate(selected, inputs.current.dir);
  };

  const pickConfigDir = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (!alive.current || typeof selected !== 'string' || lockedRef.current) return;
    inputs.current.dir = selected;
    setConfigDir(selected);
    if (inputs.current.config) await validate(inputs.current.config, selected);
  };

  /** 能否启动：配置必须有且已校验出模式；app 模式还必须选好 ini 目录 */
  const canStart = !!configPath && !validating && report?.errors.length === 0 && modeKnown && (isMcu || !!configDir);

  const handleStart = async () => {
    if (lockedRef.current || activeRun.current || !canStart) return;
    if (!configPath) return;

    activeRun.current = true;
    lockedRef.current = true;
    resultVersion.current += 1;
    setStarting(true);
    setError(null);
    setResult(null);
    setDurationMs(null);
    setProgress({
      status: 'running',
      currentStep: '',
      progress: 0,
      message: '',
    });

    // 用 monotonic 时钟测量当前启动请求，收到结果后冻结耗时。
    const startedAt = performance.now();

    pollTimer.current = window.setInterval(() => {
      void syncStatus().then((next) => {
        if (next && TERMINAL_STATUSES.includes(next.status)) {
          stopPolling();
        }
      });
    }, 500);

    try {
      const outcome = await gh3220Api.factoryTestStart(configPath, configDir ?? '');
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
      if (alive.current) {
        await syncStatus();
        setStarting(false);
      }
      activeRun.current = false;
    }
  };

  const handleStop = async () => {
    try {
      await gh3220Api.factoryTestStop();
      if (!alive.current) return;
      message.info(t('factory.stopRequested'));
      // 请求中止后继续等待后端终态，避免旧任务尚未退出就再次启动。
      await syncStatus();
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
        <Card
          size="small"
          title={t('factory.configTitle')}
          extra={
            // 只读展示，不做成开关：模式来自 YAML，做成能拨的开关会让人
            // 以为「拨了但没生效」。要换模式就换一份 YAML。
            <Tooltip title={t('factory.modeHint')}>
              <Space size={6}>
                <Text type="secondary">{t('factory.computeMode')}</Text>
                <Tag color={modeKnown ? (isMcu ? 'purple' : 'blue') : 'default'}>
                  {modeKnown ? (isMcu ? t('factory.modeMcu') : t('factory.modeApp')) : '--'}
                </Tag>
                <InfoCircleOutlined />
              </Space>
            </Tooltip>
          }
        >
          <Space direction="vertical" size={8} style={{ width: '100%' }}>
            <Space wrap>
              <Text style={{ width: 96, display: 'inline-block' }}>{t('factory.testItems')}</Text>
              <Text code>{configPath ?? t('factory.notSelected')}</Text>
              <Button size="small" disabled={locked} icon={<FolderOpenOutlined />} onClick={() => void pickConfig()}>
                {t('factory.selectFile')}
              </Button>
            </Space>

            <Space wrap>
              <Text style={{ width: 96, display: 'inline-block' }}>{t('factory.configDir')}</Text>
              {isMcu ? (
                <Text type="secondary">{t('factory.mcuNeedsNoDir')}</Text>
              ) : (
                <>
                  <Text code>{configDir ?? t('factory.notSelected')}</Text>
                  <Button
                    size="small"
                    icon={<FolderOpenOutlined />}
                    disabled={locked}
                    onClick={() => void pickConfigDir()}
                  >
                    {t('factory.selectDir')}
                  </Button>
                </>
              )}
            </Space>

            <Space size={8} wrap>
              {report && (
                <Tag color="blue">
                  {t('factory.summary', {
                    total: report.totalTests,
                    enabled: report.enabledTests,
                  })}
                </Tag>
              )}
            </Space>

            {isMcu && <Alert type="info" showIcon message={t('factory.mcuHint')} />}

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

            {error && (
              <Alert
                type="error"
                showIcon
                message={t('factory.errorsPrefix')}
                description={<pre style={{ margin: 0, whiteSpace: 'pre-wrap' }}>{error}</pre>}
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
                disabled={running || !canStart}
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
                  void syncStatus().then((next) => {
                    if (next?.status === 'idle') void loadResult();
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
                  waitingSwitch ? 'warning' : running ? 'processing' : 'default'
                }
              >
                {t(`factory.status.${progress?.status ?? 'idle'}`, {
                  defaultValue: progress?.status ?? 'idle',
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
              format={waitingSwitch ? () => t('factory.waitingForSwitch') : undefined}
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

        <FactoryResultPanel
          result={resultModel}
          ns="gh3220"
          supportsUid={result?.computeMode === 'mcu'}
          uidFormat={result?.computeMode === 'mcu' ? 'gh3220-mcu-words' : 'bytes'}
        />
      </Space>
    </div>
  );
};

export default Gh3220FactoryTestTab;
