/**
 * GH3220 算法结果（ALGO_RESULT）语义表 —— 数据出处：厂商 `.superpowers/app_output_data_format_20241105.xlsx`
 *
 * 对应关系（计划 §4.4.1）：
 * - `result_format!AU2:AN2` 列头即 `ALGO_RESULT0..15`
 * - `record_format!AU3 = pstFrameInfo->pstAlgoResult->snResult[0]`
 *   ⇒ 列序 = SDK 结构体成员序
 * - 代码侧 `libs/gh-uprotocol/src/data/mod.rs:439-448` 把 `0x80|i` 的 TLV 解成
 *   `algo.push((i, value))` ⇒ **`algo` 的 index 即 `ALGO_RESULT<index>`**
 *
 * 注意：设备只上报 usResultBit 置位项，未上报的 index 在 `record.algo` 中不存在。
 */

import type { AlgoFunctionSpec, MetricDef } from '../types';

/** 逐功能 ALGO_RESULT 语义（11 个功能行，与仓库 GH3220_FUNCTION_LIST 的 id 对齐） */
export const GH3220_ALGO_SPECS: AlgoFunctionSpec[] = [
  {
    functionId: 1,
    key: 'hr',
    sheetName: 'HR 功能',
    slots: [
      { index: 0, nameZh: 'HBA心率值', nameEn: 'HBA heart rate', unit: 'bpm' },
      { index: 1, nameZh: '置信度分数', nameEn: 'Confidence', unit: '0~100' },
      { index: 2, nameZh: 'HBA信噪比', nameEn: 'HBA SNR', unit: 'dB' },
      { index: 3, nameZh: '忽略', nameEn: 'Ignored', ignored: true },
      { index: 4, nameZh: 'HBA运动状态', nameEn: 'HBA motion state' },
      { index: 5, nameZh: 'HBA运动场景', nameEn: 'HBA motion scene' },
      { index: 6, nameZh: '忽略', nameEn: 'Ignored', ignored: true },
      { index: 7, nameZh: '忽略', nameEn: 'Ignored', ignored: true },
    ],
  },
  {
    functionId: 7,
    key: 'ecg',
    sheetName: 'ECG 功能',
    slots: [
      { index: 0, nameZh: 'ECG算法结果', nameEn: 'ECG result', unit: '0.01 mV' },
      { index: 1, nameZh: '心率值', nameEn: 'Heart rate', unit: 'bpm' },
      { index: 2, nameZh: 'ECG算法结果(chnl2)', nameEn: 'ECG result (chnl2)' },
    ],
  },
  {
    functionId: 6,
    key: 'spo2',
    sheetName: 'SPO2功能',
    slots: [
      { index: 0, nameZh: 'SPO2 Value', nameEn: 'SpO2 value', unit: '%' },
      { index: 1, nameZh: 'SPO2 R Value', nameEn: 'SpO2 R value' },
      { index: 2, nameZh: 'SPO2 置信度', nameEn: 'SpO2 confidence' },
      {
        index: 3,
        nameZh: 'SPO2 valid_level',
        nameEn: 'SpO2 valid level',
        enumZh: {
          [-1]: '-1：缓存队列未推进或长度不足（首次出值前 / 运动调光异常）',
          [-2]: '-2：此前出过值，信号长时间异常，状态机已重置',
        },
        enumEn: {
          [-1]: '-1: buffer queue not advanced / too short',
          [-2]: '-2: signal abnormal for long, state machine reset',
        },
      },
      { index: 4, nameZh: '心率值', nameEn: 'Heart rate', unit: 'bpm' },
      {
        index: 5,
        nameZh: '数据无效标记',
        nameEn: 'Invalid data flags',
        enumZh: {
          0: 'bit0 运动异常 / bit1 手表朝向异常 / bit2 调光 / bit3 R值无效',
        },
        enumEn: {
          0: 'bit0 motion / bit1 watch orientation / bit2 dimming / bit3 R invalid',
        },
      },
    ],
  },
  {
    functionId: 2,
    key: 'hrv',
    sheetName: 'HRV 功能',
    slots: [
      { index: 0, nameZh: 'RRI心跳间隔', nameEn: 'RRI', unit: 'ms' },
      { index: 1, nameZh: 'RRI心跳间隔', nameEn: 'RRI', unit: 'ms' },
      { index: 2, nameZh: 'RRI心跳间隔', nameEn: 'RRI', unit: 'ms' },
      { index: 3, nameZh: 'RRI心跳间隔', nameEn: 'RRI', unit: 'ms' },
      { index: 4, nameZh: 'HRV置信度', nameEn: 'HRV confidence' },
      { index: 5, nameZh: 'RRI数量', nameEn: 'RRI count' },
    ],
  },
  {
    functionId: 3,
    key: 'hsm',
    sheetName: 'HSM 功能',
    // 表中标注「暂无」：无算法结果定义
    slots: [],
  },
  {
    functionId: 12,
    key: 'af',
    sheetName: 'AF 功能',
    slots: [
      {
        index: 0,
        nameZh: '房颤状态',
        nameEn: 'AF state',
        enumZh: { 0: '正常', 1: '房颤' },
        enumEn: { 0: 'Normal', 1: 'AF' },
      },
      { index: 1, nameZh: '房颤置信度', nameEn: 'AF confidence', unit: '0~100' },
      { index: 2, nameZh: '房颤次数', nameEn: 'AF count' },
    ],
  },
  {
    functionId: 11,
    key: 'resp',
    sheetName: 'RESP 功能',
    slots: [
      { index: 0, nameZh: '呼吸率', nameEn: 'Respiration rate', unit: 'rpm' },
      {
        index: 1,
        nameZh: '呼吸置信度',
        nameEn: 'Respiration confidence',
        unit: '≥80 高 / 50~80 中 / <20 低',
      },
    ],
  },
  {
    functionId: 10,
    key: 'bt',
    sheetName: 'BT功能',
    slots: [
      { index: 0, nameZh: '每帧输入的温度值(皮温)', nameEn: 'Skin temperature (per frame)' },
      { index: 1, nameZh: '每帧输入的温度值(环温)', nameEn: 'Ambient temperature (per frame)' },
    ],
  },
  {
    functionId: 4,
    key: 'fpbp',
    sheetName: 'BP功能',
    slots: [
      { index: 0, nameZh: '压力值', nameEn: 'Pressure' },
      { index: 1, nameZh: '中心力', nameEn: 'Center force' },
      { index: 2, nameZh: '稳定力', nameEn: 'Stable force' },
      { index: 3, nameZh: '压力上限', nameEn: 'Pressure upper limit' },
      { index: 4, nameZh: '压力下限', nameEn: 'Pressure lower limit' },
      { index: 5, nameZh: 'StopInfo', nameEn: 'Stop info' },
      { index: 6, nameZh: 'FeadBack提示信息', nameEn: 'Feedback hint' },
      { index: 7, nameZh: '压力位置调整信息', nameEn: 'Pressure position hint' },
    ],
  },
  {
    functionId: 9,
    key: 'soft_adt_green',
    sheetName: 'SOFT_ADT_GREEN',
    slots: [
      {
        index: 0,
        nameZh: '佩戴状态 + 疑似脱落',
        nameEn: 'Wear state + suspected off',
        enumZh: { 0: '默认', 1: '佩戴', 2: '脱落', 3: '非活体' },
        enumEn: { 0: 'Default', 1: 'Worn', 2: 'Off', 3: 'Not alive' },
      },
      { index: 1, nameZh: '活体检测置信度', nameEn: 'Liveness confidence' },
      {
        index: 2,
        nameZh: '佩戴质量',
        nameEn: 'Wear quality',
        enumZh: { 1: '紧佩戴', 2: '松佩戴', 3: '极度松佩戴', 4: '脱落' },
        enumEn: { 1: 'Tight', 2: 'Loose', 3: 'Very loose', 4: 'Off' },
      },
      { index: 3, nameZh: '脱落电容值1', nameEn: 'Off capacitance 1' },
      { index: 4, nameZh: '佩戴电容值1', nameEn: 'Worn capacitance 1' },
      { index: 5, nameZh: '脱落电容值2', nameEn: 'Off capacitance 2' },
      { index: 6, nameZh: '佩戴电容值2', nameEn: 'Worn capacitance 2' },
    ],
  },
  {
    functionId: 15,
    key: 'soft_adt_ir',
    sheetName: 'SOFT_ADT_IR',
    // 表中标注「同 SOFT_ADT_GREEN」
    slots: [],
  },
];

// SOFT_ADT_IR 复用 GREEN 的定义（厂商表：同 SOFT_ADT_GREEN）
const greenSlots = GH3220_ALGO_SPECS.find((spec) => spec.key === 'soft_adt_green')?.slots ?? [];
const irSpec = GH3220_ALGO_SPECS.find((spec) => spec.key === 'soft_adt_ir');
if (irSpec) irSpec.slots = greenSlots;

export const GH3220_ALGO_SPEC_MAP: Record<number, AlgoFunctionSpec> =
  GH3220_ALGO_SPECS.reduce<Record<number, AlgoFunctionSpec>>((acc, spec) => {
    acc[spec.functionId] = spec;
    return acc;
  }, {});

/** 取某功能某索引的语义；未定义返回 undefined */
export function getAlgoSlot(functionId: number, index: number) {
  return GH3220_ALGO_SPEC_MAP[functionId]?.slots.find((slot) => slot.index === index);
}

/**
 **GH3220 Monitor 指标卡定义**（计划 §4.4.5）。
 *
 * 索引全部来自厂商表，非推测。
 * HR 与 SpO2 的索引与 GH3036 的 `gh3036Store.ts:422-471` 完全一致，
 * 差别仅在 functionId（GH3036: SpO2=2/HRV=3；GH3220: SpO2=6/HRV=2）。
 */
export const GH3220_METRICS: MetricDef[] = [
  {
    key: 'hr',
    titleKey: 'metrics.hr',
    unit: 'bpm',
    source: { kind: 'algo', functionId: 1, index: 0 },
    confidence: { kind: 'algo', functionId: 1, index: 1 },
    secondary: {
      labelKey: 'metrics.snr',
      source: { kind: 'algo', functionId: 1, index: 2 },
    },
    thresholds: { warnBelow: 50, errorBelow: 30, warnAbove: 100, errorAbove: 120 },
    requiresFunction: 'hr',
  },
  {
    key: 'spo2',
    titleKey: 'metrics.spo2',
    unit: '%',
    source: { kind: 'algo', functionId: 6, index: 0 },
    confidence: { kind: 'algo', functionId: 6, index: 2 },
    secondary: {
      labelKey: 'metrics.rValue',
      source: { kind: 'algo', functionId: 6, index: 1 },
    },
    thresholds: { warnBelow: 95, errorBelow: 90 },
    requiresFunction: 'spo2',
  },
  {
    key: 'hrv',
    titleKey: 'metrics.hrv',
    unit: 'ms',
    source: { kind: 'algo', functionId: 2, index: 0 },
    confidence: { kind: 'algo', functionId: 2, index: 4 },
    secondary: {
      labelKey: 'metrics.rriCount',
      source: { kind: 'algo', functionId: 2, index: 5 },
    },
    requiresFunction: 'hrv',
  },
  {
    key: 'adt',
    titleKey: 'metrics.adt',
    // FLAG2 bit[0:1]：0 默认 / 1 佩戴 / 2 脱落 / 3 非活体
    source: { kind: 'flagBits', flagIndex: 2, bitFrom: 0, bitTo: 1 },
    confidence: { kind: 'flagBits', flagIndex: 2, bitFrom: 2, bitTo: 2 },
    requiresFunction: 'adt',
    format: {
      enumKeys: {
        0: 'metrics.adtDefault',
        1: 'metrics.adtWorn',
        2: 'metrics.adtOff',
        3: 'metrics.adtNotAlive',
      },
    },
  },
];
