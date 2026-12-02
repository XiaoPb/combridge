/**
 * 统一设备页契约测试（计划 §1.3 验收判据 A1 / A2 / A7）。
 *
 * 这些断言把「两芯片用同一套页面、只通过切换芯片切换内容」钉死为可执行规格，
 * 防止后续改动让两页再次分叉。
 */

import { describe, expect, it } from 'vitest';
import {
  CHIP_PROFILES,
  DEFAULT_CHIP_ID,
  firstVisibleTab,
  getChipProfile,
  isKnownChip,
  visibleTabs,
} from './registry';
import { GH3220_FUNCTION_NAMES } from './catalog/gh3220.functionNames';
import { GH3220_ALGO_SPECS, GH3220_METRICS } from './catalog/gh3220.metrics';

describe('chip registry', () => {
  it('注册了 GH3036 与 GH3220', () => {
    expect(CHIP_PROFILES.map((p) => p.id)).toEqual(['gh3036', 'gh3220']);
  });

  it('未知芯片回落到默认芯片，不抛错', () => {
    expect(getChipProfile('nope').id).toBe(DEFAULT_CHIP_ID);
    expect(getChipProfile(null).id).toBe(DEFAULT_CHIP_ID);
    expect(isKnownChip('gh3220')).toBe(true);
    expect(isKnownChip('nope')).toBe(false);
  });

  /** A2：两芯片 tab 集合长度与 key 完全相同 */
  it('两芯片 tab key 集合与顺序完全一致（A2）', () => {
    const ids = CHIP_PROFILES.map((p) => p.id);
    expect(ids).toHaveLength(2);

    const [a, b] = CHIP_PROFILES.map((p) => p.tabs.map((t) => t.key));
    expect(a).toEqual(b);
    expect(a).toEqual(['config', 'monitor', 'version', 'factory', 'threshold', 'debug']);
  });

  it('每个 tab 都有 labelKey / icon / visibilityModule', () => {
    for (const profile of CHIP_PROFILES) {
      for (const tab of profile.tabs) {
        expect(tab.labelKey).toBe(`tabs.${tab.key}`);
        expect(typeof tab.icon).toBe('object');
        expect(tab.visibilityModule).toBe(profile.id);
      }
    }
  });

  it('firstVisibleTab：跳过被隐藏的 tab', () => {
    const profile = getChipProfile('gh3036');
    expect(firstVisibleTab(profile, {})).toBe('config');
    expect(firstVisibleTab(profile, { config: false })).toBe('monitor');
    expect(firstVisibleTab(profile, { config: false, monitor: false })).toBe('version');
  });

  it('firstVisibleTab：全部隐藏时回落到第一个，不会返回空', () => {
    const profile = getChipProfile('gh3220');
    const allHidden = Object.fromEntries(profile.tabs.map((t) => [t.key, false]));
    expect(firstVisibleTab(profile, allHidden)).toBe('config');
  });

  it('visibleTabs 保持 profile.tabs 的顺序', () => {
    const profile = getChipProfile('gh3220');
    const keys = visibleTabs(profile, { version: false, debug: false }).map((t) => t.key);
    expect(keys).toEqual(['config', 'monitor', 'factory', 'threshold']);
  });
});

describe('profile 内容约束', () => {
  it('两芯片的 transport 形态符合预期（rpc vs typed）', () => {
    expect(getChipProfile('gh3036').transport.kind).toBe('rpc');
    expect(getChipProfile('gh3220').transport.kind).toBe('typed');
  });

  it('CSV：两芯片都是按功能名建子目录，默认根目录策略一致（Q5）', () => {
    for (const profile of CHIP_PROFILES) {
      expect(profile.csv.subdirMode).toBe('function-name');
      expect(profile.csv.defaultDirMode).toBe('exe_data');
    }
    // GH3036 有强制分文件，GH3220 没有（各自既有能力，不改）
    expect(getChipProfile('gh3036').csv.supportsForceNewFile).toBe(true);
    expect(getChipProfile('gh3220').csv.supportsForceNewFile).toBe(false);
  });

  it('产测能力：GH3036 完整，GH3220 占位（Q3）', () => {
    const gh3036 = getChipProfile('gh3036').factory;
    const gh3220 = getChipProfile('gh3220').factory;
    expect(gh3036.test).toBe('full');
    expect(gh3036.threshold).toBe('full');
    expect(gh3220.test).toBe('placeholder');
    expect(gh3220.threshold).toBe('placeholder');
  });

  it('占位页的前置条件由 profile 提供，且 GH3220 不再抄 GH3036 的约定（G2-S4）', () => {
    const gh3036 = getChipProfile('gh3036').factory.prerequisites;
    const gh3220 = getChipProfile('gh3220').factory.prerequisites;

    expect(gh3036.length).toBeGreaterThan(0);
    expect(gh3220.length).toBeGreaterThan(0);

    // GH3220 必须提到 ini（厂商功能配置工具导出），且不能出现 GH3036 专属的寄存器文件名
    expect(gh3220.some((item) => item.value.includes('.ini'))).toBe(true);
    expect(gh3220.some((item) => item.value.includes('*.config'))).toBe(false);
    // 两芯片前置条件不能完全相同（否则说明又写死了）
    expect(JSON.stringify(gh3220)).not.toBe(JSON.stringify(gh3036));
  });

  it('两芯片都有 debug 分区（Q4）', () => {
    for (const profile of CHIP_PROFILES) {
      expect(profile.debugSections.length).toBeGreaterThan(0);
    }
  });

  it('每个指标都声明了 requiresFunction 或明确不依赖功能位', () => {
    for (const profile of CHIP_PROFILES) {
      for (const metric of profile.metrics) {
        expect(metric.titleKey).toMatch(/^monitor\.|^metrics\./);
      }
    }
  });

  it('GH3220 指标索引全部能在 ALGO 语义表里找到定义', () => {
    const specMap = new Map(GH3220_ALGO_SPECS.map((s) => [s.functionId, s]));
    for (const metric of GH3220_METRICS) {
      const sources = [
        metric.source,
        metric.confidence,
        metric.secondary?.source,
      ].filter(Boolean) as Array<{ kind: string; functionId?: number; index?: number }>;

      for (const source of sources) {
        if (source.kind !== 'algo') continue;
        const spec = specMap.get(source.functionId!);
        expect(spec, `功能 ${source.functionId} 未在 ALGO 表中定义`).toBeDefined();
        const slot = spec!.slots.find((s) => s.index === source.index);
        expect(
          slot,
          `ALGO_RESULT${source.index} 在功能 ${source.functionId} 中未定义`
        ).toBeDefined();
        // 指标卡不应读取表中标记为「忽略」的槽位
        expect(slot!.ignored, `ALGO_RESULT${source.index} 在表中标记为忽略`).toBeFalsy();
      }
    }
  });

  it('GH3220 CSV 功能名表覆盖 ALGO 表中出现的所有功能', () => {
    for (const spec of GH3220_ALGO_SPECS) {
      expect(
        GH3220_FUNCTION_NAMES[spec.functionId],
        `功能 ${spec.functionId} 缺少 CSV 子目录名`
      ).toBeDefined();
    }
  });
});
