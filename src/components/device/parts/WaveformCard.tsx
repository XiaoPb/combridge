import React, { useMemo, useState, type ReactNode } from 'react';
import { Button, Card, Empty, InputNumber, Select, Space, Tooltip, Typography } from 'antd';
import { ClearOutlined, ClockCircleOutlined, PlayCircleOutlined, SettingOutlined, StopOutlined } from '@ant-design/icons';
const { Text } = Typography;

import MultiLineChart from '../../../pages/Waveform/MultiLineChart';
import type { ChartGroupConfig } from '../../../pages/Waveform/chartGroup';
import { customOption, customValue } from '../../../constants/gh3220Functions';

/** 标题栏下拉项 */
export interface WaveformSelectOption {
  value: string;
  label: string;
}

/** 数字输入项（时长 / 采样率） */
export interface WaveformNumberField {
  value: number;
  onChange: (next: number) => void;
  min: number;
  max: number;
  unit: string;
  tooltip: string;
  /**
   * 可选：常用档位下拉（选「自定义…」后展开数值输入）。
   * 不传则退化为纯数值输入（GH3036 的既有外观）。
   */
  presets?: WaveformSelectOption[];
}

/**
 * 共用波形卡片（本轮抽取）。
 *
 * 两个芯片的波形卡片此前是两份平行实现（`Gh3036WaveformArea` /
 * `Gh3220WaveformCard`），除了下拉项不同以外骨架完全一致。这里把骨架抽出来，
 * 各芯片只需要通过 `props` 描述「有哪些下拉、数据从哪来」。
 *
 * 标题栏布局（与 GH3036 既有外观一致）：
 *
 * ```text
 * 数据监视          ⏱ 时长  ⚙ 采样率  [模式下拉]  [功能下拉]  [附加操作…]  [清除]
 * ```
 *
 * `extraLeading` 用于把芯片专属的采集控制（如 GH3220 的开始/停止采样）插到
 * 下拉之前，这样监控页就不再需要额外一张工具条卡片。
 */
export interface WaveformCardProps {
  title: string;
  duration: WaveformNumberField;
  sampleRate: WaveformNumberField;
  /** 第一组下拉（GH3036: ipd/rawdata；GH3220: raw/agc），可省略 */
  modeSelect?: {
    value: string;
    onChange: (next: string) => void;
    options: WaveformSelectOption[];
    width?: number;
    ariaLabel?: string;
  };
  /** 功能下拉 */
  functionSelect: {
    value: number | null;
    onChange: (next: number) => void;
    options: { value: number; label: string }[];
    placeholder: string;
    emptyHint: string;
    width?: number;
    ariaLabel?: string;
  };
  /** 插在下拉之前的芯片专属控件（如采集开始/停止） */
  extraLeading?: ReactNode;
  onClear: () => void;
  /** 文本由调用方传入，避免在共用组件里做动态命名空间查找 */
  clearLabel: string;
  emptyLabel: string;

  /** 图表数据 */
  columns: string[];
  rows: number[][];
  /** 图表分组（直接用 MultiLineChart 的配置类型，避免结构漂移） */
  chartGroups: ChartGroupConfig[];
  sampleRateValue: number;
  legendScope: string;
  legendSelected: Record<string, boolean> | undefined;
  onLegendSelectedChange: (next: Record<string, boolean>) => void;

  /** 附加内容（如 GH3036 的金标弹窗） */
  children?: ReactNode;
  /** 卡片高度，默认 510（与既有外观一致） */
  bodyHeight?: number;
}

/**
 * 时长 / 采样率输入。
 *
 * - 有 `presets`：常用档位下拉 +「自定义…」展开数值输入（GH3220 既有交互）
 * - 无 `presets`：纯数值输入（GH3036 既有外观）
 */
const NumberField: React.FC<{ field: WaveformNumberField; ariaLabel: string }> = ({
  field,
  ariaLabel,
}) => {
  const [customRaw, setCustomRaw] = useState<string | null>(null);

  if (!field.presets || field.presets.length === 0) {
    return (
      <InputNumber
        size="small"
        min={field.min}
        max={field.max}
        value={field.value}
        onChange={(next) => field.onChange(next ?? field.min)}
        style={{ width: 60 }}
        addonAfter={field.unit}
        aria-label={ariaLabel}
      />
    );
  }

  return (
    <>
      <Select
        size="small"
        style={{ width: 100 }}
        value={customRaw === null ? String(field.value) : 'custom'}
        options={field.presets}
        onChange={(next: string) => {
          if (next === 'custom') {
            setCustomRaw(customOption(field.value));
          } else {
            setCustomRaw(null);
            field.onChange(Number(next));
          }
        }}
        aria-label={ariaLabel}
      />
      {customRaw !== null && (
        <InputNumber
          size="small"
          min={field.min}
          max={field.max}
          value={Number(customValue(customRaw, String(field.value)))}
          onChange={(next) => {
            const resolved = next ?? field.min;
            setCustomRaw(customOption(resolved));
            field.onChange(resolved);
          }}
          style={{ width: 76 }}
          addonAfter={field.unit}
          aria-label={ariaLabel}
        />
      )}    </>
  );
};

const WaveformCard: React.FC<WaveformCardProps> = ({
  title,
  duration,
  sampleRate,
  modeSelect,
  functionSelect,
  extraLeading,
  onClear,
  clearLabel,
  emptyLabel,
  columns,
  rows,
  chartGroups,
  sampleRateValue,
  legendScope,
  legendSelected,
  onLegendSelectedChange,
  children,
  bodyHeight = 510,
}) => {
  const functionOptions = useMemo(
    () => functionSelect.options.map((option) => ({ ...option })),
    [functionSelect.options]
  );
  const hasData = columns.length > 0 && rows.length > 0;

  return (
    <>
      <Card
        size="small"
        title={
          <div
            style={{
              display: 'flex',
              justifyContent: 'space-between',
              alignItems: 'center',
              gap: 8,
            }}
          >
            {/* 标题不参与收缩，避免右侧换行时标题垂直居中「悬」在两行控件之间 */}
            <span style={{ whiteSpace: 'nowrap', flex: '0 0 auto' }}>{title}</span>
            <Space wrap size={8} style={{ justifyContent: 'flex-end' }}>
              {extraLeading}

              <Tooltip title={duration.tooltip}>
                <Space size={4}>
                  <ClockCircleOutlined />
                  <NumberField field={duration} ariaLabel={duration.tooltip} />
                </Space>
              </Tooltip>

              <Tooltip title={sampleRate.tooltip}>
                <Space size={4}>
                  <SettingOutlined />
                  <NumberField field={sampleRate} ariaLabel={sampleRate.tooltip} />
                </Space>
              </Tooltip>

              {modeSelect && (
                <Select
                  size="small"
                  style={{ width: modeSelect.width ?? 100 }}
                  value={modeSelect.value}
                  onChange={modeSelect.onChange}
                  options={modeSelect.options}
                  aria-label={modeSelect.ariaLabel}
                />
              )}

              <Select
                size="small"
                style={{ width: functionSelect.width ?? 150 }}
                value={functionSelect.value}
                onChange={functionSelect.onChange}
                options={functionOptions}
                placeholder={functionSelect.placeholder}
                disabled={functionOptions.length === 0}
                notFoundContent={
                  <div style={{ padding: 8, maxWidth: 220 }}>
                    <Text type="secondary" style={{ fontSize: 12 }}>
                      {functionSelect.emptyHint}
                    </Text>
                  </div>
                }
                aria-label={functionSelect.ariaLabel ?? functionSelect.placeholder}
              />

              <Button size="small" icon={<ClearOutlined />} onClick={onClear}>
                {clearLabel}
              </Button>
            </Space>
          </div>
        }
        style={{ flex: '0 0 auto' }}
        styles={{ body: { padding: 8, height: bodyHeight } }}
      >
        {hasData ? (
          <MultiLineChart
            columns={columns}
            rows={rows}
            chartGroups={chartGroups}
            sampleRate={sampleRateValue}
            legendScope={legendScope}
            legendSelected={legendSelected}
            onLegendSelectedChange={onLegendSelectedChange}
          />
        ) : (
          <Empty description={emptyLabel} style={{ marginTop: 200 }} />
        )}
      </Card>
      {children}
    </>
  );
};

export default WaveformCard;

/** 采集开始/停止按钮：供芯片在 `extraLeading` 里使用 */
export const CaptureToggle: React.FC<{
  running: boolean;
  busy?: boolean;
  disabled?: boolean;
  onStart: () => void;
  onStop: () => void;
  startLabel: string;
  stopLabel: string;
}> = ({ running, busy, disabled, onStart, onStop, startLabel, stopLabel }) =>
  running ? (
    <Button danger size="small" icon={<StopOutlined />} loading={busy} onClick={onStop}>
      {stopLabel}
    </Button>
  ) : (
    <Button
      type="primary"
      size="small"
      icon={<PlayCircleOutlined />}
      disabled={disabled}
      loading={busy}
      onClick={onStart}
    >
      {startLabel}
    </Button>
  );
