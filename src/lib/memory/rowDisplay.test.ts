import { describe, expect, it } from 'vitest';
import type { ProcNode } from '../../types';
import { computeRowDisplay, footprintNoteText } from './rowDisplay';

const MB = 1024 * 1024;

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

describe('computeRowDisplay', () => {
  it('叶子节点直接显示自身内存', () => {
    const n = node({ pid: 1, footprintBytes: 80 * MB, subtreeBytes: 80 * MB });
    const r = computeRowDisplay(n);
    expect(r.displayBytes).toBe(80 * MB);
    expect(r.showFootprintNote).toBe(false);
  });

  it('有可见子节点时显示子树总和', () => {
    const child = node({ pid: 2, footprintBytes: 60 * MB, subtreeBytes: 60 * MB });
    const n = node({
      pid: 1,
      footprintBytes: 80 * MB,
      subtreeBytes: 140 * MB,
      children: [child],
    });
    const r = computeRowDisplay(n);
    expect(r.displayBytes).toBe(140 * MB);
    expect(r.showFootprintNote).toBe(true);
    expect(r.childrenNote).toBe('1 个子进程');
  });

  it('子孙全部被剪枝时仍显示子树总和_而非自身', () => {
    // 某 node 进程自身 200MB，fork 了 40 个各 60MB 的 worker，无一进 top 50，
    // children 数组为空，但 subtreeBytes 仍是全量 2.6GB。
    const n = node({
      pid: 1,
      footprintBytes: 200 * MB,
      subtreeBytes: 200 * MB + 40 * 60 * MB,
      children: [],
    });
    const r = computeRowDisplay(n);
    expect(r.displayBytes).toBe(200 * MB + 40 * 60 * MB);
    expect(r.showFootprintNote).toBe(true);
    expect(r.childrenNote).toBe('含未显示的子进程');
  });

  it('部分子树被剪枝时子进程数量要如实说明还有未显示的部分', () => {
    // 可见子节点只有 1 个，但 subtreeBytes 说明还有别的子树被整体剪掉了
    const visibleChild = node({ pid: 2, footprintBytes: 60 * MB, subtreeBytes: 60 * MB });
    const n = node({
      pid: 1,
      footprintBytes: 80 * MB,
      subtreeBytes: 80 * MB + 60 * MB + 200 * MB, // 60(可见) + 200(被剪掉、不在 children 里)
      children: [visibleChild],
    });
    const r = computeRowDisplay(n);
    expect(r.childrenNote).toBe('1 个子进程（含未显示的子进程）');
  });

  it('自身占比过小时不显示自身说明行', () => {
    const child = node({ pid: 2, footprintBytes: 1000 * MB, subtreeBytes: 1000 * MB });
    const n = node({
      pid: 1,
      footprintBytes: 1 * MB, // 远小于子树的 5%
      subtreeBytes: 1001 * MB,
      children: [child],
    });
    const r = computeRowDisplay(n);
    expect(r.showFootprintNote).toBe(false);
  });
});

describe('footprintNoteText', () => {
  it('拼出自身内存与子进程说明', () => {
    const n = node({ pid: 1, footprintBytes: 80 * MB });
    expect(footprintNoteText(n, '含未显示的子进程')).toBe('自身 80 MB · 含未显示的子进程');
  });
});
