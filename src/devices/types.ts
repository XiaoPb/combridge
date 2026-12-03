/**
 * 芯片描述文件契约（`docs/superpowers/plans/2026-11-18-gh-device-unified-ui-redesign.md` §4）
 *
 * DevicePage 只认识 `ChipProfile`，不认识具体芯片。
 * GH3036 / GH3220 的全部差异都表达为数据，落在 `src/devices/*.profile.ts` 里。
 */

import type { ComponentType } from 'react';
import type { Gh3220Lang } from '../constants/gh3220Functions';

/* -------------------------------------------------------------------------- */
/* 通用                                                                        */
/* -------------------------------------------------------------------------- */

export type NamedValue = { key: string; label: Record<Gh3220Lang, string>; value: number | string };

export interface BitInfo {
  key: string;
  nameZh: string;
  nameEn: string;
  bit: number;
}

export interface FunctionBitInfo {
  id: number;
  key: string;
  abbr: string;
  nameZh: string;
  nameEn: string;
  mask: number;
  maxChannels?: number;
}

/* -------------------------------------------------------------------------- */
/* 命令参数（沿用 GH3220 V3 schema，两芯片共用）                                */
/* -------------------------------------------------------------------------- */

export type ParamKind =
  | 'functionMask'
  | 'bitmask'
  | 'enum'
  | 'bool'
  | 'boundedNumber'
  | 'file'
  | 'directory'
  | 'hex'
  | 'numberList'
  | 'text';

export type FieldOption = { value: string; label: string };
export type ParamRaw = string | string[];
export type CommandGroup = 'status' | 'sampling' | 'register' | 'debug' | 'config' | 'factory';

export interface OptionContext {
  lang: Gh3220Lang;
  selectedFunctions: string[];
  discoveredWriteUuids?: string[];
  discoveredNotifyUuids?: string[];
}

export interface ParamDef {
  /** 同时是 i18n key：`commands.fields.<key>` */
  key: string;
  kind: ParamKind;
  /** 语义值：多选为 string[]，其余为 string；`custom:<value>` 表示自定义值 */
  defaultValue: ParamRaw;
  options?: FieldOption[] | ((ctx: OptionContext) => FieldOption[]);
  min?: number;
  max?: number;
  required?: boolean;
  /** 仅用于表单标签；缺省时回落到 `commands.fields.<key>` */
  labelKey?: string;
  encode: (raw: ParamRaw, ctx: OptionContext) => unknown;
  validate?: (raw: ParamRaw, ctx: OptionContext) => string | null;
}

/**
 * 声明式后端绑定（替换原先的 invoke 闭包，使描述可序列化/可校验）。
 *
 * - `api`：目标 API 对象上的方法名
 * - `args`：形参名 → 编码后字段名的映射，按数组顺序传给方法
 */
export interface CommandBinding {
  api: string;
  args?: string[];
}

export interface CommandDef {
  /** 唯一 key。`typed` transport 下 ≡ API 方法名；同时是 i18n key `commands.list.<key>` */
  key: string;
  /** UProtocol CMD 号（仅展示用）；`--` 表示复合/纯状态命令 */
  cmd: string;
  group: CommandGroup;
  params: ParamDef[];
  /** 声明式绑定；缺省表示该命令无后端调用（纯本地动作） */
  binding?: CommandBinding;
  /** rpc transport 专用：RPC key + 参数顺序（GH3036：`executeRpc(key, string[])`） */
  rpc?: { key: string; paramOrder: string[] };
  danger?: boolean;
  confirmKey?: string;
  confirmWhen?: (encoded: Record<string, unknown>) => boolean;
  /** 逃生口：需要跨多条 invoke 组合时使用 */
  customInvoke?: (encoded: Record<string, unknown>) => Promise<unknown>;
}

/* -------------------------------------------------------------------------- */
/* 算法结果 → 指标（GH3220「识别数据」的核心，见计划 §4.4）                       */
/* -------------------------------------------------------------------------- */

export type MetricSource =
  /** record.algo 中的 (functionId, index)；scale 缺省为 1 */
  | { kind: 'algo'; functionId: number; index: number; scale?: number }
  /** 已在 store 里的字段路径，如 `vitalSigns.hr` */
  | { kind: 'store'; path: string }
  /** 从 FLAG 位段取值，如 ADT 的 FLAG2.bit[0:1] */
  | { kind: 'flagBits'; flagIndex: number; bitFrom: number; bitTo?: number };

export interface MetricValueFormat {
  /** 小数位，缺省 0 */
  digits?: number;
  suffix?: string;
  /** 枚举文案：值 → i18n key（如 ADT 佩戴状态） */
  enumKeys?: Record<number, string>;
}

export interface MetricDef {
  key: string;
  titleKey: string;
  unit?: string;
  source: MetricSource;
  confidence?: MetricSource;
  secondary?: { labelKey: string; source: MetricSource };
  thresholds?: { warnBelow?: number; errorBelow?: number; warnAbove?: number; errorAbove?: number };
  /** 该指标依赖的功能位 key；未开启时显示「未开启」 */
  requiresFunction?: string;
  format?: MetricValueFormat;
}

/* -------------------------------------------------------------------------- */
/* 波形                                                                        */
/* -------------------------------------------------------------------------- */

export interface ChartSpec {
  id: string;
  nameKey: string;
  /** 数据模式下拉（GH3036: ipd/rawdata；GH3220: raw/agc） */
  modes: { value: string; labelKey: string }[];
  defaultMode: string;
  height: number;
}

/* -------------------------------------------------------------------------- */
/* 版本                                                                        */
/* -------------------------------------------------------------------------- */

export interface VersionRead {
  key: string;
  /** 后端读取该类型版本时使用的数值；GH3220 用 */
  typeValue?: number;
  titleKey: string;
  descriptionKey?: string;
}

export interface VersionSpec {
  titleKey: string;
  reads: VersionRead[];
  /** 'per-row' = 每行单独读（GH3036）；'batch' = 一次读全部（GH3220） */
  strategy: 'per-row' | 'batch';
}

/* -------------------------------------------------------------------------- */
/* CSV                                                                         */
/* -------------------------------------------------------------------------- */

export interface CsvSpec {
  /** Preferences 树中的位置（仅展示/调试用） */
  prefsKey: string;
  /** 更新 CSV 偏好用的 Tauri 命令 */
  updateCommand: string;
  /** 默认输出根目录策略；统一保持 `exe_data`（不改默认，见 Q5） */
  defaultDirMode: 'exe_data' | 'app_data';
  /** 子目录策略：按功能名（两芯片同构） */
  subdirMode: 'function-name' | 'flat';
  /** function_id → 子目录/文件名所用的功能名 */
  functionNameTable: Record<number, string>;
  /** 文件名模板（仅用于 UI 预览） */
  fileNameTemplate: string;
  /** 是否有首行 JSON 信息行 */
  infoRow: boolean;
  supportsForceNewFile: boolean;
  supportsIdleClose: boolean;
  supportsChannelOverride: boolean;
}

/* -------------------------------------------------------------------------- */
/* 通道 / 链路                                                                  */
/* -------------------------------------------------------------------------- */

export type TransportSpec =
  | {
      kind: 'typed';
      /** 链路选择项 */
      links: { value: string; labelKey: string }[];
      /** 连接前置动作说明（GH3220 需 discover→subscribe→等首帧） */
      connectPrep: 'discover-then-subscribe' | 'direct';
      /** BLE 服务/UUID 默认值 */
      bleDefaults?: { service: string; write: string; notify: string };
      /** 是否支持 TCP 调试通道 */
      debugTcp: boolean;
    }
  | {
      kind: 'rpc';
      links: { value: string; labelKey: string }[];
      /** RPC 键集合（GH3036: V/W/R/B/C/D/L/S/P/M/TS/TM/FS/FG） */
      rpcKeys: string[];
      bleDefaults?: { service: string; write: string; notify: string };
      debugTcp: boolean;
    };

/* -------------------------------------------------------------------------- */
/* Tab                                                                         */
/* -------------------------------------------------------------------------- */

export interface TabDef {
  key: string;
  /** i18n 命名空间，缺省继承 profile.ns */
  ns?: string;
  /** 标签 i18n key，统一 `tabs.<key>` */
  labelKey: string;
  icon: ComponentType;
  /** 菜单可见性路径：menuVisibility.home.<visibilityModule>.tabs.<key> */
  visibilityModule: string;
  /** 未连接时是否显示提示条 */
  requiresConnection?: boolean;
}

export interface DebugSectionDef {
  key: string;
  titleKey: string;
  /** 该分区渲染的命令子集 */
  commandKeys: string[];
  /** 额外的自定义面板（如 TCP 调试、事件表） */
  panel?: 'events' | 'tcp' | 'capture-summary';
  defaultOpen?: boolean;
}

/* -------------------------------------------------------------------------- */
/* 事件订阅                                                                    */
/* -------------------------------------------------------------------------- */

/**
 * 芯片事件的订阅生命周期（计划 G0-S1）。
 *
 * 统一设备页挂载时订阅、卸载时释放。GH3036 由 `services/eventListeners.ts`
 * 常驻订阅（App 启动一次），因此**不提供**该字段；GH3220 原先的订阅点
 * 藏在已删除的 `pages/Gh3220/index.tsx` 里，需要由设备页接管。
 */
export interface ChipEventSubscriptionSpec {
  subscribe: () => Promise<void>;
  unsubscribe: () => void;
}

/* -------------------------------------------------------------------------- */
/* 芯片 Profile                                                                */
/* -------------------------------------------------------------------------- */

/** 产测能力：full = 完整实现，placeholder = 预留占位 */
export type FactoryCapability = 'full' | 'placeholder';

/**
 * 产测占位页列出的「接入需要什么」（计划 G2-S4）。
 *
 * 必须由芯片描述文件提供：GH3220 的芯片配置来自厂商功能配置工具导出的 ini，
 * 与 GH3036 的 YAML + 寄存器文件约定不同，写死会在占位页给出误导信息。
 */
export interface FactoryPrerequisite {
  labelKey: string;
  /** 展示用值（等宽字体）；多段用 ` / ` 分隔 */
  value: string;
}

export interface ChipProfile {
  /** 稳定 id，同时是路由参数 `?chip=` 与 preferences key */
  id: string;
  /** i18n 命名空间，统一 `tabs.*` 前缀 */
  ns: string;
  /** 标题栏/首页显示名 */
  labelKey: string;
  /** 切换器短名 */
  shortLabel: string;
  icon: ComponentType;

  transport: TransportSpec;
  /** tab 注册表（唯一真相；两芯片 key 集合完全相同） */
  tabs: TabDef[];
  commands: CommandDef[];
  functions: FunctionBitInfo[];
  workModes?: NamedValue[];
  events?: BitInfo[];
  metrics: MetricDef[];
  charts: ChartSpec[];
  version: VersionSpec;
  csv: CsvSpec;
  debugSections: DebugSectionDef[];
  factory: {
    test: FactoryCapability;
    threshold: FactoryCapability;
    /** 占位页列出的接入前置条件（两芯片不同，见 G2-S4） */
    prerequisites: FactoryPrerequisite[];
  };
  /** 设备名过滤（BLE 扫描时高亮/筛选，可空） */
  deviceNameHints?: string[];
  /** 芯片事件订阅（缺省表示由全局常驻订阅负责，见 `ChipEventSubscriptionSpec`） */
  eventSubscription?: ChipEventSubscriptionSpec;
}

/** 统一后的 tab 顺序（两芯片一致，见计划 §5.3 / §5.5） */
export const DEVICE_TAB_KEYS = [
  'config',
  'monitor',
  'version',
  'factory',
  'threshold',
  'debug',
] as const;

export type DeviceTabKey = (typeof DEVICE_TAB_KEYS)[number];

/** 各功能行在 ALGO_RESULT 中的语义（厂商表 result_format，见计划 §4.4.2） */
export interface AlgoSlotInfo {
  index: number;
  nameZh: string;
  nameEn: string;
  unit?: string;
  /** 该索引在表中被标记为「忽略」 */
  ignored?: boolean;
  /** 枚举文案：值 → 文案 */
  enumZh?: Record<number, string>;
  enumEn?: Record<number, string>;
}

export interface AlgoFunctionSpec {
  functionId: number;
  key: string;
  /** 表中功能行名（用于溯源） */
  sheetName: string;
  slots: AlgoSlotInfo[];
}
