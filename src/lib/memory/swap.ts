import type { SystemMemory } from '../../types';

/** 交换内存占用百分比（0-100）；没有交换文件时为 0 */
export function swapPercent(memory: SystemMemory): number {
  if (memory.swapTotalBytes <= 0) return 0;
  return Math.max(0, Math.min(100, (memory.swapUsedBytes / memory.swapTotalBytes) * 100));
}

/**
 * 交换区进度条颜色。macOS 的交换文件按需扩容，占比接近 100% 只说明「刚扩过容」，
 * 真正值得警惕的是绝对量：用了几个 GB 的 swap 说明物理内存长期不够、大量换页。
 */
const GB = 1024 ** 3;
export function swapColor(usedBytes: number): string {
  if (usedBytes >= 8 * GB) return 'bg-red-400';
  if (usedBytes >= 2 * GB) return 'bg-yellow-400';
  return 'bg-purple-400';
}
