/**
 * GH3036 采样控制（本轮新增）。
 *
 * 采样启停的真实入口一直是 RPC 命令 `S <funcBits> <0|1>`（原实现散落在
 * `pages/Protocol/Gh3036RpcList.tsx` 的行内处理函数里）。监控页要复用同一套
 * 语义，所以把「已勾选功能 → 功能位 → S 命令」抽成纯函数 + 一个 store 层的
 * action，避免两处各写一份。
 *
 * 行为约束（与既有实现保持一致，不可改）：
 * - 未勾选任何功能时**不发命令**，直接报错并返回 false
 * - `S` 命令的第二参数：0 = 开始采样，1 = 停止采样
 * - 命令失败时 `executeRpc` 会抛错，这里向上抛，由调用方决定怎么提示
 */

import { GH3036_FUNCTIONS } from './gh3036.profile';

/** 功能 key → 功能位（与 `GH3036_FUNCTIONS[].mask` 同源，避免两处维护） */
export const GH3036_FUNCTION_BITS: Record<string, number> = Object.fromEntries(
  GH3036_FUNCTIONS.map((fn) => [fn.key, fn.mask])
);

/**
 * 把已勾选的功能 key 列表压成功能位。
 *
 * 未知 key 被忽略（与既有 `bitMap[func] || 0` 的行为一致，不抛错）。
 */
export function encodeGh3036FunctionBits(selected: readonly string[]): number {
  return selected.reduce((acc, key) => acc | (GH3036_FUNCTION_BITS[key] ?? 0), 0);
}

/** 采样开关的 RPC 第二参数 */
export const SAMPLE_CTRL_START = '0';
export const SAMPLE_CTRL_STOP = '1';
