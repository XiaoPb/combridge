import { describe, expect, it } from 'vitest';
import {
  encodeGh3036FunctionBits,
  GH3036_FUNCTION_BITS,
  SAMPLE_CTRL_START,
  SAMPLE_CTRL_STOP,
} from './gh3036Sampling';
import { GH3036_FUNCTIONS } from './gh3036.profile';

describe('GH3036 采样功能位', () => {
  it('单功能位与 GH3036_FUNCTIONS.mask 一致', () => {
    expect(encodeGh3036FunctionBits(['adt'])).toBe(0x001);
    expect(encodeGh3036FunctionBits(['hr'])).toBe(0x002);
    expect(encodeGh3036FunctionBits(['spo2'])).toBe(0x004);
    expect(encodeGh3036FunctionBits(['hrv'])).toBe(0x008);
    expect(encodeGh3036FunctionBits(['slot'])).toBe(0x100);
  });

  it('多功能按位或累加', () => {
    expect(encodeGh3036FunctionBits(['adt', 'hr', 'spo2'])).toBe(0x007);
    expect(encodeGh3036FunctionBits(['hr', 'hrv'])).toBe(0x00a);
  });

  it('空列表得到 0（调用方据此拒绝发命令）', () => {
    expect(encodeGh3036FunctionBits([])).toBe(0);
  });

  it('未知 key 被忽略而不是抛错（与既有 bitMap[func] || 0 行为一致）', () => {
    expect(encodeGh3036FunctionBits(['hr', 'nonexistent'])).toBe(0x002);
    expect(encodeGh3036FunctionBits(['nonexistent'])).toBe(0);
  });

  it('bitMap 与 profile 的功能表同源，不会两处漂移', () => {
    for (const fn of GH3036_FUNCTIONS) {
      expect(GH3036_FUNCTION_BITS[fn.key]).toBe(fn.mask);
    }
    expect(Object.keys(GH3036_FUNCTION_BITS).length).toBe(GH3036_FUNCTIONS.length);
  });

  it('采样开关参数：0=开始 1=停止', () => {
    expect(SAMPLE_CTRL_START).toBe('0');
    expect(SAMPLE_CTRL_STOP).toBe('1');
  });
});
