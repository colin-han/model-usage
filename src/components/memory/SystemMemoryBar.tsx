import type { SystemMemory } from '../../types';
import { formatBytes } from '../../lib/memory/format';
import { swapColor, swapPercent } from '../../lib/memory/swap';

interface SystemMemoryBarProps {
  memory: SystemMemory;
}

/** 内存压力等级决定进度条颜色 */
function barColor(pressure: SystemMemory['pressure']): string {
  if (pressure === 'critical') return 'bg-red-400';
  if (pressure === 'warn') return 'bg-yellow-400';
  return 'bg-blue-400';
}

export function SystemMemoryBar({ memory }: SystemMemoryBarProps) {
  const percentage =
    memory.totalBytes > 0
      ? Math.max(0, Math.min(100, (memory.usedBytes / memory.totalBytes) * 100))
      : 0;

  return (
    <div className="mb-3">
      <div className="flex justify-between items-baseline mb-1">
        <span className="text-sm font-medium text-white/80">
          已用 {formatBytes(memory.usedBytes)} / {formatBytes(memory.totalBytes)}
        </span>
        <span className="text-sm text-white/60 tabular-nums">{percentage.toFixed(1)}%</span>
      </div>
      <div className="glass-progress-bg w-full h-2 mb-1">
        <div
          className={`${barColor(memory.pressure)} h-2 rounded-full transition-all duration-300`}
          style={{ width: `${percentage}%` }}
        />
      </div>
      <SwapBar memory={memory} />
    </div>
  );
}

/** 交换内存：macOS 按需增减交换文件，总量随占用变化，颜色按绝对用量分级 */
function SwapBar({ memory }: SystemMemoryBarProps) {
  if (memory.swapTotalBytes <= 0) {
    return <p className="text-xs text-white/50 mt-1.5">交换 未使用</p>;
  }
  const percentage = swapPercent(memory);
  return (
    <div className="mt-1.5" title="macOS 按需扩容交换文件，总量会随占用变化">
      <div className="flex justify-between items-baseline mb-1">
        <span className="text-xs text-white/70">
          交换 {formatBytes(memory.swapUsedBytes)} / {formatBytes(memory.swapTotalBytes)}
        </span>
        <span className="text-xs text-white/50 tabular-nums">{percentage.toFixed(1)}%</span>
      </div>
      <div className="glass-progress-bg w-full h-1.5">
        <div
          className={`${swapColor(memory.swapUsedBytes)} h-1.5 rounded-full transition-all duration-300`}
          style={{ width: `${percentage}%` }}
        />
      </div>
    </div>
  );
}
