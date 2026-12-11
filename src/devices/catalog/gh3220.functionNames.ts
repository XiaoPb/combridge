/**
 * GH3220 功能名表：`function_id` → CSV 子目录 / 文件名所用的功能名。
 *
 * 用户决策（计划 §9 Q5）：**CSV 默认根目录不变**，但目录结构必须与 GH3036 同构：
 *   GH3036：`<output_dir>/<功能名>/gh3036_<功能名>_<时间戳>_<序号>.csv`
 *   GH3220：`<output_dir>/<功能名>/gh3220_<功能名>_<时间戳>_<序号>.csv`
 *
 * ⚠️ 本表是 Rust 侧 `src-tauri/src/gh3220/types.rs` 的 `function_name()` 的**镜像**。
 * 两边不一致会导致 UI 预览路径与实际落盘路径不同，`gh3220FunctionNames.test.ts`
 * 通过读取 Rust 源文件断言两边等价。
 */

/** 与 GH3036 的 `GhFuncFixIdx::name()` 保持同样的命名风格：大写、无空格 */
export const GH3220_FUNCTION_NAMES: Record<number, string> = {
  0: 'ADT',
  1: 'HR',
  2: 'HRV',
  3: 'HSM',
  4: 'FPBP',
  5: 'PWA',
  6: 'SPO2',
  7: 'ECG',
  8: 'PWTT',
  9: 'SOFT_ADT_GREEN',
  10: 'BT',
  11: 'RESP',
  12: 'AF',
  13: 'TEST1',
  14: 'TEST2',
  15: 'SOFT_ADT_IR',
  16: 'RS0',
  17: 'RS1',
  18: 'RS2',
  19: 'LEAD_DET',
};

/** 未知功能 id 的兜底名（与 Rust 侧一致：`FUNC{N}`） */
export function gh3220FunctionName(functionId: number): string {
  return GH3220_FUNCTION_NAMES[functionId] ?? `FUNC${functionId}`;
}

/** 生成 CSV 子目录名（= 功能名，与 GH3036 同构） */
export function gh3220CsvSubdir(functionId: number): string {
  return gh3220FunctionName(functionId);
}

/** 文件名预览：`HRV/gh3220_HRV_20261118-112800_0.csv`（与 GH3036 同构） */
export function previewGh3220CsvPath(
  functionId: number,
  timestamp = 'YYYYMMDD-HHmmss',
  index = 0
): string {
  const name = gh3220FunctionName(functionId);
  return `${name}/gh3220_${name}_${timestamp}_${index}.csv`;
}
