/**
 * i18n parity：zh-CN / en-US 的 key 集合必须一致。
 *
 * 复用 `mcpKeys.test.ts` 的 flatten 模式（计划 W7）。
 * 缺 key 在界面上会直接显示 key 字面量（如 `monitor.hrvConfidence0`），
 * 之前 `gh3036.json` 就漏了 4 个 hrvConfidence* key，这里建立回归防线。
 */

import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const LOCALES_DIR = resolve(process.cwd(), 'src/locales');
const ZH = 'zh-CN';
const EN = 'en-US';

function flatten(obj: unknown, prefix = ''): string[] {
  if (obj === null || typeof obj !== 'object' || Array.isArray(obj)) {
    return [prefix];
  }
  return Object.entries(obj as Record<string, unknown>).flatMap(([key, value]) =>
    flatten(value, prefix ? `${prefix}.${key}` : key)
  );
}

function loadNamespaces(): string[] {
  return readdirSync(resolve(LOCALES_DIR, ZH))
    .filter((file) => file.endsWith('.json'))
    .map((file) => file.replace(/\.json$/, ''));
}

describe('i18n parity', () => {
  const namespaces = loadNamespaces();

  it('至少加载到 10 个命名空间', () => {
    expect(namespaces.length).toBeGreaterThanOrEqual(10);
  });

  for (const ns of namespaces) {
    it(`${ns}: zh-CN 与 en-US 的 key 集合一致`, () => {
      const zh = flatten(
        JSON.parse(readFileSync(resolve(LOCALES_DIR, ZH, `${ns}.json`), 'utf8'))
      ).sort();
      const en = flatten(
        JSON.parse(readFileSync(resolve(LOCALES_DIR, EN, `${ns}.json`), 'utf8'))
      ).sort();

      const onlyZh = zh.filter((key) => !en.includes(key));
      const onlyEn = en.filter((key) => !zh.includes(key));

      expect({ onlyZh, onlyEn }).toEqual({ onlyZh: [], onlyEn: [] });
    });
  }

  it('两芯片的 tabs.* key 集合完全相同（统一页面契约）', () => {
    const readTabs = (lang: string, ns: string) => {
      const data = JSON.parse(readFileSync(resolve(LOCALES_DIR, lang, `${ns}.json`), 'utf8'));
      return Object.keys(data.tabs ?? {}).sort();
    };

    for (const lang of [ZH, EN]) {
      expect(readTabs(lang, 'gh3220')).toEqual(readTabs(lang, 'gh3036'));
    }
  });

  it('GH3220 指标卡用到的 key 全部存在', () => {
    const data = JSON.parse(readFileSync(resolve(LOCALES_DIR, ZH, 'gh3220.json'), 'utf8'));
    const required = [
      'metrics.hr',
      'metrics.spo2',
      'metrics.hrv',
      'metrics.adt',
      'metrics.snr',
      'metrics.rValue',
      'metrics.rriCount',
      'metrics.adtWorn',
      'metrics.adtOff',
      'metrics.adtNotAlive',
      'monitor.startCapture',
      'monitor.stopCapture',
      'monitor.algoResults',
      'monitor.streamStalledTitle',
    ];
    const flat = flatten(data);
    const missing = required.filter((key) => !flat.includes(key));
    expect(missing).toEqual([]);
  });

  /**
   * 菜单可见性树按 `home:modules.<module>.tabs.<tabKey>` 取标签。
   * 曾因 gh3036/gh3220 缺 debug/factory/threshold 三个 key，
   * 界面上直接显示 `modules.gh3036.tabs.debug` 字面量。
   */
  it('home: 每个模块的 tabs.* 覆盖设备页全部页签', () => {
    const deviceTabs = ['config', 'monitor', 'version', 'factory', 'threshold', 'debug'];
    for (const lang of [ZH, EN]) {
      const home = JSON.parse(readFileSync(resolve(LOCALES_DIR, lang, 'home.json'), 'utf8'));
      for (const moduleKey of ['gh3036', 'gh3220', 'device']) {
        const tabs = home.modules?.[moduleKey]?.tabs ?? {};
        const missing = deviceTabs.filter((tab) => !(tab in tabs));
        expect(missing, `${lang} home:modules.${moduleKey}.tabs 缺 ${missing.join(', ')}`).toEqual(
          []
        );
      }
    }
  });

  it('home: 每个模块都有 name（菜单树标题来源）', () => {
    for (const lang of [ZH, EN]) {
      const home = JSON.parse(readFileSync(resolve(LOCALES_DIR, lang, 'home.json'), 'utf8'));
      for (const moduleKey of ['connection', 'dashboard', 'device', 'ota', 'protocol', 'waveform', 'system']) {
        expect(home.modules?.[moduleKey]?.name, `${lang}: 缺 modules.${moduleKey}.name`).toBeTruthy();
      }
    }
  });
});
