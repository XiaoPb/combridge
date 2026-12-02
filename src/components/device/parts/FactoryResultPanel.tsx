import React, { useMemo } from 'react';
import { Card, Collapse, Descriptions, Space, Table, Tag, Typography } from 'antd';
import type { ColumnsType } from 'antd/es/table';
import { CheckCircleOutlined, CloseCircleOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';

const { Text } = Typography;

/**
 * 产测结果面板（计划 G5-S1，两芯片共用）。
 *
 * 输入统一为 `FactoryRunResult` 形状：GH3220 后端直接产出；GH3036 由
 * `adaptGh3036Result` 把旧的 `FactoryTestResult` 映射过来，因此抽取本组件
 * 不改变 GH3036 的产测页行为。
 */
export interface FactoryChannelRow {
  channel: number;
  value: number | null;
  threshold: string;
  pass: boolean;
  description?: string | null;
}

export interface FactoryStepRow {
  name: string;
  kind?: string;
  enabled: boolean;
  pass: boolean;
  message: string;
  unit?: string | null;
  samples?: number;
  channels: FactoryChannelRow[];
}

export interface FactoryResultModel {
  overall: string;
  errorCode?: string | null;
  errorMessage?: string | null;
  deviceInfo: string;
  fwVersion?: string;
  chipVersion?: string;
  /** GH3220 暂无 UID：为空时显示「暂不支持（预留）」且不判失败 */
  chipUid?: string;
  steps: FactoryStepRow[];
}

export const FactoryResultPanel: React.FC<{
  result: FactoryResultModel | null;
  ns: string;
  /** 是否显示 chip_uid 行（两芯片都显示，GH3220 会显示预留说明） */
  showChipUid?: boolean;
}> = ({ result, ns, showChipUid = true }) => {
  const { t: tRoot } = useTranslation();
  const t = (key: string, options?: Record<string, unknown>) =>
    tRoot(key, { ns, defaultValue: key, ...options });

  const overall = result?.overall ?? '--';
  const overallPass = overall.toUpperCase() === 'PASS';

  const channelColumns: ColumnsType<FactoryChannelRow> = useMemo(
    () => [
      {
        title: t('factory.resultCols.channel', { defaultValue: 'CH / 字段' }),
        dataIndex: 'channel',
        width: 100,
        render: (channel: number) => <Text code>CH{channel}</Text>,
      },
      {
        title: t('factory.resultCols.value', { defaultValue: '实测值' }),
        dataIndex: 'value',
        render: (value: number | null, record: FactoryChannelRow & { unit?: string }) =>
          value === null ? '--' : `${trimNumber(value)}${record.unit ?? ''}`,
      },
      {
        title: t('factory.resultCols.threshold', { defaultValue: '判定条件' }),
        dataIndex: 'threshold',
        render: (threshold: string) => <Text type="secondary">{threshold}</Text>,
      },
      {
        title: t('factory.resultCols.result', { defaultValue: '结论' }),
        dataIndex: 'pass',
        width: 100,
        render: (pass: boolean) =>
          pass ? (
            <Tag color="success" icon={<CheckCircleOutlined />}>
              PASS
            </Tag>
          ) : (
            <Tag color="error" icon={<CloseCircleOutlined />}>
              FAIL
            </Tag>
          ),
      },
    ],
    [t]
  );

  if (!result) {
    return (
      <Card size="small" title={t('factory.resultTitle', { defaultValue: '产测结果' })}>
        <Text type="secondary">{t('factory.resultEmpty', { defaultValue: '尚未执行产测' })}</Text>
      </Card>
    );
  }

  return (
    <Card
      size="small"
      title={
        <Space size={8}>
          <span>{t('factory.resultTitle', { defaultValue: '产测结果' })}</span>
          <Tag color={overallPass ? 'success' : 'error'}>{overall}</Tag>
        </Space>
      }
    >
      <Descriptions size="small" column={2} bordered style={{ marginBottom: 8 }}>
        <Descriptions.Item label={t('factory.deviceInfo', { defaultValue: '设备信息' })} span={2}>
          <Text code>{result.deviceInfo || '--'}</Text>
        </Descriptions.Item>
        {result.fwVersion && (
          <Descriptions.Item label={t('factory.fwVersion', { defaultValue: '固件版本' })}>
            {result.fwVersion}
          </Descriptions.Item>
        )}
        {result.chipVersion && (
          <Descriptions.Item label={t('factory.chipVersion', { defaultValue: '芯片版本' })}>
            {result.chipVersion}
          </Descriptions.Item>
        )}
        {result.errorCode && (
          <Descriptions.Item label={t('factory.errorCode', { defaultValue: '错误码' })}>
            <Text type="danger">{result.errorCode}</Text>
          </Descriptions.Item>
        )}
        {showChipUid && (
          <Descriptions.Item label="CHIP UID">
            {result.chipUid ? (
              <Text code>{result.chipUid}</Text>
            ) : (
              <Text type="secondary">{t('factory.chipUidUnavailable')}</Text>
            )}
          </Descriptions.Item>
        )}
      </Descriptions>

      {result.errorMessage && (
        <Text type="danger" style={{ display: 'block', marginBottom: 8 }}>
          {result.errorMessage}
        </Text>
      )}

      <Collapse
        size="small"
        items={result.steps.map((step, index) => ({
          key: `${step.name}-${index}`,
          label: (
            <Space size={8}>
              <Tag color={step.pass ? 'success' : 'error'}>{step.pass ? 'PASS' : 'FAIL'}</Tag>
              <Text strong>{step.name}</Text>
              {step.kind && <Tag>{step.kind}</Tag>}
              {!step.enabled && <Tag color="default">{t('factory.disabled', { defaultValue: '未启用' })}</Tag>}
              <Text type="secondary">{step.message}</Text>
            </Space>
          ),
          children:
            step.channels.length > 0 ? (
              <Table<FactoryChannelRow>
                columns={channelColumns}
                dataSource={step.channels.map((c) => ({ ...c, unit: step.unit ?? '' }))}
                rowKey="channel"
                size="small"
                pagination={false}
              />
            ) : (
              <Text type="secondary">{step.message}</Text>
            ),
        }))}
      />
    </Card>
  );
};

/** 去掉多余的浮点尾零 */
export function trimNumber(value: number): string {
  if (!Number.isFinite(value)) return '--';
  if (Number.isInteger(value)) return String(value);
  return String(Math.round(value * 1000) / 1000);
}

export default FactoryResultPanel;
