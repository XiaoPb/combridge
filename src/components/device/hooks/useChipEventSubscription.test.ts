// @vitest-environment happy-dom
import { describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { useChipEventSubscription } from './useChipEventSubscription';
import type { ChipEventSubscriptionSpec } from '../../../devices/types';

function makeSpec() {
  return {
    subscribe: vi.fn(async () => {}),
    unsubscribe: vi.fn(),
  } satisfies ChipEventSubscriptionSpec;
}

describe('useChipEventSubscription', () => {
  it('挂载时订阅、卸载时释放', () => {
    const spec = makeSpec();
    const { unmount } = renderHook(() => useChipEventSubscription(spec));

    expect(spec.subscribe).toHaveBeenCalledTimes(1);
    expect(spec.unsubscribe).not.toHaveBeenCalled();

    unmount();

    expect(spec.unsubscribe).toHaveBeenCalledTimes(1);
  });

  it('没有 spec（GH3036 走全局常驻订阅）时不做任何事', () => {
    const { unmount } = renderHook(() => useChipEventSubscription(undefined));
    expect(() => unmount()).not.toThrow();
  });

  it('切换芯片时先释放旧芯片再订阅新芯片', () => {
    const first = makeSpec();
    const second = makeSpec();

    const { rerender, unmount } = renderHook(
      ({ spec }: { spec: ChipEventSubscriptionSpec }) => useChipEventSubscription(spec),
      { initialProps: { spec: first } }
    );

    expect(first.subscribe).toHaveBeenCalledTimes(1);

    rerender({ spec: second });

    expect(first.unsubscribe).toHaveBeenCalledTimes(1);
    expect(second.subscribe).toHaveBeenCalledTimes(1);
    expect(second.unsubscribe).not.toHaveBeenCalled();

    unmount();
    expect(second.unsubscribe).toHaveBeenCalledTimes(1);
    // 旧芯片不会被二次释放
    expect(first.unsubscribe).toHaveBeenCalledTimes(1);
  });

  it('spec 引用不变时重复渲染不会重复订阅', () => {
    const spec = makeSpec();
    const { rerender, unmount } = renderHook(() => useChipEventSubscription(spec));

    rerender();
    rerender();

    expect(spec.subscribe).toHaveBeenCalledTimes(1);
    unmount();
    expect(spec.unsubscribe).toHaveBeenCalledTimes(1);
  });
});
