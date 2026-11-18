/**
 * 芯片注册表：唯一真相。
 *
 * - `tabs`：两芯片**长度与 key 完全相同**（计划 §5.3/§5.5）
 * - `firstVisibleTab(chip)`：替代原先散落在 Sidebar / 各 TitleTabs / Home 的三份实现
 */

import {
  SettingOutlined,
  LineChartOutlined,
  InfoCircleOutlined,
  ExperimentOutlined,
  FileProtectOutlined,
  BugOutlined,
  HeartOutlined,
  ThunderboltOutlined,
} from '@ant-design/icons';
import type { ChipProfile, TabDef } from './types';
import { GH3036_PROFILE } from './gh3036.profile';
import { GH3220_PROFILE } from './gh3220.profile';

export const CHIP_PROFILES: ChipProfile[] = [GH3036_PROFILE, GH3220_PROFILE];

export const DEFAULT_CHIP_ID = 'gh3036';

export function getChipProfile(chipId: string | null | undefined): ChipProfile {
  return CHIP_PROFILES.find((profile) => profile.id === chipId) ?? GH3036_PROFILE;
}

export function isKnownChip(chipId: string | null | undefined): boolean {
  return CHIP_PROFILES.some((profile) => profile.id === chipId);
}

/** 统一 tab 顺序（两芯片一致） */
export const UNIFIED_TAB_KEYS = [
  'config',
  'monitor',
  'version',
  'factory',
  'threshold',
  'debug',
] as const;

export const TAB_ICONS = {
  config: SettingOutlined,
  monitor: LineChartOutlined,
  version: InfoCircleOutlined,
  factory: ExperimentOutlined,
  threshold: FileProtectOutlined,
  debug: BugOutlined,
} as const;

/** 构造统一的 tab 定义：两芯片只有 label 命名空间不同 */
export function buildDeviceTabs(ns: string): TabDef[] {
  return UNIFIED_TAB_KEYS.map((key) => ({
    key,
    ns,
    labelKey: `tabs.${key}`,
    icon: TAB_ICONS[key],
    visibilityModule: 'gh3036', // 运行时按 profile.id 覆盖
    requiresConnection: key === 'monitor' || key === 'version' || key === 'debug',
  }));
}

/** 芯片图标（侧栏/首页/切换器共用） */
export const CHIP_ICONS = {
  gh3036: HeartOutlined,
  gh3220: ThunderboltOutlined,
} as const;

/**
 * 取某芯片第一个可见 tab。
 *
 * @param visibility `menuVisibility.home[module].tabs`
 */
export function firstVisibleTab(
  profile: ChipProfile,
  visibility: Record<string, boolean> | undefined
): string {
  const visible = profile.tabs.find((tab) => visibility?.[tab.key] !== false);
  return (visible ?? profile.tabs[0]).key;
}

/** 过滤出可见 tab（保持 profile.tabs 的顺序） */
export function visibleTabs(
  profile: ChipProfile,
  visibility: Record<string, boolean> | undefined
): TabDef[] {
  return profile.tabs.filter((tab) => visibility?.[tab.key] !== false);
}

export { GH3036_PROFILE, GH3220_PROFILE };
