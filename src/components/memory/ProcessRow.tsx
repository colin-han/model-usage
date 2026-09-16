import type { MergedNode } from '../../lib/memory/collapseChains';
import { formatBytes, formatDuration, shortenPath } from '../../lib/memory/format';
import { computeRowDisplay, footprintNoteText } from '../../lib/memory/rowDisplay';
import { RowActionMenu } from './RowActionMenu';
import { RowInfoPopover } from './RowInfoPopover';

interface ProcessRowProps {
  merged: MergedNode;
  depth: number;
  /** 全树最大子树内存（过滤前的全量数据），用于归一化整行背景条 */
  maxSubtreeBytes: number;
  /** 展开的 pid 集合（链尾节点的 pid）。默认空集合 = 只显示第一层 */
  expanded: ReadonlySet<number>;
  /** 自动展开的目标行（自身内存前三名且超过 1GB），标警灯 */
  alertPids: ReadonlySet<number>;
  /** 搜索中：强制展开全树，忽略 expanded 状态 */
  expandAll: boolean;
  onToggle: (pid: number) => void;
  /** 当前时间，由父组件统一传入避免每行各算一次 */
  now: number;
}

const GB = 1024 * 1024 * 1024;

/** 内存数字按阈值上色 */
function memoryColor(bytes: number): string {
  if (bytes >= 2 * GB) return 'text-red-300';
  if (bytes >= GB) return 'text-yellow-300';
  return 'text-blue-200';
}

/** 整行背景条的底色，和 memoryColor 同一套阈值，透明度压低到不影响文字可读性 */
function memoryBarColor(bytes: number): string {
  if (bytes >= 2 * GB) return 'rgba(252, 165, 165, 0.14)';
  if (bytes >= GB) return 'rgba(253, 224, 71, 0.14)';
  return 'rgba(147, 197, 253, 0.14)';
}

export function ProcessRow({
  merged,
  depth,
  maxSubtreeBytes,
  expanded,
  alertPids,
  expandAll,
  onToggle,
  now,
}: ProcessRowProps) {
  // 名称、label、cwd、端口、命令行、info 浮层全部以链尾节点为准；
  // chain 只用来在名字前面拼一段暗色前缀。
  const { node, chain, branchBytes, children } = merged;
  const hasChildren = children.length > 0;
  const isExpanded = expandAll || expanded.has(node.pid);

  // 自身内存要把被折叠的链上节点也算进去——它们不再单独占一行，
  // 但内存并没有消失，得算到这一行的「自身」里。
  const selfBytes = chain.reduce((sum, c) => sum + c.footprintBytes, 0) + node.footprintBytes;
  // computeRowDisplay 只关心 footprintBytes / subtreeBytes / children[].subtreeBytes，
  // 这里把「子树」换成 branchBytes、子节点换成各自的 branchBytes，
  // 让父子数字对得上，同时复用原有的展示口径判定逻辑。
  const { displayBytes, showFootprintNote, childrenNote } = computeRowDisplay({
    ...node,
    footprintBytes: selfBytes,
    subtreeBytes: branchBytes,
    children: children.map((c) => ({ ...c.node, subtreeBytes: c.branchBytes })),
  });
  const barWidthPct =
    maxSubtreeBytes > 0 ? Math.min(100, Math.max(2, (branchBytes / maxSubtreeBytes) * 100)) : 0;
  const barColor = memoryBarColor(branchBytes);
  const duration = formatDuration(node.startedAt, now);

  // 副行信息：项目名、附加提示、cwd、运行时长，按序拼接
  const subParts: string[] = [];
  if (node.projectName) subParts.push(node.projectName);
  subParts.push(...node.extraHints);
  if (node.cwd && node.cwd !== '/') subParts.push(shortenPath(node.cwd));
  if (duration) subParts.push(duration);
  // 自身内存占比不可忽略时补一句，让人知道父节点自己吃了多少
  if (showFootprintNote) {
    subParts.unshift(footprintNoteText({ ...node, footprintBytes: selfBytes }, childrenNote));
  }

  return (
    <div>
      <div
        className={`tree-row rounded-md px-1.5 py-1 transition-colors ${
          hasChildren ? 'cursor-pointer' : ''
        } ${node.isHot ? '' : 'opacity-50'}`}
        style={{
          paddingLeft: `${depth * 14 + 6}px`,
          // 满行背景进度条：硬边界停在占比处，从行左缘起算（不跟随缩进），
          // 长短对比一目了然。hover 走 .tree-row:hover 的 background-color，
          // 与这里的 background-image 是不同的子属性，二者互不冲突。
          backgroundImage: `linear-gradient(to right, ${barColor} 0%, ${barColor} ${barWidthPct}%, transparent ${barWidthPct}%)`,
        }}
        onClick={() => hasChildren && onToggle(node.pid)}
      >
        <div className="flex items-center gap-1.5">
          {hasChildren ? (
            <button
              onClick={(e) => {
                e.stopPropagation();
                onToggle(node.pid);
              }}
              className="w-3.5 text-white/50 hover:text-white/90 shrink-0 text-[10px]"
              title={isExpanded ? '折叠' : '展开'}
            >
              {isExpanded ? '▾' : '▸'}
            </button>
          ) : (
            <span className="w-3.5 shrink-0" />
          )}

          {alertPids.has(node.pid) && (
            <span className="shrink-0 text-[11px]" title="自身内存超过 1GB">
              🚨
            </span>
          )}
          <span className="text-[13px] text-white/90 truncate">
            {chain.map((c) => (
              <span key={c.pid} className="text-white/35">
                {c.name} ›{' '}
              </span>
            ))}
            {node.name}
            {/* tab 标题比通用 label 更具体，二者并存时优先展示 tab 标题 */}
            {(node.tabTitle ?? node.label) && (
              <span className="text-white/60"> — {node.tabTitle ?? node.label}</span>
            )}
          </span>

          {node.ports.map((p) => (
            <span
              key={p}
              className="shrink-0 text-[10px] px-1 rounded bg-emerald-400/20 text-emerald-200
                         border border-emerald-400/30"
            >
              :{p}
            </span>
          ))}

          <span
            className={`ml-auto shrink-0 text-[13px] font-mono tabular-nums ${memoryColor(
              displayBytes,
            )}`}
          >
            {formatBytes(displayBytes)}
          </span>

          <RowInfoPopover node={node} />
          <RowActionMenu node={node} />
        </div>

        {subParts.length > 0 && (
          <div
            className="text-[11px] text-white/40 truncate"
            style={{ paddingLeft: '20px' }}
          >
            {subParts.join(' · ')}
          </div>
        )}
      </div>

      {hasChildren &&
        isExpanded &&
        children.map((child) => (
          <ProcessRow
            key={child.node.pid}
            merged={child}
            depth={depth + 1}
            maxSubtreeBytes={maxSubtreeBytes}
            expanded={expanded}
            alertPids={alertPids}
            expandAll={expandAll}
            onToggle={onToggle}
            now={now}
          />
        ))}
    </div>
  );
}
