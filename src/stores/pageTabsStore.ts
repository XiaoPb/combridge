import { create } from 'zustand';
import { DEFAULT_CHIP_ID, isKnownChip } from '../devices/registry';

/**
 * 页面内页签状态。
 *
 * 计划 §5.4.2（Q2 决策）：侧栏两项合并为「设备」一项，芯片在页内切换。
 * - `deviceChip`：当前芯片
 * - `tabByChip`：**按芯片分别记忆**当前页签，切走再切回不重置
 *
 * 旧字段（gh3036ActiveTab / gh3220ActiveTab）已删除，统一走 device*。
 */
interface PageTabsState {
  systemActiveTab: 'info' | 'logs' | 'settings' | 'integration';
  protocolActiveTab: 'editor' | 'bind';
  waveformActiveTab: 'realtime' | 'csvLoader';
  otaActiveTab: 'upgrade' | 'history';

  deviceChip: string;
  tabByChip: Record<string, string>;

  setSystemActiveTab: (tab: 'info' | 'logs' | 'settings' | 'integration') => void;
  setProtocolActiveTab: (tab: 'editor' | 'bind') => void;
  setWaveformActiveTab: (tab: 'realtime' | 'csvLoader') => void;
  setOtaActiveTab: (tab: 'upgrade' | 'history') => void;

  /** 切换芯片（保持各自上次的页签） */
  setDeviceChip: (chipId: string) => void;
  /** 设置某芯片的当前页签 */
  setDeviceTab: (chipId: string, tabKey: string) => void;
  /** 同时切芯片与页签（侧栏/首页跳转用） */
  openDevice: (chipId: string, tabKey: string) => void;
  /** 当前芯片的页签 */
  currentDeviceTab: () => string;
}

const DEFAULT_TABS: Record<string, string> = {
  gh3036: 'monitor',
  gh3220: 'monitor',
};

export const usePageTabsStore = create<PageTabsState>((set, get) => ({
  systemActiveTab: 'info',
  protocolActiveTab: 'editor',
  waveformActiveTab: 'realtime',
  otaActiveTab: 'upgrade',

  deviceChip: DEFAULT_CHIP_ID,
  tabByChip: { ...DEFAULT_TABS },

  setSystemActiveTab: (tab) => set({ systemActiveTab: tab }),
  setProtocolActiveTab: (tab) => set({ protocolActiveTab: tab }),
  setWaveformActiveTab: (tab) => set({ waveformActiveTab: tab }),
  setOtaActiveTab: (tab) => set({ otaActiveTab: tab }),

  setDeviceChip: (chipId) => {
    if (!isKnownChip(chipId) || chipId === get().deviceChip) return;
    set({ deviceChip: chipId });
  },

  setDeviceTab: (chipId, tabKey) =>
    set((state) => ({
      tabByChip: { ...state.tabByChip, [chipId]: tabKey },
    })),

  openDevice: (chipId, tabKey) => {
    const chip = isKnownChip(chipId) ? chipId : DEFAULT_CHIP_ID;
    set((state) => ({
      deviceChip: chip,
      tabByChip: { ...state.tabByChip, [chip]: tabKey },
    }));
  },

  currentDeviceTab: () => {
    const { deviceChip, tabByChip } = get();
    return tabByChip[deviceChip] ?? DEFAULT_TABS[deviceChip] ?? 'monitor';
  },
}));
