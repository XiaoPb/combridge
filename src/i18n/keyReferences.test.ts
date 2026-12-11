/**
 * i18n 引用完整性（计划 W7 的强化版）。
 *
 * 之前只校验「zh/en 两语言 key 集合一致」，但漏掉了更关键的一类问题：
 * **代码里引用了根本不存在的 key** —— 界面会直接显示 `config.commandsTitle`
 * 这样的字面量。本测试静态扫描所有 `t('key')` 引用并与资源比对。
 *
 * 扫描规则见 `scripts/i18n_check.py`（也用于 CI 门禁）。
 */

import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const ROOT = process.cwd();
const SRC = resolve(ROOT, 'src');
const LOCALES = resolve(ROOT, 'src/locales');
const LANGS = ['zh-CN', 'en-US'];

function flatten(obj: unknown, prefix = ''): string[] {
  if (obj === null || typeof obj !== 'object' || Array.isArray(obj)) {
    return [prefix];
  }
  return Object.entries(obj as Record<string, unknown>).flatMap(([k, v]) =>
    flatten(v, prefix ? `${prefix}.${k}` : k)
  );
}

function loadLang(lang: string): Record<string, Set<string>> {
  const folder = resolve(LOCALES, lang);
  const out: Record<string, Set<string>> = {};
  for (const file of readdirSync(folder)) {
    if (!file.endsWith('.json')) continue;
    const data = JSON.parse(readFileSync(join(folder, file), 'utf8'));
    out[file.slice(0, -5)] = new Set(flatten(data));
  }
  return out;
}

function walk(dir: string, acc: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      if (entry === 'locales' || entry === 'node_modules') continue;
      walk(full, acc);
    } else if (/\.tsx?$/.test(entry) && !/\.test\./.test(entry)) {
      acc.push(full);
    }
  }
  return acc;
}

// t('key') / t('ns:key') / t('key', { ns: 'common' })
const T_CALL = /\bt\(\s*['"]([A-Za-z0-9_:.\-]+)['"]/g;
const T_CALL_NS_OPT = /\bt\(\s*['"]([A-Za-z0-9_.\-]+)['"]\s*,\s*\{[^}]*\bns\s*:\s*['"]([A-Za-z0-9_]+)['"]/g;
const FIELD_KEY = /\b(?:labelKey|titleKey|descriptionKey)\s*:\s*['"]([A-Za-z0-9_.\-]+)['"]/g;

interface Ref {
  file: string;
  line: number;
  key: string;
  ns: string | null;
}

function collectRefs(): Ref[] {
  const refs: Ref[] = [];
  for (const file of walk(SRC)) {
    const rel = relative(ROOT, file).replace(/\\/g, '/');
    const lines = readFileSync(file, 'utf8').split(/\r?\n/);
    lines.forEach((line, index) => {
      if (/^\s*(\/\/|\*)/.test(line)) return;
      for (const match of line.matchAll(T_CALL)) {
        const raw = match[1];
        if (raw.includes('/') || raw.includes(' ')) continue;
        const [ns, bare] = raw.includes(':') ? raw.split(':', 2) : [null, raw];
        refs.push({ file: rel, line: index + 1, key: bare, ns });
      }
      for (const match of line.matchAll(T_CALL_NS_OPT)) {
        refs.push({ file: rel, line: index + 1, key: match[1], ns: match[2] });
      }
      for (const match of line.matchAll(FIELD_KEY)) {
        if (match[1].includes('/')) continue;
        refs.push({ file: rel, line: index + 1, key: match[1], ns: null });
      }
    });
  }
  return refs;
}

/** 与 scripts/i18n_check.py 保持一致的查找规则 */
function exists(flat: Record<string, Set<string>>, ns: string | null, key: string): boolean {
  const candidates = new Set([key, `common.${key}`]);
  if (ns) {
    candidates.add(`${ns}.${key}`);
    const pool = flat[ns];
    if (!pool) return false;
    return [...candidates].some((c) => pool.has(c));
  }
  const all = new Set<string>();
  for (const values of Object.values(flat)) for (const v of values) all.add(v);
  return [...candidates].some((c) => all.has(c));
}

describe('i18n 引用完整性', () => {
  const refs = collectRefs();

  it('扫描到了足够多的引用（防止正则失效导致空跑）', () => {
    expect(refs.length).toBeGreaterThan(1000);
  });

  for (const lang of LANGS) {
    it(`${lang}: 代码引用的每个 key 都存在（缺失会在界面上显示字面量）`, () => {
      const flat = loadLang(lang);
      // 同一行同一 key 可能被两个正则各抓一次（一个带 ns 一个不带）。
      // 只要其中任意一次带显式 ns 且命中，该引用就算 OK。
      const bySite = new Map<string, Ref[]>();
      for (const ref of refs) {
        const site = `${ref.file}:${ref.line}`;
        const list = bySite.get(site) ?? [];
        list.push(ref);
        bySite.set(site, list);
      }

      const missing: string[] = [];
      for (const [site, entries] of bySite) {
        for (const entry of entries) {
          const confirmedByExplicit = entries.some(
            (e) => e.key === entry.key && e.ns !== null && exists(flat, e.ns, e.key)
          );
          if (confirmedByExplicit) continue;
          if (!exists(flat, entry.ns, entry.key)) {
            missing.push(`${site}  →  ${entry.ns ? `${entry.ns}:` : ''}${entry.key}`);
          }
        }
      }

      expect(missing.slice(0, 40)).toEqual([]);
    });
  }

  /**
   * 共享视图的「间接引用」必须覆盖所有芯片命名空间。
   *
   * `FactoryTestView` 通过适配器字段拿到 key（`t(field.labelKey)`），
   * 静态扫描看不到具体值；v0.8.6 正是因此漏掉了 gh3036 的 40 个 key，
   * 发布版整屏显示原始 key。这里把共享视图的 key 契约当作一等公民校验。
   */
  it('共享产测视图的每个 key 都存在于 gh3220 与 gh3036 两个命名空间', async () => {
    const { FACTORY_VIEW_KEYS } = await import(
      '../components/device/parts/FactoryTestView.i18n.test'
    );

    for (const lang of LANGS) {
      const flat = loadLang(lang);
      for (const ns of ['gh3220', 'gh3036']) {
        const pool = flat[ns];
        expect(pool, `缺少命名空间 ${lang}/${ns}`).toBeTruthy();
        const missing = FACTORY_VIEW_KEYS.filter((key) => !pool.has(key));
        expect(
          missing,
          `${lang}/${ns} 缺少共享视图 key: ${missing.join(', ')}`
        ).toEqual([]);
      }
    }
  });
});
