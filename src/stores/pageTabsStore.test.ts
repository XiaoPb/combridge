/**
 * 页签切换与芯片切换的交互逻辑回归测试（不渲染 DOM，只验证状态机）。
 *
 * 覆盖用户在真机上反馈的两个问题：
 * ① 切换到 GH3220 后，点 TAB 内容不变
 * ② 切换芯片后，标题栏与内容区使用了不同的芯片
 */

import { describe, expect, it, beforeEach } from 'vitest';
import { usePageTabsStore } from '../stores/pageTabsStore';
import { getChipProfile, firstVisibleTab } from '../devices/registry';

const store = () => usePageTabsStore.getState();

beforeEach(() => {
  usePageTabsStore.setState({
    deviceChip: 'gh3036',
    tabByChip: { gh3036: 'monitor', gh3220: 'monitor' },
  });
});

describe('pageTabsStore 设备页签', () => {
  it('初始状态：两芯片各自记住 monitor', () => {
    expect(store().deviceChip).toBe('gh3036');
    expect(store().currentDeviceTab()).toBe('monitor');
  });

  it('setDeviceTab 会真正改变当前页签（修复「点 TAB 不切换」）', () => {
    store().setDeviceTab('gh3036', 'version');
    expect(store().tabByChip.gh3036).toBe('version');
    expect(store().currentDeviceTab()).toBe('version');
  });

  it('不同芯片的页签互不影响', () => {
    store().setDeviceTab('gh3036', 'factory');
    store().setDeviceTab('gh3220', 'debug');
    expect(store().tabByChip).toEqual({ gh3036: 'factory', gh3220: 'debug' });
  });

  it('切走再切回不重置页签', () => {
    store().setDeviceTab('gh3036', 'threshold');
    store().setDeviceChip('gh3220');
    expect(store().currentDeviceTab()).toBe('monitor');
    store().setDeviceChip('gh3036');
    expect(store().currentDeviceTab()).toBe('threshold');
  });

  it('openDevice 同时切芯片与页签（芯片切换器使用）', () => {
    store().openDevice('gh3220', 'version');
    expect(store().deviceChip).toBe('gh3220');
    expect(store().currentDeviceTab()).toBe('version');
  });

  it('setDeviceChip 拒绝未知芯片', () => {
    store().setDeviceChip('nope');
    expect(store().deviceChip).toBe('gh3036');
  });

  it('每个统一页签 key 在两个 profile 中都存在', () => {
    const keys = ['config', 'monitor', 'version', 'factory', 'threshold', 'debug'];
    for (const chip of ['gh3036', 'gh3220']) {
      const profile = getChipProfile(chip);
      for (const key of keys) {
        expect(
          profile.tabs.some((tab) => tab.key === key),
          `${chip} 缺少页签 ${key}`
        ).toBe(true);
      }
    }
  });

  it('切换到某芯片后，默认页签必须是该芯片可见的页签', () => {
    for (const chip of ['gh3036', 'gh3220']) {
      const profile = getChipProfile(chip);
      const tab = firstVisibleTab(profile, {});
      expect(profile.tabs.some((t) => t.key === tab)).toBe(true);
    }
  });
});
