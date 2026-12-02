import { beforeEach, describe, expect, it } from 'vitest';

/**
 * `gh3036Store.toggleSampling` 的行为锁定。
 *
 * 这两条是最容易回归、且后果最隐蔽的：
 * 1. 停止时用错功能位 → UI 显示已停止但设备仍在推数据
 * 2. 无互斥 → 连点两次下发两条 S 命令，isRunning 取决于完成顺序
 */

import { useGh3036Store } from './gh3036Store';

/** 直接替换 store 的 executeRpc：被测的是 toggleSampling 的编排逻辑 */
let rpcCalls: string[][] = [];

function resetStore() {
  rpcCalls = [];
  useGh3036Store.setState({
    samplingInFlight: false,
    runningFuncBits: null,
    executeRpc: async (key: string, params: string[]) => {
      rpcCalls.push([key, ...params]);
      return [];
    },
    rpcConfig: {
      ...useGh3036Store.getState().rpcConfig,
      isRunning: false,
      selectedFunctions: [],
    },
  });
}

describe('GH3036 采样启停', () => {
  beforeEach(() => {
    resetStore();
  });

  it('未勾选功能时不发命令并返回 false', async () => {
    useGh3036Store.setState({
      rpcConfig: { ...useGh3036Store.getState().rpcConfig, selectedFunctions: [] },
    });
    const ok = await useGh3036Store.getState().toggleSampling(true);
    expect(ok).toBe(false);
    expect(rpcCalls).toEqual([]);
  });

  it('开始用勾选功能位，并记住它', async () => {
    useGh3036Store.setState({
      rpcConfig: {
        ...useGh3036Store.getState().rpcConfig,
        selectedFunctions: ['adt', 'hr'],
      },
    });
    const ok = await useGh3036Store.getState().toggleSampling(true);
    expect(ok).toBe(true);
    expect(rpcCalls).toEqual([['S', '3', '0']]);
    expect(useGh3036Store.getState().runningFuncBits).toBe(0x003);
    expect(useGh3036Store.getState().rpcConfig.isRunning).toBe(true);
  });

  /**
   * 核心回归点：采样期间改了勾选，停止仍必须用**启动时**的功能位。
   * 用当前勾选去停会关错功能，真正在跑的那组继续推数据。
   */
  it('停止复用启动时的功能位，而不是当前勾选', async () => {
    useGh3036Store.setState({
      rpcConfig: {
        ...useGh3036Store.getState().rpcConfig,
        selectedFunctions: ['adt', 'hr'],
      },
    });
    await useGh3036Store.getState().toggleSampling(true);
    rpcCalls = [];

    // 采样进行中用户改了勾选
    useGh3036Store.setState({
      rpcConfig: {
        ...useGh3036Store.getState().rpcConfig,
        selectedFunctions: ['spo2'],
      },
    });

    const ok = await useGh3036Store.getState().toggleSampling(false);
    expect(ok).toBe(true);
    expect(rpcCalls).toEqual([['S', '3', '1']]);
    expect(useGh3036Store.getState().runningFuncBits).toBeNull();
    expect(useGh3036Store.getState().rpcConfig.isRunning).toBe(false);
  });

  it('命令失败时保持未运行状态', async () => {
    useGh3036Store.setState({
      executeRpc: async () => {
        throw new Error('boom');
      },
      rpcConfig: {
        ...useGh3036Store.getState().rpcConfig,
        selectedFunctions: ['hr'],
      },
    });

    const ok = await useGh3036Store.getState().toggleSampling(true);
    expect(ok).toBe(false);
    expect(useGh3036Store.getState().rpcConfig.isRunning).toBe(false);
    expect(useGh3036Store.getState().runningFuncBits).toBeNull();
    // 失败后必须释放互斥标志，否则后续永远点不动
    expect(useGh3036Store.getState().samplingInFlight).toBe(false);
  });

  it('在途时重复调用被拒绝，不会下发第二条命令', async () => {
    useGh3036Store.setState({
      samplingInFlight: true,
      rpcConfig: {
        ...useGh3036Store.getState().rpcConfig,
        selectedFunctions: ['hr'],
      },
    });

    const ok = await useGh3036Store.getState().toggleSampling(true);
    expect(ok).toBe(false);
    expect(rpcCalls).toEqual([]);
  });
});
