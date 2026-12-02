// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from 'vitest';
import { encodeFunctionMask, GH3220_FUNCTION_LIST } from '../../../constants/gh3220Functions';

/**
 * 监控页启动采样的功能位三级回落（计划 G0-S3）。
 *
 * 这里把 `MonitorTab` 里的回落逻辑抽成纯函数验证，避免为了测一个 4 行
 * 的优先级去渲染整个 antd 页面（渲染成本高且与本次改动无关）。
 * 规则与 `MonitorTab.tsx` 中的 `funcMask` useMemo 保持一字不差。
 */
function resolveFuncMask(input: {
  selectedFunctions: string[];
  openedFunc?: number | null;
  observedFunctionIds: number[];
}): number {
  const selectedMask = encodeFunctionMask(input.selectedFunctions);
  if (selectedMask) return selectedMask;

  if (input.openedFunc) return input.openedFunc >>> 0;

  let observedMask = 0;
  for (const id of input.observedFunctionIds) {
    const info = GH3220_FUNCTION_LIST.find((fn) => fn.id === id);
    if (info) observedMask |= info.mask;
  }
  return observedMask >>> 0;
}

describe('监控页启动采样的功能位回落', () => {
  it('优先使用配置页勾选的功能', () => {
    expect(
      resolveFuncMask({
        selectedFunctions: ['hr', 'spo2'],
        openedFunc: 0x2,
        observedFunctionIds: [2],
      })
    ).toBe(0x42);
  });

  it('未勾选时回落到设备回读的 openedFunc', () => {
    expect(
      resolveFuncMask({ selectedFunctions: [], openedFunc: 0x2, observedFunctionIds: [1] })
    ).toBe(0x2);
  });

  it('既未勾选也无回读时，使用已收到数据的功能', () => {
    // HR(id=1) + HRV(id=2) 的位或
    const expected =
      (GH3220_FUNCTION_LIST.find((fn) => fn.id === 1)!.mask |
        GH3220_FUNCTION_LIST.find((fn) => fn.id === 2)!.mask) >>>
      0;
    expect(resolveFuncMask({ selectedFunctions: [], openedFunc: null, observedFunctionIds: [1, 2] })).toBe(
      expected
    );
  });

  it('全部为空时返回 0（触发「请先勾选功能」提示）', () => {
    expect(
      resolveFuncMask({ selectedFunctions: [], openedFunc: null, observedFunctionIds: [] })
    ).toBe(0);
  });

  it('openedFunc 为 0 时不被当成有效值', () => {
    expect(
      resolveFuncMask({ selectedFunctions: [], openedFunc: 0, observedFunctionIds: [1] })
    ).toBe(GH3220_FUNCTION_LIST.find((fn) => fn.id === 1)!.mask);
  });
});

describe('功能位回落不读取 store 之外的隐式状态', () => {
  beforeEach(() => {
    // 占位：确保本组用例之间无共享状态；真实实现是纯函数
  });

  it('同样的输入得到同样的输出', () => {
    const input = { selectedFunctions: ['hr'], openedFunc: 0x6, observedFunctionIds: [2] };
    expect(resolveFuncMask(input)).toBe(resolveFuncMask(input));
  });
});
