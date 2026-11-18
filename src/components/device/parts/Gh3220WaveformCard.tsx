import React, { useMemo, useState } from 'react';
import { Button, Card, Empty, InputNumber, Select, Space, Tooltip, Typography } from 'antd';
import { ClearOutlined, ClockCircleOutlined, SettingOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';

const { Text } = Typography;
import { useGh3220Store } from '../../../stores/gh3220Store';
import { GH3220_SELECT_OPTIONS } from '../../../constants/gh3220CommandSchema';
import {
  customOption,
  customValue,
  formatFunctionLabel,
  resolveGh3220Lang,
} from '../../../constants/gh3220Functions';
import type { Gh3220Option } from '../../../constants/gh3220Functions';
import MultiLineChart from '../../../pages/Waveform/MultiLineChart';
import { buildChartGroups, buildWaveformChartData } from '../../../pages/Gh3220/monitorChartData';

/** 显示时长 / 采样率：常用档位下拉 +「自定义…」展开数值输入 */
function NumericField({
  value,
  options,
  onSelect,
  min,
  max,
}: {
  value: number;
  options: Gh3220Option[];
  onSelect: (next: number) => void;
  min: number;
  max: number;
}) {
  const [customRaw, setCustomRaw] = useState<string | null>(null);

  return (
    <>
      <Select
        size="small"
        style={{ width: 100 }}
        value={customRaw === null ? String(value) : 'custom'}
        options={options}
        onChange={(next: string) => {
          if (next === 'custom') setCustomRaw(customOption(value));
          else {
            setCustomRaw(null);
            onSelect(Number(next));
          }
        }}
      />
      {customRaw !== null ? (
        <InputNumber
          size="small"
          min={min}
          max={max}
          value={Number(customValue(customRaw, String(value)))}
          onChange={(next) => {
            const resolved = next ?? min;
            setCustomRaw(customOption(resolved));
            onSelect(resolved);
          }}
          style={{ width: 76 }}
        />
      ) : null}
    </>
  );
}

/**
 * GH3220 实时波形卡片（从 `pages/Gh3220/MonitorTab.tsx:191-265` 抽出，外观不变）。
 * 独立成组件，便于统一监控页把它放在指标卡/工具条之后。
 */
const WaveformCard: React.FC = () => {
  const { t, i18n } = useTranslation('gh3220');
  const lang = resolveGh3220Lang(i18n.language);

  const {
    frames,
    selectedFunctionId,
    dataMode,
    sampleRate,
    displayDurationSeconds,
    chartLegendSelected,
    setSelectedFunctionId,
    setDataMode,
    setSampleRate,
    setDisplayDurationSeconds,
    setChartLegendSelected,
    clearWaveformData,
  } = useGh3220Store();

  const functionOptions = useMemo(
    () =>
      Array.from(frames.entries()).map(([id, buffer]) => ({
        value: id,
        label: formatFunctionLabel(id, buffer.channelCount, lang),
      })),
    [frames, lang]
  );

  const activeFunctionId = useMemo(() => {
    if (selectedFunctionId !== null && frames.has(selectedFunctionId)) return selectedFunctionId;
    const first = frames.keys().next();
    return first.done ? null : first.value;
  }, [selectedFunctionId, frames]);

  const currentBuffer = activeFunctionId === null ? null : frames.get(activeFunctionId) ?? null;

  const chartData = useMemo(
    () => buildWaveformChartData(currentBuffer, dataMode),
    [currentBuffer, dataMode]
  );

  const chartGroups = useMemo(
    () =>
      buildChartGroups(currentBuffer, dataMode, {
        mainGroup: dataMode === 'agc' ? t('monitor.agcGroup') : t('monitor.rawGroup'),
        accGroup: t('monitor.accGroup'),
      }),
    [currentBuffer, dataMode, t]
  );

  return (
    <Card
      size="small"
      title={
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <span>{t('monitor.dataTitle')}</span>
          <Space>
            <Tooltip title={t('monitor.displayDurationTooltip')}>
              <Space size={4}>
                <ClockCircleOutlined />
                <NumericField
                  value={displayDurationSeconds}
                  options={GH3220_SELECT_OPTIONS.displayDuration(lang)}
                  onSelect={setDisplayDurationSeconds}
                  min={1}
                  max={60}
                />
              </Space>
            </Tooltip>
            <Tooltip title={t('monitor.sampleRateTooltip')}>
              <Space size={4}>
                <SettingOutlined />
                <NumericField
                  value={sampleRate}
                  options={GH3220_SELECT_OPTIONS.sampleRate(lang)}
                  onSelect={setSampleRate}
                  min={1}
                  max={1000}
                />
              </Space>
            </Tooltip>
            <Select
              size="small"
              style={{ width: 90 }}
              value={dataMode}
              onChange={setDataMode}
              options={[
                { value: 'raw', label: t('monitor.rawMode') },
                { value: 'agc', label: t('monitor.agcMode') },
              ]}
            />
            <Select
              size="small"
              style={{ width: 200 }}
              value={activeFunctionId ?? undefined}
              onChange={(value) => setSelectedFunctionId(value)}
              options={functionOptions}
              placeholder={
                functionOptions.length === 0
                  ? t('monitor.selectFunctionEmpty')
                  : t('monitor.selectFunction')
              }
              // 无功能可选时给出明确提示，而不是一个「点了没反应」的空下拉
              disabled={functionOptions.length === 0}
              notFoundContent={
                <div style={{ padding: 8, maxWidth: 220 }}>
                  <Text type="secondary" style={{ fontSize: 12 }}>
                    {t('monitor.selectFunctionEmpty')}
                  </Text>
                </div>
              }
              aria-label={t('monitor.selectFunction')}
            />
            <Button size="small" icon={<ClearOutlined />} onClick={clearWaveformData}>
              {t('monitor.clearData')}
            </Button>
          </Space>
        </div>
      }
      style={{ flex: '0 0 auto' }}
      styles={{ body: { padding: 8, height: 510 } }}
    >
      {chartData.columns.length > 0 && chartData.rows.length > 0 ? (
        <MultiLineChart
          columns={chartData.columns}
          rows={chartData.rows}
          chartGroups={chartGroups}
          sampleRate={sampleRate}
          legendScope="gh3220"
          legendSelected={chartLegendSelected}
          onLegendSelectedChange={setChartLegendSelected}
        />
      ) : (
        <Empty description={t('monitor.noData')} style={{ marginTop: 200 }} />
      )}
    </Card>
  );
};

export default WaveformCard;

