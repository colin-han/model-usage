import type { ProcNode } from '../../types';

/** 一个节点自身是否命中（不考虑子孙） */
function matches(node: ProcNode, needle: string): boolean {
  const haystack = [
    node.name,
    node.label ?? '',
    node.projectName ?? '',
    node.cwd ?? '',
    node.cmdline,
    node.extraHints.join(' '),
    node.ports.join(' '),
  ]
    .join(' ')
    .toLowerCase();
  return haystack.includes(needle);
}

/**
 * 保留命中节点及其祖先链。
 * 若某节点自身命中，其整棵子树原样保留（父节点命中意味着整个应用都相关）。
 */
function pruneNode(node: ProcNode, needle: string): ProcNode | null {
  if (matches(node, needle)) return node;

  const children = node.children
    .map((c) => pruneNode(c, needle))
    .filter((c): c is ProcNode => c !== null);

  return children.length > 0 ? { ...node, children } : null;
}

export function filterTree(roots: ProcNode[], query: string): ProcNode[] {
  const needle = query.trim().toLowerCase();
  if (needle === '') return roots;

  return roots
    .map((r) => pruneNode(r, needle))
    .filter((r): r is ProcNode => r !== null);
}

/**
 * 搜索时是否应当强制展开全树。
 *
 * 默认状态模型是「展开集合」`expanded: Set<pid>`，默认空集合 = 只显示根节点
 * 那一层。`filterTree` 保留了命中节点的祖先链，但这些祖先默认就是收起的，
 * 命中节点会被盖住、界面上什么都看不见。所以搜索词非空时必须强制展开
 * 结果树的每一层；搜索词清空后应恢复用户原本的展开状态，所以这里只是
 * 渲染时的一个开关，不修改也不清空真正的 `expanded` state。
 */
export function searchExpandAll(query: string): boolean {
  return query.trim() !== '';
}
