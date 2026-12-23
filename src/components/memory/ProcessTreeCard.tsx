import { useCallback, useMemo, useState } from 'react';
import type { Snapshot } from '../../types';
import { SystemMemoryBar } from './SystemMemoryBar';
import { TestGuardBadge } from './TestGuardBadge';
import { ProcessRow } from './ProcessRow';
import { filterTree, searchExpandAll } from '../../lib/memory/treeFilter';
import { collapseChains } from '../../lib/memory/collapseChains';
import { autoExpandPids } from '../../lib/memory/autoExpand';

interface ProcessTreeCardProps {
  snapshot: Snapshot | null;
  error: string | null;
  loading: boolean;
}

export function ProcessTreeCard({ snapshot, error, loading }: ProcessTreeCardProps) {
  // 展开集合：默认空集合 = 只显示根节点这一层，用户逐层点开
  const [expanded, setExpanded] = useState<ReadonlySet<number>>(new Set());
  const [query, setQuery] = useState('');

  const toggle = useCallback((pid: number) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(pid)) next.delete(pid);
      else next.add(pid);
      return next;
    });
  }, []);

  const allRoots = useMemo(() => snapshot?.roots ?? [], [snapshot]);
  // 自动展开的推导基于未过滤的全量树——卡片里输入搜索词不该改变哪些分支被判定为「烫手」
  const auto = useMemo(() => autoExpandPids(collapseChains(allRoots)), [allRoots]);
  const roots = useMemo(() => filterTree(allRoots, query), [allRoots, query]);
  // 搜索命中的节点可能藏在用户尚未展开的祖先下面；搜索时强制展开结果树的
  // 每一层，让结果直接可见。搜索词清空后按原样恢复展开状态（state 本身不清空）。
  const expandAll = searchExpandAll(query);
  const mergedRoots = useMemo(() => collapseChains(roots), [roots]);
  // 自动展开与手工展开集合取并集渲染，手工状态（expanded）完全不被触碰；
  // 推导每轮快照在 App 层重做，目标内存降下去后自然收起。
  const effectiveExpanded = useMemo(() => {
    if (auto.expandPids.size === 0) return expanded;
    const merged = new Set(expanded);
    for (const pid of auto.expandPids) merged.add(pid);
    return merged as ReadonlySet<number>;
  }, [auto, expanded]);
  const maxSubtreeBytes = useMemo(
    () => allRoots.reduce((max, r) => Math.max(max, r.subtreeBytes), 0),
    [allRoots],
  );
  const now = snapshot?.capturedAt ?? Date.now();

  return (
    <div className="glass-card max-h-[400px] flex flex-col p-4 min-h-0">
      <div className="flex justify-between items-baseline mb-3 shrink-0">
        <h2 className="text-base font-bold text-white/90">🧠 内存占用进程树</h2>
        <div className="flex items-baseline gap-2">
          <TestGuardBadge />
          {snapshot && (
            <span className="text-xs text-white/50 tabular-nums">
              {snapshot.procCount} 个进程 · 采集 {snapshot.elapsedMs}ms
            </span>
          )}
        </div>
      </div>

      {error && (
        <div className="glass-error px-3 py-2 rounded-lg mb-3 text-xs shrink-0">
          采集失败: {error}
        </div>
      )}

      {snapshot ? (
        <>
          <div className="shrink-0">
            <SystemMemoryBar memory={snapshot.memory} />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索 名称 / 项目 / 端口 / 命令行"
              className="w-full mb-2 px-2.5 py-1.5 rounded-lg text-xs text-white/90
                         bg-white/10 border border-white/15 placeholder:text-white/35
                         focus:outline-none focus:border-white/30"
            />
          </div>
          <div className="flex-1 overflow-auto -mx-1.5 min-h-0">
            {mergedRoots.length === 0 ? (
              <p className="text-white/40 text-xs px-1.5">没有匹配「{query}」的进程</p>
            ) : (
              mergedRoots.map((root) => (
                <ProcessRow
                  key={root.node.pid}
                  merged={root}
                  depth={0}
                  maxSubtreeBytes={maxSubtreeBytes}
                  expanded={effectiveExpanded}
                  alertPids={auto.targetPids}
                  expandAll={expandAll}
                  onToggle={toggle}
                  now={now}
                />
              ))
            )}
          </div>
        </>
      ) : (
        <p className={`text-white/50 text-sm ${loading ? 'animate-pulse' : ''}`}>
          {loading ? '加载中...' : '暂无数据'}
        </p>
      )}
    </div>
  );
}
