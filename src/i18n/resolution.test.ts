import { describe, expect, it } from 'vitest';
import i18n from './index';

/**
 * 解析级 i18n 校验（用户可见的「裸 key」防线）。
 *
 * 为什么需要这个测试：
 * `keyReferences.test.ts` 只做「正则扫源码 → 和 JSON 的扁平 key 集合比对」，
 * 它验证的是**字面量集合**，而不是 **i18next 真正解析出的结果**。
 * 结果就是 `common.json` 顶层多了一层 `common:` 包裹这个结构缺陷，
 * 让 `t('common:cancel')` 在界面上渲染成裸 key `cancel`，而测试全绿。
 *
 * 这个测试直接调用 `i18n.exists()` / `i18n.t()` 走真实插值管线，
 * 任何「路径写错」都会立刻失败。
 */

/** 中文值里出现这些说明是 i18next 把 key 原样返回了 */
function looksLikeRawKey(value: string, key: string): boolean {
  return value === key || value.endsWith(`:${key}`);
}

describe('i18n 解析级校验', () => {
  it('已初始化', () => {
    expect(i18n.isInitialized).toBe(true);
  });

  describe('已知的通用按钮在两种语言下都能解析出真实文案', () => {
    // 这些是 `common:` 命名空间在业务代码里的惯用写法。
    // 若 `common.json` 的结构再变（多/少一层包裹），这里会立刻红。
    const cases: [string, string][] = [
      ['zh-CN', 'common:common.confirm'],
      ['zh-CN', 'common:common.cancel'],
      ['zh-CN', 'common:common.close'],
      ['zh-CN', 'common:common.version'],
      ['zh-CN', 'common:common.operation'],
      ['en-US', 'common:common.confirm'],
      ['en-US', 'common:common.cancel'],
      ['en-US', 'common:common.close'],
    ];

    for (const [lng, key] of cases) {
      it(`${lng} → ${key}`, async () => {
        await i18n.changeLanguage(lng);
        expect(i18n.exists(key), `${key} 在 ${lng} 下不存在`).toBe(true);
        const value = i18n.t(key);
        expect(value, `${key} 解析成了裸 key`).not.toBe(key);
        // i18next 解析失败时原样返回去掉命名空间后的 key
        expect(
          looksLikeRawKey(value, key.split(':').slice(1).join(':')),
          `${value} 看起来是裸 key`
        ).toBe(false);
      });
    }

    it('还原语言设置', async () => {
      await i18n.changeLanguage('zh-CN');
    });
  });

  /**
   * 通用防线：扫源码里所有 `t('ns:key')` 字面量，逐个确认能解析。
   *
   * 用 vitest 的 `import.meta.glob` 在构建期收集源码，不依赖运行时读文件。
   */
  describe('源码里所有带命名空间的 t() 字面量都能解析', () => {
    const sources = import.meta.glob(['/src/**/*.{ts,tsx}', '!/src/**/*.test.{ts,tsx}'], {
      query: '?raw',
      import: 'default',
      eager: true,
    }) as Record<string, string>;

    // 匹配 t('ns:key') / t("ns:key")，key 不含引号与空白
    const PATTERN = /\bt\(\s*['"]([a-zA-Z0-9-]+:[a-zA-Z0-9_.-]+)['"]/g;

    const keys = new Set<string>();
    for (const [path, content] of Object.entries(sources)) {
      if (path.includes('/locales/') || path.startsWith('/src/i18n/')) continue;
      for (const match of content.matchAll(PATTERN)) {
        keys.add(match[1]);
      }
    }

    it('至少扫到一批 key（防止 glob 失效导致空跑）', () => {
      expect(keys.size).toBeGreaterThan(20);
    });

    it('zh-CN 全部可解析', async () => {
      await i18n.changeLanguage('zh-CN');
      const missing = [...keys].filter((key) => !i18n.exists(key));
      expect(missing, `以下 key 在 zh-CN 下解析不到：\n${missing.join('\n')}`).toEqual([]);
    });

    it('en-US 全部可解析', async () => {
      await i18n.changeLanguage('en-US');
      const missing = [...keys].filter((key) => !i18n.exists(key));
      expect(missing, `以下 key 在 en-US 下解析不到：\n${missing.join('\n')}`).toEqual([]);
      await i18n.changeLanguage('zh-CN');
    });
  });
});
