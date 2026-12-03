import { useMemo } from 'react';
import { useGh3036Store } from '../../../stores/gh3036Store';
import { useGh3220Store } from '../../../stores/gh3220Store';

/**
 * 归一化的设备连接状态。
 *
 * 两个 store 的状态字段形状不同（GH3036 用通道配置，GH3220 用 Gh3220Status），
 * 这里收敛成 DevicePage 需要的两个布尔/字符串。
 */
export interface DeviceStatus {
  disconnected: boolean;
  error: string | null;
}

export function useDeviceStatus(chipId: string): DeviceStatus {
  const gh3036Error = useGh3036Store((s) => s.error);
  const gh3036Tx = useGh3036Store((s) => s.txChannel);
  const gh3220Error = useGh3220Store((s) => s.error);
  const gh3220State = useGh3220Store((s) => s.status.state);

  return useMemo(() => {
    if (chipId === 'gh3220') {
      return { disconnected: gh3220State === 'disconnected', error: gh3220Error };
    }
    // GH3036：有收发通道且已连接才算「已连接」
    return { disconnected: !gh3036Tx, error: gh3036Error };
  }, [chipId, gh3036Error, gh3036Tx, gh3220Error, gh3220State]);
}
