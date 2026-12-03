import React from 'react';
import { Card, Collapse, Descriptions, Space, Table, Tag, Typography } from 'antd';
import type { ColumnsType } from 'antd/es/table';
import { CheckCircleOutlined, CloseCircleOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';

const { Text } = Typography;

/** 单通道测量（与后端 ChannelMeasurement 同构） */
export interface ChannelMeasurement {
  computedValue: number | null;
  deviceValue: number | null;
}

/** 面板输入：与 GH3036 / GH3220 的产测结果同构 */
export interface FactoryResultModel {
  overallResult: string;
  errorCode?: string;
  computeMode?: 'mcu' | 'app';
  chipInitStatus?: number;
  /** 原始 UID 字节；具体字段布局由调用方显式指定。 */
  uuid?: number[];
  deviceInfo?: string;
  /** 四个测量测项的通道数据 */
  measurements: Partial<Record<MeasureKey, ChannelMeasurement[]>>;
  steps?: { step: string; success: boolean; message: string }[];
  notes?: string[];
  csvPath?: string | null;
}

export type MeasureKey = 'base_noise' | 'ppg_noise' | 'lpctr' | 'lplctr';

const MEASURE_KEYS: MeasureKey[] = ['base_noise', 'ppg_noise', 'lpctr', 'lplctr'];

/** 面板展示的测项顺序（与 GH3036 流程一致） */
const STEP_ORDER = [
  'prepare',
  'chip_init',
  'uuid',
  'base_noise',
  'ppg_noise',
  'lpctr',
  'environment_switch',
  'lplctr',
  'cleanup',
] as const;

function formatMeasurement(m: ChannelMeasurement): string {
  const value = m.computedValue ?? m.deviceValue;
  if (value === null || value === undefined) return '';
  if (!Number.isFinite(value)) return '';
  return Number.isInteger(value) ? String(value) : String(Math.round(value * 1000) / 1000);
}

/** GH3220 MCU UID 的前三个大端 u16 字段；原始字节同时保留供核对。 */
function uuidToWords(uuid: number[] | undefined): { productH: number; productL: number; chipId: number } | null {
  if (!uuid || uuid.length < 6 || !uuid.every(isByte)) return null;
  return {
    productH: (uuid[0] << 8) | uuid[1],
    productL: (uuid[2] << 8) | uuid[3],
    chipId: (uuid[4] << 8) | uuid[5],
  };
}

function hex4(v: number): string {
  return v.toString(16).toUpperCase().padStart(4, '0');
}

function isByte(value: number): boolean {
  return Number.isInteger(value) && value >= 0 && value <= 255;
}

function uuidToHex(uuid: number[] | undefined): string | null {
  if (!uuid?.length || !uuid.every(isByte)) return null;
  return uuid.map((b) => b.toString(16).toUpperCase().padStart(2, '0')).join('');
}

/**
 * 产测结果面板（S7，两芯片共用）。
 *
 * 与 GH3036 一致地展示：overall_result / error_code / compute_mode /
 * chip_init_status / uuid / 四个测项逐通道数值。
 */
export const FactoryResultPanel: React.FC<{
  result: FactoryResultModel | null;
  ns: string;
  /** 当前结果对应的芯片/模式是否支持读取 UID。 */
  supportsUid: boolean;
  uidFormat: 'bytes' | 'gh3220-mcu-words';
}> = ({ result, ns, supportsUid, uidFormat }) => {
  const { t: tRoot } = useTranslation();
  const t = (key: string, options?: Record<string, unknown>) =>
    tRoot(key, { ns, defaultValue: key, ...options });

  const columns: ColumnsType<{ channel: number; value: string }> = [
    {
      title: t('factory.colChannel'),
      dataIndex: 'channel',
      width: 80,
      render: (channel: number) => <Text code>CH{channel}</Text>,
    },
    {
      title: t('factory.colValue'),
      dataIndex: 'value',
      render: (value: string) => value || <Text type="secondary">--</Text>,
    },
  ];

  if (!result) {
    return (
      <Card size="small" title={t('factory.resultTitle')}>
        <Text type="secondary">{t('factory.resultEmpty')}</Text>
      </Card>
    );
  }

  const pass = result.overallResult?.toUpperCase() === 'PASS';
  const uuid = uuidToHex(result.uuid);
  const uuidWords = uidFormat === 'gh3220-mcu-words' ? uuidToWords(result.uuid) : null;
  // 未知步骤（后端将来新增）排到最后，而不是 indexOf 返回 -1 时排到最前
  const stepRank = (step: string) => {
    const index = STEP_ORDER.indexOf(step as (typeof STEP_ORDER)[number]);
    return index === -1 ? STEP_ORDER.length : index;
  };
  const orderedSteps = [...(result.steps ?? [])].sort(
    (a, b) => stepRank(a.step) - stepRank(b.step)
  );

  return (
    <Card
      size="small"
      title={
        <Space size={8}>
          <span>{t('factory.resultTitle')}</span>
          <Tag color={pass ? 'success' : 'error'}>{result.overallResult || '--'}</Tag>
        </Space>
      }
    >
      <Descriptions size="small" column={2} bordered style={{ marginBottom: 8 }}>
        {result.deviceInfo && (
          <Descriptions.Item label={t('factory.deviceInfo')} span={2}>
            <Text code>{result.deviceInfo}</Text>
          </Descriptions.Item>
        )}
        <Descriptions.Item label={t('factory.computeMode')}>
          <Tag>{result.computeMode ?? 'app'}</Tag>
        </Descriptions.Item>
        <Descriptions.Item label={t('factory.chipInitStatus')}>
          {result.chipInitStatus ?? '--'}
        </Descriptions.Item>
        <Descriptions.Item label="CHIP UID" span={2}>
          {uuidWords ? (
            <Space size={12} wrap>
              <Text code>productH=0x{hex4(uuidWords.productH)}</Text>
              <Text code>productL=0x{hex4(uuidWords.productL)}</Text>
              <Text code>chipId=0x{hex4(uuidWords.chipId)}</Text>
              <Text type="secondary" style={{ fontSize: 12 }}>
                raw: {uuid}
              </Text>
            </Space>
          ) : uuid ? (
            <Text code>{uuid}</Text>
          ) : (
            <Text type="secondary">{supportsUid ? '--' : t('factory.chipsReserved')}</Text>
          )}
        </Descriptions.Item>
        {result.errorCode && (
          <Descriptions.Item label={t('factory.errorCode')} span={2}>
            <Text type="danger">{result.errorCode}</Text>
          </Descriptions.Item>
        )}
        {result.csvPath && (
          <Descriptions.Item label={t('factory.resultCsv')} span={2}>
            <Text copyable={{ text: result.csvPath }} code style={{ fontSize: 12 }}>
              {result.csvPath}
            </Text>
          </Descriptions.Item>
        )}
      </Descriptions>

      {result.notes && result.notes.length > 0 && (
        <ul style={{ margin: '0 0 8px 16px', padding: 0 }}>
          {result.notes.map((note) => (
            <li key={note}>
              <Text type="secondary" style={{ fontSize: 12 }}>
                {note}
              </Text>
            </li>
          ))}
        </ul>
      )}

      <Collapse
        size="small"
        // 测量项的折叠 key 是 `measure-<name>`，这里必须与之对齐，否则默认展开不生效
        defaultActiveKey={MEASURE_KEYS.map((key) => `measure-${key}`)}
        items={[
          ...orderedSteps.map((step, index) => ({
            key: `step-${step.step}-${index}`,
            label: (
              <Space size={8}>
                <Tag color={step.success ? 'success' : 'error'} icon={
                  step.success ? <CheckCircleOutlined /> : <CloseCircleOutlined />
                }>
                  {step.success ? 'PASS' : 'FAIL'}
                </Tag>
                <Text strong>{step.step}</Text>
                <Text type="secondary">{step.message}</Text>
              </Space>
            ),
            children: <Text type="secondary">{step.message}</Text>,
          })),
          ...MEASURE_KEYS.filter((key) => (result.measurements[key] ?? []).length > 0).map(
            (key) => {
              const data = (result.measurements[key] ?? []).map((m, index) => ({
                channel: index,
                value: formatMeasurement(m),
              }));
              const measured = data.filter((d) => d.value !== '').length;
              return {
                key: `measure-${key}`,
                label: (
                  <Space size={8}>
                    <Text strong>{key}</Text>
                    <Text type="secondary">
                      {measured}/{data.length} {t('factory.channelsWithData')}
                    </Text>
                  </Space>
                ),
                children: (
                  <Table
                    columns={columns}
                    dataSource={data}
                    rowKey="channel"
                    size="small"
                    pagination={false}
                  />
                ),
              };
            }
          ),
        ]}
      />
    </Card>
  );
};

export default FactoryResultPanel;
