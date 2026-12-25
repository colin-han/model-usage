import { describe, expect, it } from 'vitest';
import type { SystemMemory } from '../../types';
import { swapColor, swapPercent } from './swap';

const GB = 1024 ** 3;

function mem(swapUsedBytes: number, swapTotalBytes: number): SystemMemory {
  return { totalBytes: 32 * GB, usedBytes: 16 * GB, swapUsedBytes, swapTotalBytes, pressure: 'normal' };
}

describe('swapPercent', () => {
  it('按已用 / 总量计算', () => {
    expect(swapPercent(mem(2 * GB, 8 * GB))).toBe(25);
  });

  it('没有交换文件时为 0', () => {
    expect(swapPercent(mem(0, 0))).toBe(0);
  });
});

describe('swapColor', () => {
  it('按绝对用量分级', () => {
    expect(swapColor(GB)).toBe('bg-purple-400');
    expect(swapColor(3 * GB)).toBe('bg-yellow-400');
    expect(swapColor(9 * GB)).toBe('bg-red-400');
  });
});
