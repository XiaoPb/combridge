import React from 'react';
import { useTranslation } from 'react-i18next';
import { Segmented } from 'antd';
import { usePageTabsStore } from '../../stores/pageTabsStore';
import { useMenuVisibilityStore } from '../../stores/menuVisibilityStore';
import { CHIP_PROFILES, getChipProfile, visibleTabs } from '../../devices/registry';

/**
 * 设备页标题栏（计划 §5.4，Q2 决策已合并菜单）。
 *
 * 同一个组件同时承担：
 * ① 芯片切换器（用 AntD `<Segmented>`，自带 radiogroup 语义与键盘支持）
 * ② 当前芯片的页签列表（由 `profile.tabs` + 菜单可见性驱动）
 *
 * 原先 GH3036TitleTabs / Gh3220TitleTabs 两份实现已删除。
 */
const DeviceTitleTabs: React.FC<{ chipId: string }> = ({ chipId }) => {
  const { deviceChip, tabByChip, setDeviceChip, setDeviceTab } = usePageTabsStore();
  const { menuVisibility } = useMenuVisibilityStore();

  const activeChip = getChipProfile(chipId ?? deviceChip);
  const { t } = useTranslation(activeChip.ns);

  const tabVisibility = menuVisibility.home[activeChip.id as keyof typeof menuVisibility.home]
    ?.tabs as Record<string, boolean> | undefined;

  const tabs = visibleTabs(activeChip, tabVisibility);
  const activeKey = (() => {
    const requested = tabByChip[activeChip.id];
    if (requested && tabs.some((tab) => tab.key === requested)) return requested;
    return tabs[0]?.key ?? '';
  })();

  return (
    <div className="title-tabs-container">
      <Segmented
        size="small"
        value={activeChip.id}
        options={CHIP_PROFILES.map((profile) => ({
          value: profile.id,
          label: profile.shortLabel,
        }))}
        onChange={(value) => setDeviceChip(String(value))}
        aria-label={t('switchChip', { defaultValue: '切换芯片' })}
        style={{ marginRight: 12 }}
      />
      <div
        className="title-tabs-container"
        role="tablist"
        aria-label={t('tabsLabel', { defaultValue: '设备页签' })}
      >
        {tabs.map((tab) => {
          const Icon = tab.icon;
          const isActive = tab.key === activeKey;
          return (
            <button
              key={tab.key}
              type="button"
              role="tab"
              aria-selected={isActive}
              tabIndex={isActive ? 0 : -1}
              className={`title-bar-tab ${isActive ? 'active' : ''}`}
              onClick={() => setDeviceTab(activeChip.id, tab.key)}
            >
              <Icon aria-hidden="true" />
              <span>{t(tab.labelKey)}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
};

export default DeviceTitleTabs;
