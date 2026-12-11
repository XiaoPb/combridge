/**
 * 产测页共享适配层（计划：gh3220-factory-ui-parity-plan 阶段 2）。
 *
 * 目标：GH3036 与 GH3220 的产测页在**操作体验上完全一致**，用户感觉不到芯片差异。
 * 做法是把「怎么跑」封进适配器，把「长什么样」收敛到 `FactoryTestView`。
 *
 * 硬约束：`FactoryTestView` 内部**不允许**出现 `if (chip === ...)`。
 * 芯片差异只能通过本文件的数据结构表达，否则很快又会退化成两套实现。
 */

import type { FactoryResultModel } from './FactoryResultPanel';

/** 产测运行状态（两芯片共用；与后端枚举一一对应） */
export type FactoryRunStatus =
  | 'idle'
  | 'running'
  | 'waiting_for_environment_switch'
  | 'completed'
  | 'failed'
  | 'stopped';

/** 配置卡片的单个字段类型 */
export type ConfigFieldKind = 'yaml' | 'dir' | 'info';

/**
 * 配置卡片的字段声明。
 *
 * 由芯片适配器提供，`FactoryTestView` 只负责按顺序渲染：
 * - `yaml`：选择产测配置（YAML / 目录内的 factory_config_*.yaml）
 * - `dir` ：选择厂商 ini 目录（仅 app 模式或 GH3036 需要）
 * - `info`：只读提示（例如「mcu 模式无需 ini」）
 */
export interface ConfigFieldSpec {
  key: string;
  kind: ConfigFieldKind;
  /** 字段标签的 i18n key（在芯片命名空间下） */
  labelKey: string;
  /** 当前值的展示文本；`info` 类字段用它作为提示语 */
  value: string | null;
  /** 未被选中时展示的占位文案 i18n key */
  placeholderKey?: string;
  /** 选择按钮的文案 i18n key（与字段标签分开，避免同页出现两个相同文案） */
  actionKey?: string;
  /**
   * 「获取配置」按钮：从仓库下载到本地（仅 GH3220 有卡控 YAML）。
   * 返回落盘路径，调用方据此回填字段 value。
   */
  onFetch?: () => Promise<string | null>;
  /** 获取按钮的文案 i18n key */
  fetchKey?: string;
  /** 是否禁用选择按钮（运行中） */
  disabled?: boolean;
  /** 选择动作；`info` 类字段没有 */
  onSelect?: () => void | Promise<void>;
  /** 附加说明（例如 mcu 提示），显示为次级文本 */
  hintKey?: string;
}

/** 配置校验的归一结果（两芯片口径不同，这里统一成"能不能跑"） */
export interface FactoryValidationView {
  /** 是否通过；`false` 时不允许启动 */
  valid: boolean;
  /** 是否正在校验中 */
  validating: boolean;
  /** 需要展示的错误（已拼成数组） */
  errors: string[];
  /** 配置摘要标签，例如「6 项 · 6 启用」或「ini 齐备」 */
  summary?: string | null;
  /**
   * 逐 ini 文件的匹配状态（仅 app 模式 / GH3036 有）。
   * 键为测项名，值为匹配到的文件名或 null。
   */
  iniFiles?: Record<string, string | null>;
  /** 解析得到的附加文件列表（GH3220 的 resolvedFiles） */
  resolvedFiles?: string[];
}

/** 进度视图 */
export interface FactoryProgressView {
  status: FactoryRunStatus;
  /** 0..1 */
  progress: number;
  /** 当前步骤标识（可空） */
  currentStep?: string | null;
  /** 面向用户的说明 */
  message?: string | null;
}

/**
 * 芯片适配器：产测页需要的全部能力。
 *
 * 两个实现（GH3036 / GH3220）都只做**数据映射 + 动作转发**，
 * 不包含任何布局代码。
 */
export interface FactoryTestAdapter {
  /** 仅用于 i18n 命名空间与结果面板的 UID 格式，不参与分支逻辑 */
  readonly ns: string;
  /** 结果面板：是否支持读取 UID */
  readonly supportsUid: boolean;
  /** 结果面板：UID 展示格式 */
  readonly uidFormat: 'bytes' | 'gh3220-mcu-words';

  readonly validation: FactoryValidationView | null;
  readonly progress: FactoryProgressView;
  readonly running: boolean;
  readonly canStart: boolean;
  /** 本轮耗时（毫秒）；未结束时为 null */
  readonly durationMs: number | null;
  readonly result: FactoryResultModel | null;

  /** 配置卡片字段（顺序即渲染顺序） */
  configFields(): ConfigFieldSpec[];
  /**
   * 配置卡片右上角的模式标签（GH3220 有 `app`/`mcu`，GH3036 恒为 `mcu`）。
   * 仅用于展示，不参与分支逻辑。
   */
  readonly modeTag?: { labelKey: string; color: string } | null;
  /** 配置卡片标题的 i18n key */
  readonly configTitleKey: string;
  /** 运行卡片标题的 i18n key */
  readonly runTitleKey: string;

  start(): Promise<void>;
  stop(): Promise<void>;
  confirmEnvironmentSwitch(): Promise<void>;
  refresh(): Promise<void>;
  /** 预留：页面挂载时同步一次后端状态 */
  sync?(): Promise<void>;
}

/** 状态 → 标签颜色的单一映射（两芯片共用，避免各写一套） */
export const FACTORY_STATUS_COLOR: Record<FactoryRunStatus, string> = {
  idle: 'default',
  running: 'processing',
  waiting_for_environment_switch: 'warning',
  completed: 'success',
  failed: 'error',
  stopped: 'default',
};

/** 状态 → i18n key 后缀（与 gh3220 `factory.status.*` 一致） */
export const FACTORY_STATUS_TEXT_KEY: Record<FactoryRunStatus, string> = {
  idle: 'factory.status.idle',
  running: 'factory.status.running',
  waiting_for_environment_switch: 'factory.status.waiting_for_environment_switch',
  completed: 'factory.status.completed',
  failed: 'factory.status.failed',
  stopped: 'factory.status.stopped',
};

/**
 * 进度条状态：失败红、完成绿、运行中流光、等待人工时静止。
 *
 * 等待人工操作时不能显示「还在跑」的流光动画，否则用户会以为程序卡住了。
 */
export function progressStatus(
  status: FactoryRunStatus
): 'active' | 'success' | 'exception' | 'normal' {
  if (status === 'failed') return 'exception';
  if (status === 'completed') return 'success';
  if (status === 'running') return 'active';
  return 'normal';
}
