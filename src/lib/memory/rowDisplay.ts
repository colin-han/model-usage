import type { ProcNode } from '../../types';
import { formatBytes } from './format';

export interface RowDisplay {
  /** 数字与微条共用的内存值：子树被剪枝后仍比自身大就显示子树总和，否则显示自身 */
  displayBytes: number;
  /** 自身内存占比不可忽略、值得在副行里单独说明时为 true */
  showFootprintNote: boolean;
  /** showFootprintNote 为 true 时，跟在「自身 X MB · 」后面的那句话 */
  childrenNote: string;
}

/**
 * 计算一行的展示口径。
 *
 * 判据不能用「剪枝后是否还挂着子节点」（`children.length > 0`）——子孙全部
 * 落在 top N 之外时子节点列表会是空的，但 `subtreeBytes` 仍是全量值。要用
 * `subtreeBytes > footprintBytes` 才能在这种情况下仍然显示出真实的子树内存。
 */
export function computeRowDisplay(node: ProcNode): RowDisplay {
  const hasHiddenSubtree = node.subtreeBytes > node.footprintBytes;
  const displayBytes = hasHiddenSubtree ? node.subtreeBytes : node.footprintBytes;

  const showFootprintNote = hasHiddenSubtree && node.footprintBytes > 0.05 * node.subtreeBytes;

  // 可见子节点的 subtreeBytes（本身就是全量值）之和 + 自身 footprintBytes，
  // 若比 node.subtreeBytes 小，说明有整条子树在剪枝时被整体拿掉，
  // 界面上的 children 列表已经不完整，不能只报剪枝后的数量。
  const visibleSubtreeBytes =
    node.footprintBytes + node.children.reduce((sum, c) => sum + c.subtreeBytes, 0);
  const hasPrunedBranches = node.subtreeBytes > visibleSubtreeBytes;

  const childrenNote =
    node.children.length > 0
      ? `${node.children.length} 个子进程${hasPrunedBranches ? '（含未显示的子进程）' : ''}`
      : '含未显示的子进程';

  return { displayBytes, showFootprintNote, childrenNote };
}

/** 拼出副行开头那句「自身 X MB · ...」 */
export function footprintNoteText(node: ProcNode, childrenNote: string): string {
  return `自身 ${formatBytes(node.footprintBytes)} · ${childrenNote}`;
}
