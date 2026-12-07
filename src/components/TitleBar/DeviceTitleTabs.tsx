import React, { useCallback } from 'react';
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
 * 芯片来源以 URL `?chip=` 为准（与 DevicePage 一致），否则切换芯片后
 * 标题栏仍停留在旧芯片，页签与内容不同步。
 */
const DeviceTitleTabs: React.FC = () => {
  const { deviceChip, tabByChip, setDeviceTab, openDevice } = usePageTabsStore();
  const { menuVisibility } = useMenuVisibilityStore();

  // 以 store 为唯一权威（与 DevicePage 一致）：URL 只负责首屏恢复，
  // 由 DevicePage 负责回写，避免两处各自推导导致标题栏与内容区不一致。
  const activeChip = getChipProfile(deviceChip);

  // 注意：useTranslation(ns) 的 ns 只在组件挂载时取一次，
  // 切换芯片后不会切换命名空间 → 标题栏会一直显示上一个芯片的文案。
  // 这里不依赖 hook 的 ns，而是每次渲染显式传入当前芯片的命名空间。
  const { t: tRoot } = useTranslation();
  const t = useCallback(
    (key: string, options?: Record<string, unknown>) =>
      tRoot(key, { ns: activeChip.ns, defaultValue: key, ...options }),
    [tRoot, activeChip.ns]
  );

  const tabVisibility = menuVisibility.home[activeChip.id as keyof typeof menuVisibility.home]
    ?.tabs as Record<string, boolean> | undefined;

  const tabs = visibleTabs(activeChip, tabVisibility);
  const activeKey = (() => {
    const requested = tabByChip[activeChip.id];
    if (requested && tabs.some((tab) => tab.key === requested)) return requested;
    return tabs[0]?.key ?? '';
  })();

  const handleChipChange = (value: string | number) => {
    const chipId = String(value);
    const next = getChipProfile(chipId);
    const nextVisibility = menuVisibility.home[next.id as keyof typeof menuVisibility.home]
      ?.tabs as Record<string, boolean> | undefined;
    const nextTabs = visibleTabs(next, nextVisibility);
    const remembered = tabByChip[next.id];
    const nextTab =
      remembered && nextTabs.some((tab) => tab.key === remembered)
        ? remembered
        : nextTabs[0]?.key ?? 'monitor';

    // 一次写入芯片 + 页签；URL 由 DevicePage 同步，不在两处重复维护
    openDevice(next.id, nextTab);
  };

  return (
    // 外层是「芯片切换器 + 页签」的横向排布容器；
    // 内层才是页签滚动区。两者必须用不同类名：此前都写 title-tabs-container，
    // 导致样式规则套在自己身上，滚动区算不出溢出，窄窗口下页签被裁掉且点不到。
    //
    // 拖拽：Tauri 的 drag.js 只认 mousedown 命中元素**自身**的 data-tauri-drag-region，
    // 不向上冒泡。两层容器都要标，否则切换器与页签之间的空档、页签右侧的空白
    // 会变成拖不动的死区。
    //
    // 页签本身（<button role="tab">）与芯片切换器**刻意不标**：一旦被判定为拖拽区，
    // drag.js 会 e.stopImmediatePropagation() 吞掉 mousedown，React 的 onClick
    // 就收不到事件，页签点不动。点击优先于拖动，拖动由这些容器的空白处承担。
    <div className="title-bar-leading" data-tauri-drag-region>
      <Segmented
        size="small"
        value={activeChip.id}
        options={CHIP_PROFILES.map((profile) => ({
          value: profile.id,
          label: profile.shortLabel,
        }))}
        onChange={handleChipChange}
        aria-label={t('switchChip', { defaultValue: '切换芯片' })}
        style={{ marginRight: 12 }}
      />
      <div
        className="title-tabs-container"
        data-tauri-drag-region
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
