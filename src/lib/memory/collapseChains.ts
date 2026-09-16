import type { ProcNode } from '../../types';

/**
 * 一行合并后的展示单元。
 *
 * 真实数据里顶层常见 zsh / bash / login 这类纯传递层：自己不占内存，只有一个
 * 子进程，白白多占一行还要多点一次。把这类「非热点单链」折叠成一行，
 * 链上的名字仍以暗色前缀显示，但名称/label/cwd/端口/详情面板都以链尾节点为准。
 */
export interface MergedNode {
  /** 链尾的实际节点，承载全部显示信息（名称、label、cwd、端口、命令行、详情） */
  node: ProcNode;
  /** 被折叠掉的前置节点，从外到内。可能为空数组 */
  chain: ProcNode[];
  /** 这一行代表的分支总内存 = 链首的 subtreeBytes（为空链时即 node.subtreeBytes） */
  branchBytes: number;
  children: MergedNode[];
}

/**
 * 从某个节点开始，沿着「非热点 + 恰好 1 个子节点」的链一路走到链尾。
 * 热点节点即使只有一个子进程也必须保留独立行，所以遇到 isHot 就停；
 * 子节点数不为 1（0 个或多个）同样停下，因为链条到此分叉或终止。
 */
function mergeNode(node: ProcNode): MergedNode {
  const chain: ProcNode[] = [];
  let current = node;

  while (!current.isHot && current.children.length === 1) {
    chain.push(current);
    current = current.children[0];
  }

  const branchBytes = chain.length > 0 ? chain[0].subtreeBytes : current.subtreeBytes;

  return {
    node: current,
    chain,
    branchBytes,
    children: current.children.map(mergeNode),
  };
}

export function collapseChains(nodes: ProcNode[]): MergedNode[] {
  return nodes.map(mergeNode);
}
