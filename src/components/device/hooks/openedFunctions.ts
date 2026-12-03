import type { ChipProfile } from '../../../devices/types';

/**
 * 「已开启功能」集合的合并规则（计划 G2-S3）。
 *
 * 从 `useDeviceMetrics` 抽出来是为了可单测：规则本身是纯函数，
 * 留在 hook 里只能靠渲染整个设备页才能验证。
 *
 * 三个来源：
 *   ① 设备回读的 `openedFunc`（`GET_OPENED_FUNC`，只在主动刷新时更新）
 *   ② 实际收到过数据的功能（数据在流说明功能是开的）
 *   ③ 用户在配置页勾选的功能（`set_work_mode` 后 `openedFunc` 不刷新）
 */
export interface OpenedFunctionInput {
  openedFunc: number | null | undefined;
  observedFunctionIds: readonly number[];
  selectedFunctions: readonly string[];
}

export function buildOpenedFunctions(
  profile: ChipProfile,
  input: OpenedFunctionInput
): Set<string> {
  const keys = new Set<string>();

  const mask = (input.openedFunc ?? 0) >>> 0;
  if (mask !== 0) {
    for (const fn of profile.functions) {
      if ((mask & fn.mask) !== 0) keys.add(fn.key);
    }
  }

  for (const functionId of input.observedFunctionIds) {
    const fn = profile.functions.find((item) => item.id === functionId);
    if (fn) keys.add(fn.key);
  }

  for (const key of input.selectedFunctions) {
    // 只接受 profile 里真实存在的 key，避免拼写错误让指标意外「开启」
    if (profile.functions.some((fn) => fn.key === key)) keys.add(key);
  }

  return keys;
}
