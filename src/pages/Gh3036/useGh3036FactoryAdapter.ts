import { useCallback, useEffect, useRef } from 'react';
import { open } from '@tauri-apps/plugin-dialog';

import { useGh3036Store } from '../../stores/gh3036Store';
import type { ChannelMeasurement as WireMeasurement } from '../../api/types';
import type {
  ChannelEvaluationView,
  ChannelMeasurement,
  FactoryResultModel,
  MeasureKey,
} from '../../components/device/parts/FactoryResultPanel';
import type {
  ConfigFieldSpec,
  FactoryProgressView,
  FactoryRunStatus,
  FactoryTestAdapter,
  FactoryValidationView,
} from '../../components/device/parts/factoryAdapter';

const MEASURE_KEYS: MeasureKey[] = ['base_noise', 'ppg_noise', 'lpctr', 'lplctr'];

/** 后端 snake_case → 结果面板的 camelCase */
function toMeasurements(items: WireMeasurement[] | undefined): ChannelMeasurement[] {
  return (items ?? []).map((item) => ({
    computedValue: item.computed_value,
    deviceValue: item.device_value,
  }));
}

/**
 * GH3036 产测适配器。
 *
 * 只做数据映射与动作转发，内部复用既有的 `gh3036Store.factoryTest`
 * （事件驱动、单飞锁都在 store 里），因此不需要在这里重新实现状态机。
 */
export function useGh3036FactoryAdapter(): FactoryTestAdapter {
  const {
    factoryTest,
    startFactoryTest,
    stopFactoryTest,
    continueFactoryTest,
    setFactoryTestConfigDirAsync,
    validateFactoryTestConfig,
    validateThresholdConfig,
    loadThresholdConfig,
    loadEvaluationResult,
    resetFactoryTest,
    subscribeFactoryTestEvents,
    unsubscribeFactoryTestEvents,
  } = useGh3036Store();

  /** 事件订阅的生命周期由本适配器负责（原先在页面里） */
  const listenerIdRef = useRef<number | null>(null);
  useEffect(() => {
    const listenerId = Date.now() + Math.random();
    listenerIdRef.current = listenerId;
    subscribeFactoryTestEvents(listenerId);
    return () => {
      unsubscribeFactoryTestEvents(listenerIdRef.current ?? undefined);
    };
    // 只订阅一次
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /** 目录变化后重新校验（与原先页面逻辑一致） */
  useEffect(() => {
    if (factoryTest.configDir) {
      void validateFactoryTestConfig();
      void validateThresholdConfig();
      void loadThresholdConfig();
    }
  }, [
    factoryTest.configDir,
    validateFactoryTestConfig,
    validateThresholdConfig,
    loadThresholdConfig,
  ]);

  /** 跑完/失败后拉一次判定结果 */
  useEffect(() => {
    if (factoryTest.status === 'completed' || factoryTest.status === 'failed') {
      void loadEvaluationResult();
    }
  }, [factoryTest.status, loadEvaluationResult]);

  const pickConfigDir = useCallback(async () => {
    const selected = await open({ directory: true, multiple: false });
    if (selected && typeof selected === 'string') {
      await setFactoryTestConfigDirAsync(selected);
      void validateFactoryTestConfig();
      void validateThresholdConfig();
      void loadThresholdConfig();
    }
  }, [
    setFactoryTestConfigDirAsync,
    validateFactoryTestConfig,
    validateThresholdConfig,
    loadThresholdConfig,
  ]);

  const canStart = !factoryTest.isRunning && Boolean(factoryTest.configValidation?.is_valid);

  const configValidation = factoryTest.configValidation;
  const validation: FactoryValidationView | null = configValidation
    ? {
        valid: Boolean(configValidation.is_valid),
        validating: false,
        errors: configValidation.errors ?? [],
        iniFiles: {
          base_noise: configValidation.base_noise_config,
          ppg_noise: configValidation.ppg_noise_config,
          lpctr: configValidation.lpctr_config,
          lplctr: configValidation.lplctr_config,
        },
      }
    : null;

  const progress: FactoryProgressView = {
    status: (factoryTest.status ?? 'idle') as FactoryRunStatus,
    progress: factoryTest.progress ?? 0,
    currentStep: factoryTest.currentStep || null,
    message: factoryTest.message || null,
  };

  const configFields = useCallback((): ConfigFieldSpec[] => {
    return [
      {
        key: 'dir',
        kind: 'dir',
        labelKey: 'factory.configDir',
        value: factoryTest.configDir || null,
        placeholderKey: 'factory.notSelected',
        actionKey: 'factory.selectDir',
        disabled: factoryTest.isRunning,
        onSelect: pickConfigDir,
      },
    ];
  }, [factoryTest.configDir, factoryTest.isRunning, pickConfigDir]);

  return {
    ns: 'gh3036',
    supportsUid: true,
    uidFormat: 'bytes',
    validation,
    progress,
    running: factoryTest.isRunning,
    canStart,
    durationMs: null,
    result: mapGh3036Result(factoryTest.result, factoryTest.evaluationResult),
    configFields,
    // GH3036 只有 mcu 一种产测计算模式，展示固定标签即可
    modeTag: { labelKey: 'factory.modeMcu', color: 'purple' },
    configTitleKey: 'factory.configDir',
    runTitleKey: 'factory.title',
    start: async () => {
      resetFactoryTest();
      await startFactoryTest();
    },
    stop: async () => {
      await stopFactoryTest();
    },
    confirmEnvironmentSwitch: async () => {
      await continueFactoryTest();
    },
    refresh: async () => {
      await validateFactoryTestConfig();
    },
    sync: async () => {
      await validateFactoryTestConfig();
    },
  };
}

/** GH3036 结果 → 共享视图模型（含逐通道判定明细） */
export function mapGh3036Result(
  result: ReturnType<typeof useGh3036Store.getState>['factoryTest']['result'],
  evaluation: ReturnType<typeof useGh3036Store.getState>['factoryTest']['evaluationResult']
): FactoryResultModel | null {
  if (!result && !evaluation) return null;

  const channels: Partial<Record<MeasureKey, ChannelEvaluationView[]>> = {};
  const units: Partial<Record<MeasureKey, string>> = {};
  for (const item of evaluation?.test_results ?? []) {
    const key = item.test_name as MeasureKey;
    if (!MEASURE_KEYS.includes(key)) continue;
    channels[key] = (item.channel_results ?? []).map((row) => ({
      channelIndex: row.channel_index,
      value: row.value ?? null,
      pass: row.pass,
      thresholdDisplay: row.threshold_display,
    }));
    if (item.unit) units[key] = item.unit;
  }

  return {
    overallResult: result?.overall_result ?? (evaluation?.overall_pass ? 'PASS' : 'FAIL'),
    computeMode: result?.compute_mode,
    chipInitStatus: result?.chip_init_status,
    uuid: result?.uuid,
    measurements: {
      base_noise: toMeasurements(result?.base_noise),
      ppg_noise: toMeasurements(result?.ppg_noise),
      lpctr: toMeasurements(result?.lpctr),
      lplctr: toMeasurements(result?.lplctr),
    },
    channels,
    units,
  };
}
