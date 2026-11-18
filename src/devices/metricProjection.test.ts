import { describe, expect, it } from 'vitest';
import type { MetricDef } from './types';
import {
  buildAlgoRows,
  computeMetricReading,
  computeMetricReadings,
  resolveMetricSource,
  type AlgoCarrier,
} from './metricProjection';
import { GH3220_ALGO_SPEC_MAP, GH3220_METRICS } from './catalog/gh3220.metrics';

const HR_CARRIER: AlgoCarrier = {
  functionId: 1,
  // 厂商表：0=HR, 1=置信度, 2=SNR
  algo: [
    [0, 72],
    [1, 88],
    [2, 15],
  ],
};

const SPO2_CARRIER: AlgoCarrier = {
  functionId: 6,
  // 厂商表：0=SPO2, 1=R值, 2=置信度, 3=valid_level
  algo: [
    [0, 97],
    [1, 42],
    [2, 80],
    [3, 0],
  ],
};

const HRV_CARRIER: AlgoCarrier = {
  functionId: 2,
  algo: [
    [0, 800],
    [1, 810],
    [2, 805],
    [3, 815],
    [4, 92],
    [5, 4],
  ],
};

const ADT_CARRIER: AlgoCarrier = {
  functionId: 0,
  algo: [],
  flags: [0, 0, 0b1_01, 0, 0], // FLAG2 bit0-1 = 1 (佩戴), bit2 = 1
};

const noopStore = () => undefined;

describe('resolveMetricSource', () => {
  it('algo：按 (functionId,index) 取值', () => {
    const ctx = { carriers: [HR_CARRIER], store: noopStore };
    expect(resolveMetricSource({ kind: 'algo', functionId: 1, index: 0 }, ctx)).toBe(72);
    expect(resolveMetricSource({ kind: 'algo', functionId: 1, index: 2 }, ctx)).toBe(15);
  });

  it('algo：索引缺失返回 null（不补 0）', () => {
    const ctx = { carriers: [HR_CARRIER], store: noopStore };
    expect(resolveMetricSource({ kind: 'algo', functionId: 1, index: 7 }, ctx)).toBeNull();
    // 功能整体未上报
    expect(resolveMetricSource({ kind: 'algo', functionId: 12, index: 0 }, ctx)).toBeNull();
  });

  it('algo：scale 生效（ECG 0.01 mV）', () => {
    const ctx = {
      carriers: [{ functionId: 7, algo: [[0, 1234]] as const }] as AlgoCarrier[],
      store: noopStore,
    };
    expect(
      resolveMetricSource({ kind: 'algo', functionId: 7, index: 0, scale: 0.01 }, ctx)
    ).toBeCloseTo(12.34);
  });

  it('flagBits：取位段', () => {
    const ctx = { carriers: [ADT_CARRIER], store: noopStore };
    expect(resolveMetricSource({ kind: 'flagBits', flagIndex: 2, bitFrom: 0, bitTo: 1 }, ctx)).toBe(1);
    expect(resolveMetricSource({ kind: 'flagBits', flagIndex: 2, bitFrom: 2, bitTo: 2 }, ctx)).toBe(1);
    expect(resolveMetricSource({ kind: 'flagBits', flagIndex: 4, bitFrom: 0 }, ctx)).toBe(0);
  });

  it('store：从已有 store 字段取', () => {
    const values: Record<string, unknown> = { 'vitalSigns.hr': 66, 'vitalSigns.spo2': '98' };
    const store = (path: string) => values[path];
    expect(resolveMetricSource({ kind: 'store', path: 'vitalSigns.hr' }, { carriers: [], store })).toBe(66);
    expect(resolveMetricSource({ kind: 'store', path: 'vitalSigns.spo2' }, { carriers: [], store })).toBe(98);
    expect(resolveMetricSource({ kind: 'store', path: 'missing' }, { carriers: [], store })).toBeNull();
  });
});

describe('computeMetricReading（GH3220 真实语义）', () => {
  const ctx = { carriers: [HR_CARRIER, SPO2_CARRIER, HRV_CARRIER], store: noopStore };
  const byKey = (key: string) => GH3220_METRICS.find((m) => m.key === key)!;

  it('HR 读取 index 0/1/2 并给出次要值 SNR', () => {
    const reading = computeMetricReading(byKey('hr'), ctx);
    expect(reading.value).toBe(72);
    expect(reading.confidence).toBe(88);
    expect(reading.secondary).toEqual({ labelKey: 'metrics.snr', value: 15 });
    expect(reading.unit).toBe('bpm');
  });

  it('SpO2 的 R 值与置信度索引不混淆（1=R, 2=conf）', () => {
    const reading = computeMetricReading(byKey('spo2'), ctx);
    expect(reading.value).toBe(97);
    expect(reading.confidence).toBe(80);
    expect(reading.secondary).toEqual({ labelKey: 'metrics.rValue', value: 42 });
  });

  it('HRV 取 RRI[0] + 置信度 index4 + 数量 index5', () => {
    const reading = computeMetricReading(byKey('hrv'), ctx);
    expect(reading.value).toBe(800);
    expect(reading.confidence).toBe(92);
    expect(reading.secondary).toEqual({ labelKey: 'metrics.rriCount', value: 4 });
  });

  it('ADT 来自 FLAG2 位段并给出枚举文案', () => {
    const reading = computeMetricReading(byKey('adt'), { carriers: [ADT_CARRIER], store: noopStore });
    expect(reading.value).toBe(1);
    expect(reading.enumKey).toBe('metrics.adtWorn');
  });

  it('未开启对应功能时 active=false', () => {
    const opened = new Set(['hr']);
    const readings = computeMetricReadings(GH3220_METRICS, ctx, opened);
    const spo2 = readings.find((r) => r.key === 'spo2')!;
    expect(spo2.active).toBe(false);
    expect(readings.find((r) => r.key === 'hr')!.active).toBe(true);
  });

  it('阈值为 null 时不误判', () => {
    const metric: MetricDef = {
      key: 'x',
      titleKey: 'x',
      source: { kind: 'algo', functionId: 1, index: 0 },
      thresholds: { warnBelow: 50, errorBelow: 30 },
    };
    expect(computeMetricReading(metric, { carriers: [HR_CARRIER], store: noopStore }).tone).toBe(
      'normal'
    );
    expect(
      computeMetricReading(metric, {
        carriers: [{ functionId: 1, algo: [[0, 40]] as const }],
        store: noopStore,
      }).tone
    ).toBe('warning');
    expect(
      computeMetricReading(metric, {
        carriers: [{ functionId: 1, algo: [[0, 20]] as const }],
        store: noopStore,
      }).tone
    ).toBe('error');
  });

  it('所有指标都带标题 key（i18n parity 前置条件）', () => {
    for (const metric of GH3220_METRICS) {
      expect(metric.titleKey).toMatch(/^metrics\./);
    }
  });
});

describe('buildAlgoRows（rawTable 降级展示）', () => {
  it('按厂商表铺满定义行，缺失 index 显示 null', () => {
    const slots = GH3220_ALGO_SPEC_MAP[1].slots;
    const rows = buildAlgoRows(1, [HR_CARRIER], slots);
    expect(rows.map((r) => r.index)).toEqual(slots.map((s) => s.index));
    const hr = rows.find((r) => r.index === 0)!;
    expect(hr.value).toBe(72);
    expect(hr.nameZh).toBe('HBA心率值');
    // 设备未上报的 index 5（运动场景）
    expect(rows.find((r) => r.index === 5)!.value).toBeNull();
    expect(rows.find((r) => r.index === 3)!.ignored).toBe(true);
  });

  it('表内未定义但设备上报的 index 追加在末尾', () => {
    const carrier: AlgoCarrier = { functionId: 1, algo: [[0, 70], [9, 123]] };
    const rows = buildAlgoRows(1, [carrier], GH3220_ALGO_SPEC_MAP[1].slots);
    const extra = rows[rows.length - 1];
    expect(extra.index).toBe(9);
    expect(extra.value).toBe(123);
  });

  it('HSM（表中标注暂无）也能展示原始值而不空白', () => {
    const carrier: AlgoCarrier = { functionId: 3, algo: [[0, 5]] };
    const rows = buildAlgoRows(3, [carrier], GH3220_ALGO_SPEC_MAP[3].slots);
    expect(rows).toHaveLength(1);
    expect(rows[0].index).toBe(0);
    expect(rows[0].value).toBe(5);
  });

  it('SOFT_ADT_IR 复用 GREEN 的定义', () => {
    expect(GH3220_ALGO_SPEC_MAP[15].slots).toEqual(GH3220_ALGO_SPEC_MAP[9].slots);
    expect(GH3220_ALGO_SPEC_MAP[15].slots.length).toBeGreaterThan(0);
  });
});
