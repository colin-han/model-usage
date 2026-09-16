import { describe, expect, it } from 'vitest';
import type { ProcNode } from '../../types';
import type { MergedNode } from './collapseChains';
import { autoExpandPids } from './autoExpand';

const GB = 1024 * 1024 * 1024;

function proc(partial: Partial<ProcNode> & { pid: number }): ProcNode {
  return {
    ppid: 0,
    footprintBytes: 0,
    subtreeBytes: 0,
    name: 'proc',
    label: null,
    extraHints: [],
    projectName: null,
    cwd: null,
    cmdline: '',
    ports: [],
    startedAt: 0,
    isHot: true,
    tabTitle: null,
    isConnectedBrowser: false,
    children: [],
    ...partial,
  };
}

function row(
  partial: Partial<ProcNode> & { pid: number },
  children: MergedNode[] = [],
  chain: ProcNode[] = [],
): MergedNode {
  const node = proc(partial);
  return { node, chain, branchBytes: node.subtreeBytes, children };
}

describe('autoExpandPids', () => {
  it('没有超过 1GB 的进程时返回空集合', () => {
    const roots = [row({ pid: 1, footprintBytes: 500 * 1024 * 1024 })];
    expect(autoExpandPids(roots).expandPids.size).toBe(0);
  });

  it('恰好等于 1GB 不触发（要求严格超过）', () => {
    const roots = [row({ pid: 1, footprintBytes: GB })];
    expect(autoExpandPids(roots).expandPids.size).toBe(0);
  });

  it('目标在深层时返回全部祖先行的 pid_不含目标自身', () => {
    // 1 > 2 > 3(2GB)
    const roots = [
      row({ pid: 1 }, [row({ pid: 2 }, [row({ pid: 3, footprintBytes: 2 * GB })])]),
    ];
    expect([...autoExpandPids(roots).expandPids].sort()).toEqual([1, 2]);
  });

  it('目标是根节点时无需展开任何行', () => {
    const roots = [row({ pid: 1, footprintBytes: 2 * GB })];
    expect(autoExpandPids(roots).expandPids.size).toBe(0);
  });

  it('前三名的祖先链取并集', () => {
    // 四个超阈值目标分布在不同分支：1>2(3GB)、1>3>4(2.5GB)、5>6(2GB)、7>8(1.5GB 第四名)
    const roots = [
      row({ pid: 1 }, [
        row({ pid: 2, footprintBytes: 3 * GB }),
        row({ pid: 3 }, [row({ pid: 4, footprintBytes: 2.5 * GB })]),
      ]),
      row({ pid: 5 }, [row({ pid: 6, footprintBytes: 2 * GB })]),
      row({ pid: 7 }, [row({ pid: 8, footprintBytes: 1.5 * GB })]),
    ];
    // 第四名(pid 8)不入选，所以 7 不在展开集合里
    const out = autoExpandPids(roots);
    expect([...out.expandPids].sort()).toEqual([1, 3, 5]);
    // 目标集合是前三名本身，用于界面标警灯
    expect([...out.targetPids].sort()).toEqual([2, 4, 6]);
  });

  it('取自身内存排名_而非子树总和排名', () => {
    // pid 10 子树 8GB 但自身仅 100MB，不该因子树大而入选
    const roots = [
      row({ pid: 10, footprintBytes: 100 * 1024 * 1024, subtreeBytes: 8 * GB }, [
        row({ pid: 11, footprintBytes: 1.2 * GB }),
      ]),
      row({ pid: 20, footprintBytes: 1.5 * GB }),
    ];
    // 入选者：11（祖先 10）和 20（根）；10 自己不是目标但作为祖先被展开
    expect([...autoExpandPids(roots).expandPids].sort()).toEqual([10]);
  });

  it('被折叠进链的进程也参与比较', () => {
    const chained = row(
      { pid: 5, footprintBytes: 200 * 1024 * 1024 },
      [],
      [proc({ pid: 4, footprintBytes: 3 * GB, isHot: false })],
    );
    const roots = [row({ pid: 1 }, [chained])];
    const out = autoExpandPids(roots);
    expect([...out.expandPids]).toEqual([1]);
    // 目标以该行链尾 pid 标识
    expect([...out.targetPids]).toEqual([5]);
  });

  it('并列时 pid 较小者优先_保证刷新间稳定', () => {
    // 四个并列 2GB，各在独立父节点下，只有前三名的父节点被展开
    const roots = [
      row({ pid: 40 }, [row({ pid: 41, footprintBytes: 2 * GB })]),
      row({ pid: 10 }, [row({ pid: 11, footprintBytes: 2 * GB })]),
      row({ pid: 30 }, [row({ pid: 31, footprintBytes: 2 * GB })]),
      row({ pid: 20 }, [row({ pid: 21, footprintBytes: 2 * GB })]),
    ];
    // pid 11/21/31 入选（41 落选），展开 10/20/30
    expect([...autoExpandPids(roots).expandPids].sort()).toEqual([10, 20, 30]);
  });

  it('不足三个超阈值时有几个展开几个', () => {
    const roots = [
      row({ pid: 1 }, [row({ pid: 2, footprintBytes: 2 * GB })]),
      row({ pid: 3, footprintBytes: 500 * 1024 * 1024 }),
    ];
    expect([...autoExpandPids(roots).expandPids]).toEqual([1]);
  });

  it('空树返回空集合', () => {
    expect(autoExpandPids([]).expandPids.size).toBe(0);
  });

  it('例外名单_VirtualMachine_阈值为3_3GB', () => {
    const below = [
      row({ pid: 1, name: 'com.apple.Virtualization.VirtualMachine', footprintBytes: 3.2 * GB }),
    ];
    expect(autoExpandPids(below).targetPids.size).toBe(0);

    const above = [
      row({ pid: 1, name: 'com.apple.Virtualization.VirtualMachine', footprintBytes: 3.4 * GB }),
    ];
    expect([...autoExpandPids(above).targetPids]).toEqual([1]);
  });

  it('例外名单_Teams_阈值为3GB', () => {
    const below = [row({ pid: 1, name: 'Microsoft Teams', footprintBytes: 2.5 * GB })];
    expect(autoExpandPids(below).targetPids.size).toBe(0);

    const above = [row({ pid: 1, name: 'Microsoft Teams WebView', footprintBytes: 3.1 * GB })];
    expect([...autoExpandPids(above).targetPids]).toEqual([1]);
  });

  it('例外名单进程落选后_名额让给普通进程', () => {
    // VM 2GB 低于其 3.3GB 阈值不入围；三个普通进程 1.2/1.3/1.4GB 全部入选
    const roots = [
      row({ pid: 1, name: 'com.apple.Virtualization.VirtualMachine', footprintBytes: 2 * GB }),
      row({ pid: 2, footprintBytes: 1.2 * GB }),
      row({ pid: 3, footprintBytes: 1.3 * GB }),
      row({ pid: 4, footprintBytes: 1.4 * GB }),
    ];
    expect([...autoExpandPids(roots).targetPids].sort()).toEqual([2, 3, 4]);
  });

  it('例外名单匹配大小写不敏感', () => {
    const roots = [row({ pid: 1, name: 'MICROSOFT TEAMS', footprintBytes: 2.9 * GB })];
    expect(autoExpandPids(roots).targetPids.size).toBe(0);
  });
});
