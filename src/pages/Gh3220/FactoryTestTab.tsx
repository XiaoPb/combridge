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
  SwapOutlined,
} from '@ant-design/icons';
import { open } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { gh3220Api } from '../../api/gh3220';
import type {
  Gh3220FactoryProgress,
  Gh3220FactoryResult,
  Gh3220ValidateReport,
} from '../../types/gh3220';
import { formatErrorMessage } from '../../utils/errorMessage';
import FactoryResultPanel, {
  type FactoryResultModel,
} from '../../components/device/parts/FactoryResultPanel';

const { Text, Paragraph } = Typography;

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
  const [running, setRunning] = useState(false);
  const [waitingSwitch, setWaitingSwitch] = useState(false);
  const [progress, setProgress] = useState<Gh3220FactoryProgress | null>(null);
  const [result, setResult] = useState<Gh3220FactoryResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const pollTimer = useRef<number | null>(null);

  const stopPolling = useCallback(() => {
    if (pollTimer.current !== null) {
      window.clearInterval(pollTimer.current);
      pollTimer.current = null;
    }
  }, []);

  useEffect(() => stopPolling, [stopPolling]);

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
    setRunning(true);
    setWaitingSwitch(false);
    setProgress({
      status: 'running',
      currentStep: '',
      progress: 0,
      message: '',
    });

    pollTimer.current = window.setInterval(() => {
      void gh3220Api.factoryTestStatus().then((next) => {
        setProgress(next);
        setWaitingSwitch(next.status === 'waiting_for_environment_switch');
        if (
          next.status === 'completed' ||
          next.status === 'failed' ||
          next.status === 'stopped'
        ) {
          stopPolling();
        }
      });
    }, 500);

    try {
      const outcome = await gh3220Api.factoryTestStart(configPath, configDir);
      setResult(outcome);
      if (outcome.overallResult === 'PASS') {
        message.success(t('factory.finishedPass'));
      } else {
        message.warning(t('factory.finishedFail'));
      }
    } catch (err) {
      setError(formatErrorMessage(err, t('factory.runFailed')));
    } finally {
      stopPolling();
      setRunning(false);
      setWaitingSwitch(false);
      void gh3220Api.factoryTestStatus().then(setProgress);
    }
  };

  const handleStop = async () => {
    try {
      await gh3220Api.factoryTestStop();
      message.info(t('factory.stopRequested'));
    } catch (err) {
      message.error(formatErrorMessage(err, t('factory.runFailed')));
    }
  };

  const handleContinue = async () => {
    try {
      await gh3220Api.factoryTestContinue();
      setWaitingSwitch(false);
      message.success(t('factory.continueRequested'));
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
              <Button
                size="small"
                icon={<SwapOutlined />}
                disabled={!waitingSwitch}
                onClick={() => void handleContinue()}
              >
                {t('factory.continue')}
              </Button>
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
                  void gh3220Api.factoryTestStatus().then(setProgress);
                  void gh3220Api.factoryTestGetResult().then((r) => setResult(r ?? null));
                }}
              >
                {t('factory.refresh')}
              </Button>
            </Space>
          }
        >
          <Space direction="vertical" size={6} style={{ width: '100%' }}>
            <Space size={8} wrap>
              <Tag color={running ? 'processing' : 'default'}>
                {(progress?.status ?? 'idle').toUpperCase()}
              </Tag>
              {progress?.currentStep && <Text type="secondary">{progress.currentStep}</Text>}
              {progress?.message && <Text type="secondary">{progress.message}</Text>}
            </Space>
            <Progress
              percent={Math.round((progress?.progress ?? 0) * 100)}
              status={running ? 'active' : 'normal'}
              size="small"
            />
            {waitingSwitch && (
              <Alert
                type="warning"
                showIcon
                message={t('factory.envSwitchTitle')}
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
            {result && (
              <Paragraph style={{ margin: 0 }}>
                <Text type="secondary">{t('factory.runDuration')}: </Text>
                <Text>{((Date.now() - result.timestamp) / 1000).toFixed(1)}s</Text>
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
