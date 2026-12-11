/**
 * 共享产测视图的架构约束（计划：gh3220-factory-ui-parity-plan 阶段 2）。
 *
 * 硬约束：`FactoryTestView` 内部不允许出现芯片判断。
 * 一旦有人图省事在里面写 `if (chip === 'gh3220')`，两个产测页就会重新分叉，
 * 「前端无感」的目标随即失效。这条测试用源码扫描来守住它。
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const VIEW_SOURCE = resolve(
  process.cwd(),
  'src/components/device/parts/FactoryTestView.tsx'
);

const FORBIDDEN = [
  /['"]gh3220['"]/,
  /['"]gh3036['"]/,
  /profile\.id/,
  /computeMode\s*===\s*['"]mcu['"]/,
];

describe('FactoryTestView 架构约束', () => {
  const source = readFileSync(VIEW_SOURCE, 'utf8');

  it('视图层不包含任何芯片判断', () => {
    for (const pattern of FORBIDDEN) {
      expect(source).not.toMatch(pattern);
    }
  });

  it('视图层只依赖适配器接口，不直接调用后端 API', () => {
    // 允许 import 适配器类型、结果面板与 antd；不允许直接 import api / store
    expect(source).not.toMatch(/from ['"].*\/api\//);
    expect(source).not.toMatch(/from ['"].*\/stores\//);
  });
});
