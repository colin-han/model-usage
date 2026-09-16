import { describe, expect, it } from 'vitest';
import { processInfoText } from './processInfo';
import type { ProcNode } from '../../types';

function makeNode(overrides: Partial<ProcNode> = {}): ProcNode {
  return {
    pid: 1234,
    ppid: 1,
    footprintBytes: 0,
    subtreeBytes: 0,
    name: 'node',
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
    ...overrides,
  };
}

describe('processInfoText', () => {
  it('包含名称、PID 与父进程', () => {
    const text = processInfoText(makeNode());
    expect(text).toContain('node');
    expect(text).toContain('PID 1234');
    expect(text).toContain('父进程 1');
  });

  it('有 label 时拼在名称后面', () => {
    const text = processInfoText(makeNode({ label: 'vite dev server' }));
    expect(text).toContain('node — vite dev server');
  });

  it('有 cwd 与端口时包含对应行', () => {
    const text = processInfoText(
      makeNode({ cwd: '/Users/foo/project', ports: [3000, 5173] }),
    );
    expect(text).toContain('工作目录 /Users/foo/project');
    expect(text).toContain('监听端口 3000, 5173');
  });

  it('无 cwd、无端口时不输出对应行', () => {
    const text = processInfoText(makeNode());
    expect(text).not.toContain('工作目录');
    expect(text).not.toContain('监听端口');
  });

  it('有 tab 标题时包含服务的 tab 行，无则不输出', () => {
    expect(processInfoText(makeNode({ tabTitle: 'Wikipedia' }))).toContain(
      '服务的 Tab Wikipedia',
    );
    expect(processInfoText(makeNode())).not.toContain('服务的 Tab');
  });

  it('命令行存在时原样附上，缺失时给占位符', () => {
    expect(processInfoText(makeNode({ cmdline: '/usr/bin/node index.js' }))).toContain(
      '/usr/bin/node index.js',
    );
    expect(processInfoText(makeNode())).toContain('(命令行不可用)');
  });
});
