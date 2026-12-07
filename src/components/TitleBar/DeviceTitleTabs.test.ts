/**
 * 标题栏页签在窄窗口下的可达性（回归：窄窗口下页签被 .title-bar-right 挡住）。
 *
 * 根因有两层，本测试针对结构层的那一层：
 * 1) DeviceTitleTabs 外层与内层都用了 `title-tabs-container` 类名，
 *    样式规则套在自己身上，滚动区算不出溢出（用 class 断言防止复现）
 * 2) 缺少 min-width:0 / overflow 裁剪，flex 子项被内容撑到自然宽度
 *
 * 这里不做真实布局测量（jsdom 无排版引擎），而是断言结构契约 +
 * CSS 关键声明存在。真实布局由 scripts/verify_tabbar.py 在 WebView2 里验证。
 */

import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const ROOT = process.cwd();
const read = (p: string) => readFileSync(resolve(ROOT, p), 'utf8');

describe('设备页标题栏结构', () => {
  const src = read('src/components/TitleBar/DeviceTitleTabs.tsx');

  it('外层容器不再复用 title-tabs-container（避免样式自嵌套）', () => {
    const containerUsages = src.match(/className="title-tabs-container"/g) ?? [];
    // 只有内层（role="tablist" 那一个）允许使用该类名
    expect(containerUsages).toHaveLength(1);
  });

  it('外层使用独立的 title-bar-leading 类名', () => {
    expect(src).toContain('className="title-bar-leading"');
  });

  it('页签区声明 role="tablist"，滚动容器与语义容器是同一个元素', () => {
    const tablist = src.slice(src.indexOf('role="tablist"') - 200, src.indexOf('role="tablist"'));
    expect(tablist).toContain('title-tabs-container');
  });
});

describe('标题栏可拖动区域（回归：顶栏空白处拖不动窗口）', () => {
  /**
   * Tauri 的 drag.js 只检查 mousedown 命中元素**自身**的
   * data-tauri-drag-region，不向上冒泡。凡是会铺满标题栏中段宽度的容器，
   * 都必须自己带上这个属性，否则该区域成为拖拽死区。
   */
  const SUB_TAB_FILES = [
    'SerialTitleTabs.tsx',
    'BleTitleTabs.tsx',
    'ProtocolTitleTabs.tsx',
    'SystemTitleTabs.tsx',
    'WaveformTitleTabs.tsx',
    'OtaTitleTabs.tsx',
    'DashboardTitleTabs.tsx',
  ];

  it.each(SUB_TAB_FILES)('%s 的页签容器自身带 data-tauri-drag-region', (file) => {
    const src = read(`src/components/TitleBar/${file}`);
    const container = src.match(
      /<(?:div)\s+className="title-(?:tabs-container|bar-tabs-container)"[^>]*>/
    );
    expect(container, `${file} 未找到页签容器`).not.toBeNull();
    expect(container?.[0]).toContain('data-tauri-drag-region');
  });

  it('DeviceTitleTabs 外层排布容器与内层滚动区都带拖拽属性', () => {
    const src = read('src/components/TitleBar/DeviceTitleTabs.tsx');
    expect(src).toMatch(/className="title-bar-leading"\s+data-tauri-drag-region/);

    const tablist = src.slice(src.indexOf('className="title-tabs-container"'));
    expect(tablist.slice(0, tablist.indexOf('>'))).toContain('data-tauri-drag-region');
  });

  it('标题栏无子页签时铺一层可拖动留白', () => {
    const src = read('src/components/TitleBar/TitleBar.tsx');
    expect(src).toContain('title-bar-drag-filler');
  });

  it('.title-bar-drag-filler 撑满剩余宽度', () => {
    const body = read('src/styles/global.css');
    const index = body.indexOf('.title-bar-drag-filler {');
    expect(index).toBeGreaterThan(-1);
    expect(body.slice(index, body.indexOf('}', index))).toContain('flex: 1');
  });
});

describe('标题栏 CSS 防回归', () => {
  const css = read('src/styles/global.css');

  const rule = (selector: string) => {
    const index = css.indexOf(selector);
    expect(index, `未找到选择器 ${selector}`).toBeGreaterThan(-1);
    const open = css.indexOf('{', index);
    const close = css.indexOf('}', open);
    return css.slice(open, close);
  };

  it('.title-bar-leading 可收缩并裁剪溢出', () => {
    const body = rule('.title-bar-leading {');
    expect(body).toContain('min-width: 0');
    expect(body).toContain('overflow: hidden');
  });

  it('.title-tabs-container 可横向滚动', () => {
    const body = rule('.title-tabs-container,');
    expect(body).toContain('overflow-x: auto');
    expect(body).toContain('min-width: 0');
  });

  it('.title-bar-tabs 可收缩（flex 子项默认 min-width:auto 会撑破布局）', () => {
    const body = rule('.title-bar-tabs {');
    expect(body).toContain('min-width: 0');
  });

  it('页签本身不被压缩（保持可读，滚动由容器承担）', () => {
    const body = rule('.title-bar-tab {');
    expect(body).toContain('flex: 0 0 auto');
  });
});
