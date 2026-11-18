/**
 * `MetricDef` → 指标值投影（计划 §4.4 / W3）。
 *
 * 让 GH3036 与 GH3220 用同一套指标卡：两者的差别只是 `source` 的形态
 * （GH3036 已在 store 里算好，GH3220 要从 `record.algo` 里按索引取）。
 */

import type { MetricDef, MetricSource } from '../types';

/** GH3220 单条记录里与指标相关的部分（避免依赖完整 Gh3220Record 类型） */
export interface AlgoCarrier {
  functionId: number;
  /** `[(index, value)]`，index 即 `ALGO_RESULT<index>` */
  algo: ReadonlyArray<readonly [number, number]>;
  flags?: ReadonlyArray<number>;
}

export interface MetricReading {
  key: string;
  titleKey: string;
  unit?: string;
  /** 主值；null = 未收到（显示 `--`，不补 0） */
  value: number | null;
  confidence: number | null;
  secondary: { labelKey: string; value: number | null } | null;
  /** 枚举文案 i18n key（如 ADT 佩戴状态） */
  enumKey: string | null;
  /** 该指标依赖的功能是否开启 */
  active: boolean;
  /** 三态：用于数字着色 */
  tone: 'normal' | 'warning' | 'error';
}

type StoreLookup = (path: string) => unknown;

function toNumber(value: unknown): number | null {
  if (typeof value === 'number' && Number.isFinite(value)) return value;
  if (typeof value === 'string' && value.trim() !== '') {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return parsed;
  }
  return null;
}

function lookupAlgo(carriers: readonly AlgoCarrier[], functionId: number, index: number) {
  const carrier = carriers.find((item) => item.functionId === functionId);
  if (!carrier) return null;
  const hit = carrier.algo.find(([idx]) => idx === index);
  if (!hit) return null;
  const value = Number(hit[1]);
  return Number.isFinite(value) ? value : null;
}

function lookupFlagBits(carriers: readonly AlgoCarrier[], flagIndex: number, from: number, to: number) {
  const carrier = carriers.find((item) => Array.isArray(item.flags) && item.flags.length > flagIndex);
  const word = carrier?.flags?.[flagIndex];
  if (typeof word !== 'number') return null;
  const width = to - from + 1;
  const mask = (1 << width) - 1;
  return (word >>> from) & mask;
}

/**
 * 解析一个 MetricSource。
 *
 * - `algo`：从 carriers 里按 (functionId, index) 取，缺失返回 null
 * - `flagBits`：从 flags 里取位段
 * - `store`：从已有 store 字段取（GH3036 路径）
 */
export function resolveMetricSource(
  source: MetricSource,
  ctx: { carriers: readonly AlgoCarrier[]; store: StoreLookup }
): number | null {
  switch (source.kind) {
    case 'algo': {
      const raw = lookupAlgo(ctx.carriers, source.functionId, source.index);
      if (raw === null) return null;
      return typeof source.scale === 'number' ? raw * source.scale : raw;
    }
    case 'flagBits':
      return lookupFlagBits(
        ctx.carriers,
        source.flagIndex,
        source.bitFrom,
        source.bitTo ?? source.bitFrom
      );
    case 'store':
      return toNumber(ctx.store(source.path));
    default:
      return null;
  }
}

function toneOf(metric: MetricDef, value: number | null): MetricReading['tone'] {
  if (value === null || !metric.thresholds) return 'normal';
  const t = metric.thresholds;
  if (t.errorBelow !== undefined && value < t.errorBelow) return 'error';
  if (t.errorAbove !== undefined && value > t.errorAbove) return 'error';
  if (t.warnBelow !== undefined && value < t.warnBelow) return 'warning';
  if (t.warnAbove !== undefined && value > t.warnAbove) return 'warning';
  return 'normal';
}

/**
 * 计算单个指标读数。
 *
 * @param openedFunctions 设备回读的已开启功能 key 集合；`undefined` 表示未知（不据此置灰）
 */
export function computeMetricReading(
  metric: MetricDef,
  ctx: { carriers: readonly AlgoCarrier[]; store: StoreLookup },
  openedFunctions?: ReadonlySet<string>
): MetricReading {
  const value = resolveMetricSource(metric.source, ctx);
  const confidence = metric.confidence ? resolveMetricSource(metric.confidence, ctx) : null;
  const secondaryValue = metric.secondary
    ? resolveMetricSource(metric.secondary.source, ctx)
    : null;

  const active =
    metric.requiresFunction === undefined || openedFunctions === undefined
      ? true
      : openedFunctions.has(metric.requiresFunction);

  const enumKey =
    value !== null && metric.format?.enumKeys?.[value] !== undefined
      ? metric.format.enumKeys[value]
      : null;

  return {
    key: metric.key,
    titleKey: metric.titleKey,
    unit: metric.unit,
    value,
    confidence,
    secondary:
      metric.secondary && secondaryValue !== null
        ? { labelKey: metric.secondary.labelKey, value: secondaryValue }
        : metric.secondary
          ? { labelKey: metric.secondary.labelKey, value: null }
          : null,
    enumKey,
    active,
    tone: active ? toneOf(metric, value) : 'normal',
  };
}

/** 批量计算（Monitor 顶部一排指标卡） */
export function computeMetricReadings(
  metrics: readonly MetricDef[],
  ctx: { carriers: readonly AlgoCarrier[]; store: StoreLookup },
  openedFunctions?: ReadonlySet<string>
): MetricReading[] {
  return metrics.map((metric) => computeMetricReading(metric, ctx, openedFunctions));
}

/* -------------------------------------------------------------------------- */
/* 原始 ALGO_RESULT 展开表（计划 §4.4.5 rawTable）                              */
/* -------------------------------------------------------------------------- */

export interface AlgoRow {
  index: number;
  value: number | null;
  nameZh: string;
  nameEn: string;
  unit?: string;
  ignored: boolean;
}

/**
 * 把某功能的 `algo` 全量铺成表：**以表中定义为准**，
 * 缺失的 index 显示 `--`（设备只发置位项），未定义的 index 也展示原始值，
 * 保证「有数据但无专门指标卡」的功能（HSM / PWA / PWTT…）不会显示空白。
 */
export function buildAlgoRows(
  functionId: number,
  carriers: readonly AlgoCarrier[],
  slots: ReadonlyArray<{
    index: number;
    nameZh: string;
    nameEn: string;
    unit?: string;
    ignored?: boolean;
  }>
): AlgoRow[] {
  const carrier = carriers.find((item) => item.functionId === functionId);
  const received = new Map<number, number>(
    (carrier?.algo ?? []).map(([index, value]) => [index, value])
  );

  const defined = slots.map((slot) => ({
    index: slot.index,
    value: received.has(slot.index) ? received.get(slot.index)! : null,
    nameZh: slot.nameZh,
    nameEn: slot.nameEn,
    unit: slot.unit,
    ignored: Boolean(slot.ignored),
  }));

  // 设备上报了但表里没定义的 index，追加在末尾，避免信息丢失
  const extra: AlgoRow[] = [...received.entries()]
    .filter(([index]) => !slots.some((slot) => slot.index === index))
    .sort((a, b) => a[0] - b[0])
    .map(([index, value]) => ({
      index,
      value,
      nameZh: `ALGO_RESULT${index}（表内未定义）`,
      nameEn: `ALGO_RESULT${index} (undefined)`,
      ignored: false,
    }));

  return [...defined, ...extra];
}
