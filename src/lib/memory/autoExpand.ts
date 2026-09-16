import type { ProcNode } from '../../types';
import type { MergedNode } from './collapseChains';

const GB = 1024 * 1024 * 1024;

/** 默认的自动展开阈值（自身内存严格大于） */
const DEFAULT_THRESHOLD = 1 * GB;

/**
 * 例外名单：这些进程天生就吃内存，用更高的阈值避免它们常驻警灯。
 * 按进程名子串匹配（大小写不敏感），命中第一条即生效。
 */
const THRESHOLD_OVERRIDES: readonly { match: string; threshold: number }[] = [
  { match: 'virtualmachine', threshold: 3.3 * GB },
  { match: 'teams', threshold: 3 * GB },
];

/** 自动展开的名额：入围者中自身内存前 N 名 */
const AUTO_EXPAND_TOP_N = 3;

/** 该进程适用的阈值：命中例外名单用名单值，否则用默认 1GB */
export function thresholdFor(name: string): number {
  const lower = name.toLowerCase();
  for (const rule of THRESHOLD_OVERRIDES) {
    if (lower.includes(rule.match)) return rule.threshold;
  }
  return DEFAULT_THRESHOLD;
}

/** 进程是否入围：自身 footprint 严格超过它自己适用的阈值 */
function qualifies(p: ProcNode): boolean {
  return p.footprintBytes > thresholdFor(p.name);
}

/** 一行代表的进程（链尾 + 被折叠的链上节点）里，入围者的最大自身内存；无人入围为 null */
function rowQualifyingBytes(row: MergedNode): number | null {
  let max: number | null = null;
  for (const p of [row.node, ...row.chain]) {
    if (qualifies(p) && (max === null || p.footprintBytes > max)) {
      max = p.footprintBytes;
    }
  }
  return max;
}

export interface AutoExpandResult {
  /** 为让目标行可见而需要展开的祖先行 pid（去重并集，不含目标自身） */
  expandPids: ReadonlySet<number>;
  /** 入选的目标行（链尾节点）pid，界面上标警灯 */
  targetPids: ReadonlySet<number>;
}

/**
 * 找出「自身内存超过各自阈值」的进程中前 N 名，自动展开其祖先链并标警灯。
 *
 * 阈值按进程分级：例外名单（VirtualMachine 3.3GB、Teams 3GB）之外默认 1GB——
 * 虚拟机、Teams 这类天生吃内存的进程用统一阈值会常驻警灯，反而失去提醒意义。
 * 只看自身 footprint、不看子树总和——子树大的父节点（如 Chrome 主进程）
 * 往往自己并不占内存，真正的元凶在子进程里。每轮快照重新推导：
 * 目标内存降下去后推导结果消失，自动展开随之收起；推导结果与用户手工
 * 展开集合取并集渲染，互不干扰。
 *
 * 排名并列时 pid 较小者优先，保证相邻两次刷新目标不来回跳。
 */
export function autoExpandPids(
  roots: MergedNode[],
  topN = AUTO_EXPAND_TOP_N,
): AutoExpandResult {
  // 收集全部入围的行及其祖先链
  const candidates: { bytes: number; pid: number; ancestors: number[] }[] = [];

  const walk = (row: MergedNode, ancestors: number[]) => {
    const bytes = rowQualifyingBytes(row);
    if (bytes !== null) {
      candidates.push({ bytes, pid: row.node.pid, ancestors });
    }
    const next = [...ancestors, row.node.pid];
    for (const child of row.children) walk(child, next);
  };
  for (const root of roots) walk(root, []);

  candidates.sort((a, b) => b.bytes - a.bytes || a.pid - b.pid);

  const expandPids = new Set<number>();
  const targetPids = new Set<number>();
  for (const c of candidates.slice(0, topN)) {
    targetPids.add(c.pid);
    for (const pid of c.ancestors) expandPids.add(pid);
  }
  return { expandPids, targetPids };
}
