/**
 * 主题令牌的**单一来源**（计划 §6.1）。
 *
 * 此前两套真相：`App.tsx:242` 硬编码 `#1890ff`，`styles/variables.css:2` 又定义了同名变量；
 * `pages/Spo2Ref/index.tsx` 还嵌套了第二个 ConfigProvider 重复硬编码主色。
 * 现在统一从这里取，CSS 变量与 AntD token 同源。
 */

import { theme, type ThemeConfig } from 'antd';

/** 与 `src/styles/variables.css` 的 `:root` 保持同值 */
export const palette = {
  primary: '#1890ff',
  success: '#52c41a',
  warning: '#faad14',
  error: '#ff4d4f',
  info: '#1890ff',
} as const;

/** 4 基准间距标尺（补上了原先缺失的 12px 档，见计划 §6.1 / R3） */
export const spacing = {
  xxs: 4,
  xs: 8,
  sm: 12,
  md: 16,
  lg: 24,
  xl: 32,
} as const;

export const radius = {
  sm: 4,
  base: 6,
  lg: 8,
} as const;

/**
 * 构建 ConfigProvider 主题。
 *
 * 保持现有视觉（主色/圆角/字号不变），只把硬编码值收敛为一处；
 * 组件级 token 逐步覆盖，不在本轮大改深色主题（见计划 R2）。
 */
export function buildThemeConfig(isDark: boolean): ThemeConfig {
  return {
    algorithm: isDark ? theme.darkAlgorithm : theme.defaultAlgorithm,
    token: {
      colorPrimary: palette.primary,
      colorSuccess: palette.success,
      colorWarning: palette.warning,
      colorError: palette.error,
      colorInfo: palette.info,
      borderRadius: radius.base,
      fontSize: 14,
    },
    components: {
      // 设备页大量使用 size="small" 的卡片，统一紧凑内边距
      Card: { bodyPaddingSM: spacing.xs },
      Table: { paddingSM: spacing.xxs },
    },
  };
}
