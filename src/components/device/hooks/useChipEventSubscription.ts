import { useEffect } from 'react';
import type { ChipEventSubscriptionSpec } from '../../../devices/types';

/**
 * 芯片事件订阅的挂载期生命周期（计划 G0-S1）。
 *
 * 背景：GH3220 的 `subscribeEvents()` 原先由 `pages/Gh3220/index.tsx` 调用，
 * 该页面在统一设备页改造中被删除后订阅点丢失 —— 指标卡、波形、连接状态、
 * `gh3220:error`（CSV 写失败）全部不再刷新。
 *
 * 设计：由 profile 的 `events` 描述订阅器，设备页挂载时订阅、卸载时释放。
 * 芯片 store 内部已有 `subscribePromise` 幂等保护，React StrictMode 的
 * 双次调用不会注册两套监听。
 *
 * @param spec  芯片提供的事件订阅规格；GH3036 为 undefined（全局常驻订阅）
 */
export function useChipEventSubscription(
  spec: ChipEventSubscriptionSpec | undefined
): void {
  useEffect(() => {
    if (!spec) return;
    void spec.subscribe();
    return () => {
      spec.unsubscribe();
    };
    // 订阅/释放成对绑定在 spec 上：切芯片时 spec 变化 → 先卸载旧芯片再订阅新芯片
  }, [spec]);
}

export default useChipEventSubscription;
