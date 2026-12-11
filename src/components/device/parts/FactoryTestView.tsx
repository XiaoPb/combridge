import React, { useEffect, useState } from 'react';
import {
  Alert,
  Button,
  Card,
  Col,
  Divider,
  Empty,
  Modal,
  Progress,
  Row,
  Space,
  Tag,
  Typography,
  theme,
} from 'antd';
import {
  DownloadOutlined,
  FolderOpenOutlined,
  PlayCircleOutlined,
  ReloadOutlined,
  StopOutlined,
} from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { message } from 'antd';

import FactoryResultPanel from './FactoryResultPanel';
import {
  FACTORY_STATUS_COLOR,
  FACTORY_STATUS_TEXT_KEY,
  progressStatus,
  type ConfigFieldSpec,
  type FactoryTestAdapter,
} from './factoryAdapter';
const { Text } = Typography;

/** 逐 ini 文件状态的展示顺序与标签（与后端四测项一致） */
const INI_FILE_ORDER = ['base_noise', 'ppg_noise', 'lpctr', 'lplctr'] as const;

/**
 * 产测页共享视图（计划：gh3220-factory-ui-parity-plan 阶段 2）。
 *
 * 两芯片共用同一份布局：配置卡片 → 运行卡片 → 结果面板 → 环境切换弹窗。
 * 芯片差异全部通过 `FactoryTestAdapter` 注入，**本文件不出现任何芯片判断**。
 */
const FactoryTestView: React.FC<{ adapter: FactoryTestAdapter }> = ({ adapter }) => {
  const { token } = theme.useToken();
  const { t: tRoot } = useTranslation();
  const t = (key: string, options?: Record<string, unknown>) =>
    tRoot(key, { ns: adapter.ns, defaultValue: key, ...options });

  const [showEnvSwitchModal, setShowEnvSwitchModal] = useState(false);
  /** 正在获取配置的字段 key（用于按钮 loading） */
  const [fetching, setFetching] = useState<string | null>(null);
  const { progress, validation } = adapter;
  const waitingSwitch = progress.status === 'waiting_for_environment_switch';

  /** 从仓库下载配置；失败时把后端给的原因完整显示出来（含手动放置提示） */
  const handleFetch = async (field: ConfigFieldSpec) => {
    if (!field.onFetch) return;
    setFetching(field.key);
    try {
      const path = await field.onFetch();
      if (path) message.success(t('factory.fetchConfigOk'));
    } catch (err) {
      const text =
        err instanceof Error
          ? err.message
          : typeof err === 'string'
            ? err
            : JSON.stringify(err);
      message.error(`${t('factory.fetchConfigFailed')}: ${text}`, 8);
    } finally {
      setFetching(null);
    }
  };

  // 进入等待点自动弹窗；离开等待点自动收起（两芯片一致）
  useEffect(() => {
    if (waitingSwitch) setShowEnvSwitchModal(true);
    else setShowEnvSwitchModal(false);
  }, [waitingSwitch]);

  const handleContinue = async () => {
    setShowEnvSwitchModal(false);
    await adapter.confirmEnvironmentSwitch();
  };

  const cardStyle: React.CSSProperties = {
    background: token.colorBgContainer,
    borderRadius: token.borderRadius,
  };

  const renderConfigField = (field: ConfigFieldSpec) => {
    if (field.kind === 'info') {
      return (
        <div key={field.key}>
          <Text type="secondary" style={{ fontSize: 12 }}>
            {field.value || (field.hintKey ? t(field.hintKey) : null)}
          </Text>
        </div>
      );
    }
    return (
      <Space key={field.key} wrap>
        <Text style={{ width: 96, display: 'inline-block' }}>{t(field.labelKey)}</Text>
        <Space.Compact style={{ flex: 1, maxWidth: 520 }}>
          <Text code style={{ flex: 1, overflow: 'hidden', textOverflow: 'ellipsis' }}>
            {field.value || t('factory.notSelected')}
          </Text>
          <Button
            size="small"
            icon={<FolderOpenOutlined />}
            disabled={field.disabled}
            onClick={() => void field.onSelect?.()}
          >
            {/* 按钮永远用动作文案（「选择/浏览」），与左侧字段标签区分开 */}
            {t(field.actionKey ?? 'factory.browse')}
          </Button>
          {field.onFetch && (
            <Button
              size="small"
              icon={<DownloadOutlined />}
              disabled={field.disabled || fetching === field.key}
              loading={fetching === field.key}
              onClick={() => void handleFetch(field)}
            >
              {t(field.fetchKey ?? 'factory.fetchConfig')}
            </Button>
          )}
        </Space.Compact>
        {field.hintKey && (
          <Text type="secondary" style={{ fontSize: 12 }}>
            {t(field.hintKey)}
          </Text>
        )}
      </Space>
    );
  };

  const iniEntries = validation?.iniFiles
    ? INI_FILE_ORDER.map((key) => ({
        key,
        file: validation.iniFiles?.[key] ?? null,
      }))
    : [];

  return (
    <div style={{ height: '100%', overflow: 'auto', padding: '8px 0' }}>
      <Row gutter={[8, 8]}>
        <Col span={24}>
          <Card
            size="small"
            title={t(adapter.configTitleKey)}
            extra={
              adapter.modeTag ? (
                <Space size={6}>
                  <Text type="secondary">{t('factory.computeMode')}</Text>
                  <Tag color={adapter.modeTag.color}>{t(adapter.modeTag.labelKey)}</Tag>
                </Space>
              ) : null
            }
            style={cardStyle}
          >
            <Space direction="vertical" size={8} style={{ width: '100%' }}>
              {adapter.configFields().map(renderConfigField)}

              {iniEntries.length > 0 && (
                <>
                  <Divider style={{ margin: '4px 0' }} />
                  <div>
                    <Text type="secondary" style={{ fontSize: 12, marginRight: 8 }}>
                      {t('factory.configStatus')}:
                    </Text>
                    <Space size={4}>
                      {iniEntries.map((entry) => (
                        <Tag key={entry.key} color={entry.file ? 'success' : 'error'}>
                          {entry.file ? '✓' : '✗'} {entry.key}
                        </Tag>
                      ))}
                    </Space>
                  </div>
                </>
              )}

              {(validation?.summary || (validation?.resolvedFiles?.length ?? 0) > 0) && (
                <Space size={8} wrap>
                  {validation?.summary && <Tag color="blue">{validation.summary}</Tag>}
                  {validation?.resolvedFiles?.map((file) => (
                    <Tag key={file}>{file}</Tag>
                  ))}
                </Space>
              )}

              {(validation?.errors.length ?? 0) > 0 && (
                <Alert
                  type="error"
                  showIcon
                  message={t('factory.errorsPrefix')}
                  description={
                    <pre style={{ margin: 0, whiteSpace: 'pre-wrap' }}>
                      {validation?.errors.join('\n')}
                    </pre>
                  }
                />
              )}
            </Space>
          </Card>
        </Col>

        <Col span={24}>
          <Card
            size="small"
            title={
              <Space>
                <span>{t(adapter.runTitleKey)}</span>
                <Tag color={FACTORY_STATUS_COLOR[progress.status]}>
                  {t(FACTORY_STATUS_TEXT_KEY[progress.status])}
                </Tag>
              </Space>
            }
            extra={
              <Space>
                <Button
                  size="small"
                  type="primary"
                  icon={<PlayCircleOutlined />}
                  disabled={adapter.running || !adapter.canStart}
                  onClick={() => void adapter.start()}
                >
                  {t('factory.start')}
                </Button>
                <Button
                  size="small"
                  danger
                  icon={<StopOutlined />}
                  disabled={!adapter.running}
                  onClick={() => void adapter.stop()}
                >
                  {t('factory.stop')}
                </Button>
                <Button
                  size="small"
                  icon={<ReloadOutlined />}
                  onClick={() => void adapter.refresh()}
                >
                  {t('factory.refresh')}
                </Button>
              </Space>
            }
            style={cardStyle}
          >
            <Space direction="vertical" size={6} style={{ width: '100%' }}>
              <Space size={8} wrap>
                {progress.currentStep && (
                  <Text type="secondary">{progress.currentStep}</Text>
                )}
                {progress.message && <Text type="secondary">{progress.message}</Text>}
                {adapter.durationMs !== null && (
                  <Text type="secondary">
                    {t('factory.runDuration')}: {(adapter.durationMs / 1000).toFixed(1)}s
                  </Text>
                )}
              </Space>
              <Progress
                percent={Math.round((progress.progress ?? 0) * 100)}
                status={progressStatus(progress.status)}
                size="small"
                format={waitingSwitch ? () => t('factory.waitingForSwitch') : undefined}
              />
              {waitingSwitch && (
                <Alert
                  type="warning"
                  showIcon
                  message={t('factory.envSwitchTitle')}
                  description={t('factory.envSwitchHint')}
                />
              )}
              {!adapter.running &&
                !adapter.result &&
                progress.status === 'idle' &&
                !validation?.valid && (
                  <Empty
                    image={Empty.PRESENTED_IMAGE_SIMPLE}
                    description={
                      <Text type="secondary" style={{ fontSize: 12 }}>
                        {t('factory.prereqHint')}
                      </Text>
                    }
                  />
                )}
            </Space>
          </Card>
        </Col>

        <Col span={24}>
          <FactoryResultPanel
            result={adapter.result}
            ns={adapter.ns}
            supportsUid={adapter.supportsUid}
            uidFormat={adapter.uidFormat}
          />
        </Col>
      </Row>

      {/* 环境切换弹窗：遮罩不可点关闭，必须显式「确认已切换 / 取消」 */}
      <Modal
        open={showEnvSwitchModal && waitingSwitch}
        title={t('factory.envSwitchTitle')}
        onOk={() => void handleContinue()}
        onCancel={() => setShowEnvSwitchModal(false)}
        okText={t('factory.envSwitchConfirm')}
        cancelText={t('commands.cancel')}
        maskClosable={false}
      >
        <Text>{t('factory.envSwitchHint')}</Text>
      </Modal>
    </div>
  );
};

export default FactoryTestView;
