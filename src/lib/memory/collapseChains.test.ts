import { describe, expect, it } from 'vitest';
import type { ProcNode } from '../../types';
import { collapseChains } from './collapseChains';

function node(partial: Partial<ProcNode> & { pid: number }): ProcNode {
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

describe('collapseChains', () => {
  it('普通节点：无子节点，不产生链', () => {
    const out = collapseChains([node({ pid: 1, name: 'Chrome' })]);
    expect(out).toHaveLength(1);
    expect(out[0].chain).toEqual([]);
    expect(out[0].node.pid).toBe(1);
    expect(out[0].branchBytes).toBe(out[0].node.subtreeBytes);
  });

  it('热点节点即使只有一个子进程也不折叠', () => {
    const tree = node({
      pid: 1,
      name: 'node',
      isHot: true,
      subtreeBytes: 100,
      children: [node({ pid: 2, name: 'worker', subtreeBytes: 50 })],
    });
    const out = collapseChains([tree]);
    expect(out[0].chain).toEqual([]);
    expect(out[0].node.pid).toBe(1);
    expect(out[0].children).toHaveLength(1);
    expect(out[0].children[0].node.pid).toBe(2);
  });

  it('单节点链：非热点单子链折叠一层', () => {
    const tree = node({
      pid: 1,
      name: 'zsh',
      isHot: false,
      subtreeBytes: 1990,
      children: [
        node({ pid: 2, name: 'node', label: 'vite dev', isHot: true, subtreeBytes: 1982 }),
      ],
    });
    const out = collapseChains([tree]);
    expect(out).toHaveLength(1);
    expect(out[0].chain.map((c) => c.pid)).toEqual([1]);
    expect(out[0].node.pid).toBe(2);
    expect(out[0].node.label).toBe('vite dev');
    expect(out[0].branchBytes).toBe(1990);
  });

  it('多节点链：连续多层非热点单链全部折叠', () => {
    const tree = node({
      pid: 1,
      name: 'login',
      isHot: false,
      subtreeBytes: 500,
      children: [
        node({
          pid: 2,
          name: 'zsh',
          isHot: false,
          subtreeBytes: 500,
          children: [
            node({ pid: 3, name: 'node', isHot: true, subtreeBytes: 480, children: [] }),
          ],
        }),
      ],
    });
    const out = collapseChains([tree]);
    expect(out[0].chain.map((c) => c.pid)).toEqual([1, 2]);
    expect(out[0].node.pid).toBe(3);
    expect(out[0].branchBytes).toBe(500);
  });

  it('遇到多子节点即停止折叠', () => {
    const tree = node({
      pid: 1,
      name: 'zsh',
      isHot: false,
      subtreeBytes: 300,
      children: [
        node({ pid: 2, name: 'java', subtreeBytes: 200 }),
        node({ pid: 3, name: 'node', subtreeBytes: 90 }),
      ],
    });
    const out = collapseChains([tree]);
    expect(out[0].chain).toEqual([]);
    expect(out[0].node.pid).toBe(1);
    expect(out[0].children).toHaveLength(2);
  });

  it('branchBytes 取链首而非链尾的 subtreeBytes', () => {
    // 链首 zsh 自身占了一点内存（500 - 480 = 20），这部分要算在这一行头上，
    // 否则父节点看到的这一行数字会比自己记的账少。
    const tree = node({
      pid: 1,
      name: 'zsh',
      isHot: false,
      footprintBytes: 20,
      subtreeBytes: 500,
      children: [
        node({ pid: 2, name: 'node', isHot: true, footprintBytes: 480, subtreeBytes: 480 }),
      ],
    });
    const out = collapseChains([tree]);
    expect(out[0].branchBytes).toBe(500);
    expect(out[0].branchBytes).not.toBe(out[0].node.subtreeBytes);
  });
});
