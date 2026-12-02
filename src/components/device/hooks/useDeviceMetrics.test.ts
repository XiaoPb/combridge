import { describe, expect, it } from 'vitest';
import { computeMetricReadings } from '../../../devices/metricProjection';
import type { AlgoCarrier } from '../../../devices/metricProjection';
import { GH3220_METRICS } from '../../../devices/catalog/gh3220.metrics';
import type { ChipProfile } from '../../../devices/types';
import { GH3220_PROFILE } from '../../../devices/gh3220.profile';

/**
 * 指标「未开启」判定（计划 G2-S3）。
 *
 * 与 `useDeviceMetrics.ts` 里的集合合并规则保持一致：
 *   ① 设备回读的 openedFunc
 *   ② 实际收到过数据的功能
 *   ③ 用户在配置页勾选的功能
 *
 * 这里把 hook 内的纯逻辑抽出来验证（hook 本身需要 React 渲染 + 两个 store，
 * 而规则是纯函数形态，直接在测试里复刻会让规则和实现漂移，所以导出到
 * `buildOpenedFunctions` 再测）。
 */
import { buildOpenedFunctions } from './openedFunctions';

const profile = GH3220_PROFILE as ChipProfile;

const hrCarrier: AlgoCarrier = {
  functionId: 1,
  algo: [
    [0, 72],
    [1, 88],
    [2, 12],
  ],
};

describe('GH3220 指标「未开启」判定', () => {
  it('设备回读过 openedFunc 时启用对应指标', () => {
    const opened = buildOpenedFunctions(profile, {
      openedFunc: 0x2,
      observedFunctionIds: [],
      selectedFunctions: [],
    });
    const readings = computeMetricReadings(
      GH3220_METRICS,
      { carriers: [hrCarrier], store: () => undefined },
      opened
    );
    expect(readings.find((r) => r.key === 'hr')?.active).toBe(true);
    expect(readings.find((r) => r.key === 'spo2')?.active).toBe(false);
  });

  it('未回读但已收到数据 → 该功能视为开启（修复恒显示「未开启」）', () => {
    const opened = buildOpenedFunctions(profile, {
      openedFunc: null,
      observedFunctionIds: [1],
      selectedFunctions: [],
    });
    const readings = computeMetricReadings(
      GH3220_METRICS,
      { carriers: [hrCarrier], store: () => undefined },
      opened
    );
    expect(readings.find((r) => r.key === 'hr')?.active).toBe(true);
  });

  it('配置页勾选的功能也视为开启（set_work_mode 后 openedFunc 不会刷新）', () => {
    const opened = buildOpenedFunctions(profile, {
      openedFunc: null,
      observedFunctionIds: [],
      selectedFunctions: ['spo2'],
    });
    const readings = computeMetricReadings(
      GH3220_METRICS,
      { carriers: [], store: () => undefined },
      opened
    );
    expect(readings.find((r) => r.key === 'spo2')?.active).toBe(true);
    expect(readings.find((r) => r.key === 'hr')?.active).toBe(false);
  });

  it('三者都为空时全部按未开启处理（仍然保留 -- 而不是假数据）', () => {
    const opened = buildOpenedFunctions(profile, {
      openedFunc: 0,
      observedFunctionIds: [],
      selectedFunctions: [],
    });
    expect(opened.size).toBe(0);
  });

  it('未知功能 id 不会污染集合', () => {
    const opened = buildOpenedFunctions(profile, {
      openedFunc: null,
      observedFunctionIds: [200],
      selectedFunctions: [],
    });
    expect(opened.size).toBe(0);
  });
});
