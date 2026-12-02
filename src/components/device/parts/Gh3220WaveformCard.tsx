import React, { useMemo } from 'react';
import { useTranslation } from 'react-i18next';

import WaveformCard, { CaptureToggle } from './WaveformCard';
import { useGh3220Store } from '../../../stores/gh3220Store';
import {
  customOption,
  customValue,
  formatFunctionLabel,
  resolveGh3220Lang,
} from '../../../constants/gh3220Functions';
import { GH3220_SELECT_OPTIONS } from '../../../constants/gh3220CommandSchema';
import { buildChartGroups, buildWaveformChartData } from '../../../pages/Gh3220/monitorChartData';

/**
 * GH3220 波形卡片（方案 A：采集控件并入标题栏）。
 *
 * 与 GH3036 的差异只在标题栏多了「开始/停止采样」与 `raw/agc` 模式下拉；
 * 骨架、外观、图表行为由共用 `WaveformCard` 提供。
 *
 * 采集控制放在这里而不是单独一张卡片，是因为它是监控页**唯一**的启动入口
 * （GH3036 的入口在别处），必须显眼且紧贴数据。
 */
const Gh3220WaveformCard: React.FC<{
  /** 采集状态与操作由监控页注入，避免本组件重复订阅 store */
  capture: {
    running: boolean;
    busy: boolean;
    canStart: boolean;
    records: number;
    onStart: () => void;
    onStop: () => void;
  };
}> = ({ capture }) => {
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

  // 采样率 / 时长用「常用档位下拉 + 自定义」，保持既有交互
  const durationOptions = GH3220_SELECT_OPTIONS.displayDuration(lang);
  const sampleRateOptions = GH3220_SELECT_OPTIONS.sampleRate(lang);

  return (
    <WaveformCard
      title={t('monitor.dataTitle')}
      extraLeading={
        <>
          <CaptureToggle
            running={capture.running}
            busy={capture.busy}
            disabled={!capture.canStart}
            onStart={capture.onStart}
            onStop={capture.onStop}
            startLabel={t('monitor.startCapture')}
            stopLabel={t('monitor.stopCapture')}
          />
          {capture.records > 0 && (
            <span
              style={{ fontSize: 12, opacity: 0.65 }}
              title={t('monitor.recordCount')}
            >
              {capture.records}
            </span>
          )}
        </>
      }
      duration={{
        value: displayDurationSeconds,
        onChange: setDisplayDurationSeconds,
        min: 1,
        max: 60,
        unit: 's',
        tooltip: t('monitor.displayDurationTooltip'),
        presets: durationOptions,
      }}
      sampleRate={{
        value: sampleRate,
        onChange: setSampleRate,
        min: 1,
        max: 1000,
        unit: 'Hz',
        tooltip: t('monitor.sampleRateTooltip'),
        presets: sampleRateOptions,
      }}
      modeSelect={{
        value: dataMode,
        onChange: (next) => setDataMode(next as 'raw' | 'agc'),
        options: [
          { value: 'raw', label: t('monitor.rawMode') },
          { value: 'agc', label: t('monitor.agcMode') },
        ],
        width: 90,
      }}
      functionSelect={{
        value: activeFunctionId,
        onChange: (next) => setSelectedFunctionId(next),
        options: functionOptions,
        placeholder:
          functionOptions.length === 0
            ? t('monitor.selectFunctionEmpty')
            : t('monitor.selectFunction'),
        emptyHint: t('monitor.selectFunctionEmpty'),
        width: 200,
        ariaLabel: t('monitor.selectFunction'),
      }}
      onClear={clearWaveformData}
      clearLabel={t('monitor.clearData')}
      emptyLabel={t('monitor.noData')}
      columns={chartData.columns}
      rows={chartData.rows}
      chartGroups={chartGroups}
      sampleRateValue={sampleRate}
      legendScope="gh3220"
      legendSelected={chartLegendSelected}
      onLegendSelectedChange={setChartLegendSelected}
    />
  );
};

export default Gh3220WaveformCard;

/** 供未来需要「档位下拉 + 自定义」的芯片复用 */
export { customOption, customValue };
