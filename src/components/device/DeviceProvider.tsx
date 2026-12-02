import React, { createContext, useContext, useMemo } from 'react';
import type { ChipProfile } from '../../devices/types';
import { getChipProfile } from '../../devices/registry';
import { useChipEventSubscription } from './hooks/useChipEventSubscription';

interface DeviceContextValue {
  profile: ChipProfile;
}

const DeviceContext = createContext<DeviceContextValue | null>(null);

export const DeviceProvider: React.FC<{
  chipId: string;
  children: React.ReactNode;
}> = ({ chipId, children }) => {
  const value = useMemo(() => ({ profile: getChipProfile(chipId) }), [chipId]);

  // 芯片事件订阅随设备页生命周期（计划 G0-S1）。
  // 必须放在 Provider 内层组件才算「设备页挂载」，但 Provider 本身就是设备页的根，
  // 直接在这里调用即可；拆成内层组件只会多一层无意义的包装。
  useChipEventSubscription(value.profile.eventSubscription);

  return <DeviceContext.Provider value={value}>{children}</DeviceContext.Provider>;
};

export function useDevice(): DeviceContextValue {
  const ctx = useContext(DeviceContext);
  if (!ctx) {
    throw new Error('useDevice 必须在 DeviceProvider 内使用');
  }
  return ctx;
}
