/**
 * GH3220 功能名表前后端一致性。
 *
 * `src/devices/catalog/gh3220.functionNames.ts` 是
 * `src-tauri/src/gh3220/types.rs::function_name()` 的镜像。
 * 两边不一致会导致 UI 预览的 CSV 路径与实际落盘路径不同，
 * 所以这里直接读 Rust 源文件断言等价（无需额外 IPC，成本最低）。
 */

import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  GH3220_FUNCTION_NAMES,
  gh3220CsvSubdir,
  gh3220FunctionName,
  previewGh3220CsvPath,
} from './gh3220.functionNames';

const RUST_SOURCE = resolve(
  process.cwd(),
  'src-tauri/src/gh3220/types.rs'
);

/** 从 Rust 的 `match` 里抽出 `数字 => "名字".to_string()` */
function parseRustFunctionNames(source: string): Record<number, string> {
  const table: Record<number, string> = {};
  const re = /^\s*(\d+)\s*=>\s*"([A-Z0-9_]+)"\.to_string\(\),/gm;
  let match: RegExpExecArray | null;
  while ((match = re.exec(source)) !== null) {
    table[Number(match[1])] = match[2];
  }
  return table;
}

describe('GH3220 function names', () => {
  it('前端表与 Rust function_name() 完全一致', () => {
    const source = readFileSync(RUST_SOURCE, 'utf8');
    const rust = parseRustFunctionNames(source);

    // 防止正则失效导致「空表也通过」
    expect(Object.keys(rust).length).toBeGreaterThanOrEqual(10);

    // 只保留 id < 256 的项（Rust 侧入参是 u8）
    const ts = Object.fromEntries(
      Object.entries(GH3220_FUNCTION_NAMES).filter(([id]) => Number(id) <= 255)
    ) as Record<number, string>;

    expect(ts).toEqual(rust);
  });

  it('未知功能 id 回落到 FUNC{N}（与 Rust 一致）', () => {
    expect(gh3220FunctionName(42)).toBe('FUNC42');
    expect(readFileSync(RUST_SOURCE, 'utf8')).toContain('format!("FUNC{other}")');
  });

  it('CSV 子目录 = 功能名（与 GH3036 同构）', () => {
    expect(gh3220CsvSubdir(1)).toBe('HR');
    expect(gh3220CsvSubdir(6)).toBe('SPO2');
    expect(gh3220CsvSubdir(2)).toBe('HRV');
    expect(gh3220CsvSubdir(9)).toBe('SOFT_ADT_GREEN');
  });

  it('路径预览与后端 build_path 形态一致', () => {
    expect(previewGh3220CsvPath(2)).toBe('HRV/gh3220_HRV_YYYYMMDD-HHmmss_0.csv');
    expect(previewGh3220CsvPath(1, '20261118-112800', 3)).toBe(
      'HR/gh3220_HR_20261118-112800_3.csv'
    );
  });
});
