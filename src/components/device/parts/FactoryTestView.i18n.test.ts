/**
 * 产测页 i18n 完整性（发布版回归）。
 *
 * v0.8.6 发布后产测页整屏显示 `factory.notSelected` / `factory.status.idle`
 * 这样的原始 key —— 说明共享视图引用的 key 在运行时解析不到。
 *
 * 本测试不复用业务代码的 i18n 实例，而是**直接加载真实的 locale JSON**，
 * 覆盖共享视图 + 两个适配器可能用到的全部 key，任何一个缺失都会失败。
 *
 * 同时约束：
 * - 两个芯片命名空间（gh3220 / gh3036）都要有对应 key，视图层是共用的；
 * - zh-CN 与 en-US 必须同集，避免只补了一种语言。
 */

import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const LOCALES = resolve(process.cwd(), 'src/locales');
const LANGS = ['zh-CN', 'en-US'] as const;
const NAMESPACES = ['gh3220', 'gh3036'] as const;

/**
 * 共享产测视图 + 适配器会用到的 key 清单。
 *
 * 新增 key 时必须同步加到这里 —— 这份清单就是「渲染一定会碰到的文本」的契约。
 */
export const FACTORY_VIEW_KEYS = [
  // 共享视图静态使用
  'factory.notSelected',
  'factory.computeMode',
  'factory.configStatus',
  'factory.errorsPrefix',
  'factory.prereqHint',
  'factory.refresh',
  'factory.runDuration',
  'factory.start',
  'factory.stop',
  'factory.waitingForSwitch',
  // 环境切换
  'factory.envSwitchTitle',
  'factory.envSwitchHint',
  'factory.envSwitchConfirm',
  // 配置获取
  'factory.browse',
  'factory.fetchConfig',
  'factory.fetchConfigOk',
  'factory.fetchConfigFailed',
  // 状态标签（FACTORY_STATUS_TEXT_KEY 的全部取值）
  'factory.status.idle',
  'factory.status.running',
  'factory.status.waiting_for_environment_switch',
  'factory.status.completed',
  'factory.status.failed',
  'factory.status.stopped',
  // 结果面板
  'factory.resultTitle',
  'factory.resultEmpty',
  'factory.channelsWithData',
  'factory.colChannel',
  'factory.colValue',
  'factory.colCondition',
  'factory.colResult',
  'factory.pass',
  'factory.fail',
  'factory.deviceInfo',
  'factory.chipInitStatus',
  'factory.errorCode',
  'factory.resultCsv',
  'factory.chipsReserved',
  // 适配器提供的字段标签
  'factory.configDir',
  'factory.testItems',
  'factory.selectDir',
  'factory.selectFile',
  'factory.modeMcu',
  'factory.title',
  'factory.runTitle',
  'factory.configTitle',
  // 指示灯
  'factory.mcuNeedsNoDir',
  // 产测结果文案
  'factory.finishedPass',
  'factory.finishedFail',
  'factory.busy',
  'factory.runFailed',
  'factory.stopRequested',
  'factory.continueRequested',
  'factory.validationFailed',
  'factory.summary',
  'factory.resolvedFiles',
  'factory.mcuHint',
  // 弹窗取消文案在不同命名空间下都要有
  'commands.cancel',
] as const;

function loadNamespace(lang: string, ns: string): Record<string, unknown> {
  return JSON.parse(readFileSync(resolve(LOCALES, lang, `${ns}.json`), 'utf8'));
}

/** 按 `a.b.c` 路径取值；任何中间层缺失都返回 undefined */
function lookup(data: Record<string, unknown>, keyPath: string): unknown {
  return keyPath
    .split('.')
    .reduce<unknown>(
      (acc, part) =>
        acc && typeof acc === 'object'
          ? (acc as Record<string, unknown>)[part]
          : undefined,
      data
    );
}

describe('产测页 i18n 完整性', () => {
  it.each(LANGS.flatMap((lang) => NAMESPACES.map((ns) => [lang, ns] as const)))(
    '%s/%s 命名空间覆盖全部产测页 key',
    (lang, ns) => {
      const data = loadNamespace(lang, ns);
      const missing = FACTORY_VIEW_KEYS.filter((key) => {
        const value = lookup(data, key);
        return typeof value !== 'string' || value.trim() === '';
      });
      expect(missing, `${lang}/${ns}.json 缺少或为空的 key: ${missing.join(', ')}`).toEqual(
        []
      );
    }
  );

  /// 状态枚举必须与后端 `Gh3220FactoryStatus` 一一对应，漏一个就会出现未翻译的标签
  it('运行状态枚举与后端一致', () => {
    const expected = [
      'idle',
      'running',
      'waiting_for_environment_switch',
      'completed',
      'failed',
      'stopped',
    ];
    for (const ns of NAMESPACES) {
      const data = loadNamespace('zh-CN', ns);
      const status = lookup(data, 'factory.status') as Record<string, string> | undefined;
      expect(status, `${ns} 缺少 factory.status`).toBeTruthy();
      expect(Object.keys(status ?? {}).sort()).toEqual([...expected].sort());
    }
  });
});

/**
 * 渲染级验证：用真实的 locale JSON 和真实的 i18next，
 * 断言两个命名空间下都不会把原始 key 直接显示出来。
 *
 * 这比「key 是否存在」更接近用户实际看到的结果 —— 即使 key 存在，
 * 挂错命名空间时界面仍会显示 `factory.xxx` 字面量。
 */
describe('产测页渲染不出现原始 key', () => {
  /** 在给定命名空间下解析 key，返回解析结果（含是否命中） */
  async function resolveWith(lang: string, ns: string, keys: readonly string[]) {
    const data = loadNamespace(lang, ns);
    const i18next = (await import('i18next')).default;
    await i18next.init({
      lng: lang,
      fallbackLng: false,
      ns: [ns, 'common'],
      defaultNS: 'common',
      resources: { [lang]: { [ns]: data } },
      initImmediate: false,
      returnNull: false,
    } satisfies Parameters<typeof i18next.init>[0]);
    return keys.map((key) => i18next.t(key, { ns, defaultValue: key }));
  }

  it.each(LANGS.flatMap((lang) => NAMESPACES.map((ns) => [lang, ns] as const)))(
    '%s/%s 下所有产测页 key 都能解析出中文/英文文本',
    async (lang, ns) => {
      const resolved = await resolveWith(lang, ns, FACTORY_VIEW_KEYS);
      // 解析结果若等于 key 本身，说明 defaultValue 兜底生效 = 未命中翻译
      const unresolved = FACTORY_VIEW_KEYS.filter((key, index) => resolved[index] === key);
      expect(unresolved, `这些 key 未解析: ${unresolved.join(', ')}`).toEqual([]);
      // 且不应包含常见的命名空间泄漏痕迹
      const leaked = resolved.filter((text) => /^[a-z][a-zA-Z]*\.[a-z]/.test(String(text)));
      expect(leaked, `疑似未翻译: ${leaked.join(', ')}`).toEqual([]);
    }
  );
});
