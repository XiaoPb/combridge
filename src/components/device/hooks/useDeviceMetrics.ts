import { useMemo } from 'react';
import { useGh3220Store } from '../../../stores/gh3220Store';
import { useGh3036Store } from '../../../stores/gh3036Store';
import { useGh3220CommandConfig } from '../../../stores/gh3220CommandConfig';
import type { AlgoCarrier, MetricReading } from '../../../devices/metricProjection';
import { computeMetricReadings } from '../../../devices/metricProjection';
import type { ChipProfile } from '../../../devices/types';
import { buildOpenedFunctions } from './openedFunctions';

/**
 * 把各芯片 store 的数据归一成 `MetricDef` 能消费的输入（计划 W3）。
 *
 * - GH3220：从 `records` 里取每个功能最新一条，组装 `AlgoCarrier`
 * - GH3036：值已在 `vitalSigns` 里，走 `source.kind === 'store'`
 */
export interface DeviceMetricsResult {
  readings: MetricReading[];
  carriers: AlgoCarrier[];
  storeLookup: (path: string) => unknown;
  openedFunctions: Set<string>;
}

export function useDeviceMetrics(profile: ChipProfile): DeviceMetricsResult {
  const gh3220Records = useGh3220Store((s) => s.records);
  const gh3220DeviceInfo = useGh3220Store((s) => s.deviceInfo);
  const gh3220SelectedFunctions = useGh3220CommandConfig((s) => s.selectedFunctions);

  const gh3036VitalSigns = useGh3036Store((s) => s.vitalSigns);

  // 每个功能取最新一条记录（records 按时间追加）
  const carriers = useMemo<AlgoCarrier[]>(() => {
    if (profile.id !== 'gh3220') return [];
    const latest = new Map<number, AlgoCarrier>();
    for (const record of gh3220Records) {
      const algo = (record.algo ?? []).map(([index, value]) => [index, value] as const);
      latest.set(record.functionId, {
        functionId: record.functionId,
        algo,
        flags: record.flags,
      });
    }
    return [...latest.values()];
  }, [profile.id, gh3220Records]);

  /** 实际收到过数据的功能 id（计划 G2-S3 的功能集合来源之一） */
  const gh3220ObservedFunctionIds = useMemo<number[]>(() => {
    if (profile.id !== 'gh3220') return [];
    return [...new Set(gh3220Records.map((record) => record.functionId))];
  }, [profile.id, gh3220Records]);

  const storeLookup = useMemo(() => {
    if (profile.id === 'gh3220') return () => undefined;
    const flat: Record<string, unknown> = {
      'vitalSigns.hr': gh3036VitalSigns?.hr,
      'vitalSigns.hrConfidence': gh3036VitalSigns?.hrConfidence,
      'vitalSigns.hrSnr': gh3036VitalSigns?.hrSnr,
      'vitalSigns.spo2': gh3036VitalSigns?.spo2,
      'vitalSigns.spo2Confidence': gh3036VitalSigns?.spo2Confidence,
      'vitalSigns.spo2RValue': gh3036VitalSigns?.spo2RValue,
      'vitalSigns.hrvRri': gh3036VitalSigns?.hrvRri?.[0],
      'vitalSigns.hrvConfidence': gh3036VitalSigns?.hrvConfidence,
      'vitalSigns.hrvRriCount': gh3036VitalSigns?.hrvRriCount,
      'vitalSigns.adt': gh3036VitalSigns?.adt,
      'vitalSigns.adtConfidence': gh3036VitalSigns?.adtConfidence,
    };
    return (path: string) => flat[path];
  }, [profile.id, gh3036VitalSigns]);

  // 设备回读的已开启功能位（GH3220 的 WORK_MODE 下发结果）
  //
  // 注意：`MetricDef.requiresFunction` 用的是功能 **key**（如 'hr'、'spo2'），
  // 而 `formatFunctionMaskNames` 返回的是**显示名**（如 '心率 HR'）。
  // 之前直接用显示名构造集合，导致已开启 HR 时指标卡仍显示「未开启」。
  //
  // 计划 G2-S3：`openedFunc` 只在 `GET_OPENED_FUNC` 时更新，配置页 `set_work_mode`
  // 之后不会刷新 → 指标卡一直「未开启」。这里合并三个来源：
  //   ① 设备回读的 openedFunc
  //   ② 实际已经收到过数据的功能（数据在流就说明功能是开的）
  //   ③ 用户在配置页勾选的功能
  const openedFunctions = useMemo<Set<string>>(() => {
    if (profile.id !== 'gh3220') return new Set();
    return buildOpenedFunctions(profile, {
      openedFunc: gh3220DeviceInfo?.openedFunc ?? null,
      observedFunctionIds: gh3220ObservedFunctionIds,
      selectedFunctions: gh3220SelectedFunctions,
    });
  }, [
    profile.id,
    profile.functions,
    gh3220DeviceInfo,
    gh3220ObservedFunctionIds,
    gh3220SelectedFunctions,
  ]);

  const readings = useMemo(
    () =>
      computeMetricReadings(
        profile.metrics,
        { carriers, store: storeLookup },
        profile.id === 'gh3220' ? openedFunctions : undefined
      ),
    [profile.metrics, profile.id, carriers, storeLookup, openedFunctions]
  );

  return { readings, carriers, storeLookup, openedFunctions };
}

