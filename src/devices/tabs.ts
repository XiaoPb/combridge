/**
 * 统一 tab 定义构造器。
 *
 * 独立成模块，避免 `registry.ts` ↔ `*.profile.ts` 的循环依赖
 * （registry 需要 profiles 组合出 CHIP_PROFILES，profiles 又需要 tab 定义）。
 */

import {
  SettingOutlined,
  LineChartOutlined,
  InfoCircleOutlined,
  ExperimentOutlined,
  FileProtectOutlined,
  BugOutlined,
} from '@ant-design/icons';
import type { TabDef } from './types';

/** 统一 tab 顺序（两芯片一致，计划 §5.3 / §5.5） */
export const UNIFIED_TAB_KEYS = [
  'config',
  'monitor',
  'version',
  'factory',
  'threshold',
  'debug',
] as const;

export type DeviceTabKey = (typeof UNIFIED_TAB_KEYS)[number];

export const TAB_ICONS = {
  config: SettingOutlined,
  monitor: LineChartOutlined,
  version: InfoCircleOutlined,
  factory: ExperimentOutlined,
  threshold: FileProtectOutlined,
  debug: BugOutlined,
} as const;

/** 需要「未连接」提示的页签 */
const CONNECTION_AWARE_TABS: ReadonlySet<string> = new Set(['monitor', 'version', 'debug']);

/** 构造统一 tab 定义：两芯片只有 label 命名空间 / visibility 模块不同 */
export function buildDeviceTabs(ns: string, visibilityModule: string): TabDef[] {
  return UNIFIED_TAB_KEYS.map((key) => ({
    key,
    ns,
    labelKey: `tabs.${key}`,
    icon: TAB_ICONS[key],
    visibilityModule,
    requiresConnection: CONNECTION_AWARE_TABS.has(key),
  }));
}
