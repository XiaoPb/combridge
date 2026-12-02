import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  Button,
  Card,
  Descriptions,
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
  Gh3220ValidateReport,
} from '../../types/gh3220';
import { formatErrorMessage } from '../../utils/errorMessage';
import FactoryResultPanel, {
  type FactoryResultModel,
} from '../../components/device/parts/FactoryResultPanel';

const { Text, Paragraph } = Typography;

/**
 * GH3220 产测页（计划 G5-S2）。
 *
 * 与 GH3036 的差异（必须明示给用户）：
 * - 测项来自 `factory_config_GH3220.yaml`（可扩展的 9 类 type）
 * - 芯片配置来自厂商「功能配置工具」导出的 `.ini`，经 0xA1 下发
 * - 没有 GH3036 的 TEST1/TEST2 硬件噪声模式，噪声类测项在宿主侧统计
 * - CHIP UID 暂不支持（预留）
 */
const Gh3220FactoryTestTab: React.FC = () => {
  const { t } = useTranslation('gh3220');

  const [configPath, setConfigPath] = useState<string | null>(null);
  const [iniPath, setIniPath] = useState<string | null>(null);
  const [report, setReport] = useState<Gh3220ValidateReport | null>(null);
  const [iniPreview, setIniPreview] = useState<Gh3220ValidateReport | null>(null);
  const [running, setRunning] = useState(false);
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

  const refreshStatus = useCallback(async () => {
    try {
      const next = await gh3220Api.factoryTestStatus();
      setProgress(next);
      return next;
    } catch {
      return null;
    }
  }, []);

  const validate = useCallback(
    async (config: string, ini: string | null) => {
      try {
        const next = await gh3220Api.factoryTestValidateConfig(config, ini);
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
    await validate(selected, iniPath);
  };

  const pickIni = async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'INI', extensions: ['ini'] }],
    });
    if (typeof selected !== 'string') return;
    setIniPath(selected);
    try {
      setIniPreview(await gh3220Api.parseIni(selected));
    } catch (err) {
      setIniPreview(null);
      message.error(formatErrorMessage(err, t('factory.iniParseFailed')));
    }
    if (configPath) await validate(configPath, selected);
  };

  const handleStart = async () => {
    if (!configPath) {
      message.error(t('factory.pickConfigFirst'));
      return;
    }
    setError(null);
    setResult(null);
    setRunning(true);
    setProgress({ status: 'running', current: '', index: 0, total: 0, progress: 0, message: '' });

    pollTimer.current = window.setInterval(() => {
      void refreshStatus().then((next) => {
        if (next && (next.status === 'completed' || next.status === 'failed' || next.status === 'stopped')) {
          stopPolling();
        }
      });
    }, 800);

    try {
      const outcome = await gh3220Api.factoryTestStart(configPath, iniPath);
      setResult(outcome);
      if (outcome.overall === 'PASS') {
        message.success(t('factory.finishedPass'));
      } else {
        message.warning(t('factory.finishedFail'));
      }
    } catch (err) {
      setError(formatErrorMessage(err, t('factory.runFailed')));
    } finally {
      stopPolling();
      setRunning(false);
      void refreshStatus();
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

  const resultModel: FactoryResultModel | null = useMemo(() => {
    if (!result) return null;
    return {
      overall: result.overall,
      errorCode: result.errorCode,
      errorMessage: result.errorMessage,
      deviceInfo: result.deviceInfo,
      fwVersion: result.fwVersion,
      chipVersion: result.chipVersion,
      chipUid: result.chipUid,
      steps: result.steps.map((step) => ({
        name: step.name,
        kind: step.kind,
        enabled: step.enabled,
        pass: step.pass,
        message: step.message,
        unit: step.unit,
        samples: step.samples,
        channels: step.channels.map((channel) => ({
          channel: channel.channelIndex,
          value: channel.value,
          threshold: channel.thresholdDisplay,
          pass: channel.pass,
          description: channel.description,
        })),
      })),
    };
  }, [result]);

  const tableColumns: ColumnsType<{ name: string; detail: string }> = [
    { title: t('factory.iniSection'), dataIndex: 'name', width: 220 },
    { title: t('factory.iniCount'), dataIndex: 'detail' },
  ];

  const iniTableRows = (iniPreview?.iniTables ?? []).map((entry) => {
    const match = /^\[(.+?)\]\s*(.*)$/.exec(entry);
    return { name: match?.[1] ?? entry, detail: match?.[2] ?? '' };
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
              <Text style={{ width: 96, display: 'inline-block' }}>{t('factory.chipIni')}</Text>
              <Text code>{iniPath ?? t('factory.iniOptional')}</Text>
              <Button size="small" icon={<FolderOpenOutlined />} onClick={() => void pickIni()}>
                {t('factory.selectFile')}
              </Button>
              {iniPreview && (
                <Tag color={iniPreview.errors.length === 0 ? 'success' : 'warning'}>
                  {iniPreview.errors.length === 0 ? t('factory.parseOk') : t('factory.parseFailed')}
                </Tag>
              )}
            </Space>

            {iniPreview?.iniSummary && (
              <Descriptions size="small" column={1} bordered>
                <Descriptions.Item label={t('factory.productInfo')}>
                  {iniPreview.iniSummary}
                </Descriptions.Item>
              </Descriptions>
            )}

            {iniTableRows.length > 0 && (
              <Table
                size="small"
                pagination={false}
                rowKey="name"
                columns={tableColumns}
                dataSource={iniTableRows}
                title={() => t('factory.iniTables')}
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
                {report.iniWarnings.map((warning) => (
                  <Tag key={warning} color="gold">
                    {warning}
                  </Tag>
                ))}
              </Space>
            )}

            {error && <Alert type="error" showIcon message={t('factory.errorsPrefix')} description={<pre style={{ margin: 0, whiteSpace: 'pre-wrap' }}>{error}</pre>} />}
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
                disabled={running || !configPath}
                onClick={() => void handleStart()}
              >
                {t('factory.start')}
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
                  void refreshStatus();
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
              {progress && progress.total > 0 && (
                <Text type="secondary">
                  {progress.current} ({progress.index}/{progress.total})
                </Text>
              )}
              {progress?.message && <Text type="secondary">{progress.message}</Text>}
            </Space>
            <Progress
              percent={Math.round((progress?.progress ?? 0) * 100)}
              status={running ? 'active' : 'normal'}
              size="small"
            />
            {result?.csvPath && (
              <Paragraph copyable={{ text: result.csvPath }} style={{ margin: 0 }}>
                <Text type="secondary">{t('factory.resultCsv')}: </Text>
                <Text code>{result.csvPath}</Text>
              </Paragraph>
            )}
            {!configPath && !result && (
              <Empty
                image={Empty.PRESENTED_IMAGE_SIMPLE}
                description={
                  <Space direction="vertical" size={2}>
                    <Text>
                      <ExperimentOutlined /> {t('factory.pickConfigFirst')}
                    </Text>
                    <Text type="secondary" style={{ fontSize: 12 }}>
                      {t('factory.prereqHint')}
                    </Text>
                  </Space>
                }
              />
            )}
          </Space>
        </Card>

        <FactoryResultPanel result={resultModel} ns="gh3220" />
      </Space>
    </div>
  );
};

export default Gh3220FactoryTestTab;
