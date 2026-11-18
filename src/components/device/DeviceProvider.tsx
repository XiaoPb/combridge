import React, { createContext, useContext, useMemo } from 'react';
import type { ChipProfile } from '../../devices/types';
import { getChipProfile } from '../../devices/registry';

interface DeviceContextValue {
  profile: ChipProfile;
}

const DeviceContext = createContext<DeviceContextValue | null>(null);

export const DeviceProvider: React.FC<{
  chipId: string;
  children: React.ReactNode;
}> = ({ chipId, children }) => {
  const value = useMemo(() => ({ profile: getChipProfile(chipId) }), [chipId]);
  return <DeviceContext.Provider value={value}>{children}</DeviceContext.Provider>;
};

export function useDevice(): DeviceContextValue {
  const ctx = useContext(DeviceContext);
  if (!ctx) {
    throw new Error('useDevice 必须在 DeviceProvider 内使用');
  }
  return ctx;
}
