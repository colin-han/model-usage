import { describe, expect, it } from 'vitest';
import type { ProcNode } from '../../types';
import { filterTree, searchExpandAll } from './treeFilter';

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

/** iTerm2 › zsh › java(edt-backend, :8080) 与 iTerm2 › zsh › node(vite) */
function sample(): ProcNode[] {
  return [
    node({
      pid: 1,
      name: 'iTerm2',
      children: [
        node({
          pid: 2,
          name: 'zsh',
          isHot: false,
          children: [
            node({
              pid: 3,
              name: 'java',
              label: 'EdtApplication',
              projectName: 'edt-backend',
              ports: [8080],
              cmdline: 'java -Xmx4g com.essex.EdtApplication',
            }),
            node({
              pid: 4,
              name: 'node',
              label: 'vite dev',
              projectName: 'edt-web',
              cmdline: 'node vite dev',
            }),
          ],
        }),
      ],
    }),
    node({ pid: 10, name: 'Google Chrome' }),
  ];
}

describe('filterTree', () => {
  it('空 query 原样返回', () => {
    expect(filterTree(sample(), '')).toEqual(sample());
  });

  it('只有空白的 query 也原样返回', () => {
    expect(filterTree(sample(), '   ')).toEqual(sample());
  });

  it('按进程名匹配，并保留祖先链', () => {
    const out = filterTree(sample(), 'java');
    expect(out).toHaveLength(1);
    expect(out[0].pid).toBe(1);
    expect(out[0].children[0].pid).toBe(2);
    expect(out[0].children[0].children).toHaveLength(1);
    expect(out[0].children[0].children[0].pid).toBe(3);
  });

  it('按项目名匹配', () => {
    const out = filterTree(sample(), 'edt-web');
    expect(out[0].children[0].children).toHaveLength(1);
    expect(out[0].children[0].children[0].pid).toBe(4);
  });

  it('按端口匹配', () => {
    const out = filterTree(sample(), '8080');
    expect(out[0].children[0].children[0].pid).toBe(3);
  });

  it('按命令行匹配', () => {
    const out = filterTree(sample(), 'Xmx4g');
    expect(out[0].children[0].children[0].pid).toBe(3);
  });

  it('按语义标签匹配', () => {
    const out = filterTree(sample(), 'vite');
    expect(out[0].children[0].children[0].pid).toBe(4);
  });

  it('大小写不敏感', () => {
    expect(filterTree(sample(), 'CHROME')).toHaveLength(1);
    expect(filterTree(sample(), 'CHROME')[0].pid).toBe(10);
  });

  it('命中父节点时保留其全部子树', () => {
    const out = filterTree(sample(), 'iTerm2');
    expect(out).toHaveLength(1);
    expect(out[0].children[0].children).toHaveLength(2);
  });

  it('无匹配返回空数组', () => {
    expect(filterTree(sample(), 'zzzz')).toEqual([]);
  });
});

describe('searchExpandAll', () => {
  it('搜索词非空时应强制展开全树', () => {
    // 默认只展开根节点这一层，命中节点大概率藏在收起的祖先下面；
    // 若不强制展开，搜出来的结果全被收着，等于没搜到。
    expect(searchExpandAll('vite')).toBe(true);
  });

  it('搜索词为空_或全是空白时不强制展开_按用户原本的展开状态渲染', () => {
    expect(searchExpandAll('')).toBe(false);
    expect(searchExpandAll('   ')).toBe(false);
  });
});
