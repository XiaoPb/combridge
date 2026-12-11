import React from 'react';
import { Card, Collapse, Descriptions, Space, Table, Tag, Typography, theme } from 'antd';
import type { ColumnsType } from 'antd/es/table';
import { CheckCircleOutlined, CloseCircleOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';

const { Text } = Typography;

/** 单通道测量（与后端 ChannelMeasurement 同构） */
export interface ChannelMeasurement {
  computedValue: number | null;
  deviceValue: number | null;
}

/**
 * 单通道判定明细（两芯片同构）。
 *
 * GH3036 由后端 `evaluationResult.channel_results` 提供；
 * GH3220 由 `Gh3220FactoryResult.evaluation` 提供。
 * 有了它，结果面板才能显示「这一通道为什么判 FAIL」。
 */
export interface ChannelEvaluationView {
  channelIndex: number;
  value: number | null;
  pass: boolean;
  /** 可读的阈值条件，如 `< 100 uV` / `∈[0, 1000] nA/mA` / `requires a reading` */
  thresholdDisplay: string;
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
  /**
   * 四个测量测项的逐通道判定明细。
   *
   * 可选：老数据/老后端没有这段时，面板退回到只显示通道数值。
   * 两芯片都提供了就会显示「阈值条件」与「判定」两列，做到前端无感。
   */
  channels?: Partial<Record<MeasureKey, ChannelEvaluationView[]>>;
  /** 各测量项的单位，用于表格里数值后面追加后缀 */
  units?: Partial<Record<MeasureKey, string>>;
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

/** 判定明细里的数值：缺测显示 `--`，否则最多 6 位小数并追加单位 */
function formatEvaluationValue(value: number | null, unit: string): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return '';
  const text = String(Math.round(value * 1_000_000) / 1_000_000);
  return unit ? `${text} ${unit}` : text;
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
  const { token } = theme.useToken();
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

  /**
   * 逐通道判定表：GH3036 与 GH3220 共用同一套列。
   *
   * 「阈值条件」列是产线排查"为什么判 FAIL"最直接的依据，
   * 对齐 GH3036 既有的呈现方式，两芯片不再各写一套。
   */
  const evaluationColumns: ColumnsType<{
    channel: number;
    value: string;
    threshold: string;
    pass: boolean;
  }> = [
    {
      title: t('factory.colChannel'),
      dataIndex: 'channel',
      width: 80,
      render: (channel: number) => <Text code>CH{channel}</Text>,
    },
    {
      title: t('factory.colValue'),
      dataIndex: 'value',
      width: 140,
      render: (value: string, record) => (
        <Text
          style={{
            color: record.pass ? token.colorText : token.colorError,
            fontWeight: 500,
          }}
        >
          {value || '--'}
        </Text>
      ),
    },
    {
      title: t('factory.colCondition'),
      dataIndex: 'threshold',
      render: (display: string) => (
        <Text code style={{ fontSize: 11 }}>
          {display}
        </Text>
      ),
    },
    {
      title: t('factory.colResult'),
      dataIndex: 'pass',
      width: 90,
      render: (pass: boolean) =>
        pass ? (
          <Tag color="success" icon={<CheckCircleOutlined />}>
            {t('factory.pass')}
          </Tag>
        ) : (
          <Tag color="error" icon={<CloseCircleOutlined />}>
            {t('factory.fail')}
          </Tag>
        ),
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
              const unit = result.units?.[key] ?? '';
              const evaluations = result.channels?.[key];
              // 有判定明细时用它（含阈值条件与逐通道 PASS/FAIL），否则退回通道数值
              if (evaluations && evaluations.length > 0) {
                const rows = evaluations.map((item) => ({
                  channel: item.channelIndex,
                  value: formatEvaluationValue(item.value, unit),
                  threshold: item.thresholdDisplay,
                  pass: item.pass,
                }));
                const failed = rows.filter((r) => !r.pass).length;
                return {
                  key: `measure-${key}`,
                  label: (
                    <Space size={8}>
                      <Text strong>{key}</Text>
                      {failed === 0 ? (
                        <Tag color="success" icon={<CheckCircleOutlined />}>
                          PASS
                        </Tag>
                      ) : (
                        <Tag color="error" icon={<CloseCircleOutlined />}>
                          FAIL · {failed}
                        </Tag>
                      )}
                      <Text type="secondary">
                        {rows.length - failed}/{rows.length} {t('factory.channelsWithData')}
                      </Text>
                    </Space>
                  ),
                  children: (
                    <Table
                      columns={evaluationColumns}
                      dataSource={rows}
                      rowKey="channel"
                      size="small"
                      pagination={false}
                    />
                  ),
                };
              }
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
