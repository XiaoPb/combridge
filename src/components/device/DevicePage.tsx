import React, { useEffect, useMemo, useRef } from 'react';
import { Alert, Spin } from 'antd';
import { useTranslation } from 'react-i18next';
import { useSearchParams } from 'react-router-dom';
import { usePageTabsStore } from '../../stores/pageTabsStore';
import { useMenuVisibilityStore } from '../../stores/menuVisibilityStore';
import { getChipProfile, visibleTabs } from '../../devices/registry';
import type { ChipProfile } from '../../devices/types';
import { DeviceProvider } from './DeviceProvider';
import { useDeviceStatus } from './hooks/useDeviceStatus';
import ConfigTab from './tabs/ConfigTab';
import MonitorTab from './tabs/MonitorTab';
import VersionTab from './tabs/VersionTab';
import FactoryTab from './tabs/FactoryTab';
import ThresholdTab from './tabs/ThresholdTab';
import DebugTab from './tabs/DebugTab';

/**
 * 统一设备页（计划 §5.1）。
 *
 * GH3036 与 GH3220 渲染**同一个组件**，只通过 `?chip=` 切换芯片；
 * 两芯片的 tab 集合长度与 key 完全相同（6 个），差异全部落在 profile 里。
 *
 * 视觉骨架与原先两页保持一致：顶部提示条 + 可滚动内容区。
 */

const TAB_RENDERERS: Record<string, React.ComponentType> = {
  config: ConfigTab,
  monitor: MonitorTab,
  version: VersionTab,
  factory: FactoryTab,
  threshold: ThresholdTab,
  debug: DebugTab,
};

/** 需要「未连接」提示的页签（与原先 GH3220 的行为一致） */
const CONNECTION_AWARE_TABS = new Set(['monitor', 'version', 'debug']);

const DevicePage: React.FC = () => {
  const [searchParams, setSearchParams] = useSearchParams();
  const { deviceChip, tabByChip, setDeviceChip, setDeviceTab } = usePageTabsStore();
  const { menuVisibility } = useMenuVisibilityStore();

  // URL 是芯片的权威来源：/device?chip=gh3220
  const chipFromUrl = searchParams.get('chip');
  const profile = useMemo(
    () => getChipProfile(chipFromUrl ?? deviceChip),
    [chipFromUrl, deviceChip]
  );

  const visibility = menuVisibility.home[profile.id as keyof typeof menuVisibility.home]
    ?.tabs as Record<string, boolean> | undefined;

  const tabs = useMemo(() => visibleTabs(profile, visibility), [profile, visibility]);

  const activeTabKey = useMemo(() => {
    const requested = tabByChip[profile.id];
    if (requested && tabs.some((tab) => tab.key === requested)) return requested;
    return tabs[0]?.key ?? 'monitor';
  }, [tabByChip, profile.id, tabs]);

  // URL ↔ store 同步（URL 优先，保证刷新/深链可用）
  const syncedRef = useRef<string>('');
  useEffect(() => {
    const target = chipFromUrl ?? profile.id;
    const signature = target;
    if (syncedRef.current === signature && chipFromUrl) return;
    syncedRef.current = signature;

    if (!chipFromUrl || chipFromUrl !== profile.id) {
      setSearchParams({ chip: profile.id }, { replace: true });
    }
    if (profile.id !== deviceChip) {
      setDeviceChip(profile.id);
    }
  }, [profile.id, chipFromUrl, deviceChip, setDeviceChip, setSearchParams]);

  // 当前页签不可见时回落到第一个可见页签
  useEffect(() => {
    if (tabs.length > 0 && !tabs.some((tab) => tab.key === activeTabKey)) {
      setDeviceTab(profile.id, tabs[0].key);
    }
  }, [tabs, activeTabKey, profile.id, setDeviceTab]);

  return (
    <DeviceProvider chipId={profile.id}>
      <DevicePageInner
        profile={profile}
        activeTabKey={activeTabKey}
        needsConnectionHint={CONNECTION_AWARE_TABS.has(activeTabKey)}
      />
    </DeviceProvider>
  );
};

const DevicePageInner: React.FC<{
  profile: ChipProfile;
  activeTabKey: string;
  needsConnectionHint: boolean;
}> = ({ profile, activeTabKey, needsConnectionHint }) => {
  const { t } = useTranslation(profile.ns);
  const { t: tCommon } = useTranslation('common');
  const { disconnected, error } = useDeviceStatus(profile.id);

  const ActiveRenderer = TAB_RENDERERS[activeTabKey] ?? MonitorTab;

  return (
    <div style={{ height: '100%', display: 'flex', flexDirection: 'column', overflow: 'hidden' }}>
      {error && (
        <Alert
          message={tCommon('common.error')}
          description={error}
          type="error"
          closable
          style={{ marginBottom: 8, flexShrink: 0 }}
        />
      )}
      {needsConnectionHint && disconnected && (
        <Alert
          message={t(
            profile.id === 'gh3220' ? 'capture.notConnected' : 'monitor.notConnected',
            { defaultValue: tCommon('common.notConnected') }
          )}
          type="warning"
          showIcon
          style={{ marginBottom: 8, flexShrink: 0 }}
        />
      )}
      <div style={{ flex: 1, overflow: 'auto', padding: '8px 8px 0 8px' }}>
        <ActiveRenderer />
      </div>
    </div>
  );
};

/** 外部（测试/调试）用：两芯片共用同一加载态 */
export const DevicePageFallback: React.FC = () => (
  <div style={{ display: 'flex', justifyContent: 'center', alignItems: 'center', height: '100%' }}>
    <Spin />
  </div>
);

export default DevicePage;
