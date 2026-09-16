import { describe, expect, it } from 'vitest';
import { formatBytes, formatDuration, shortenPath } from './format';

describe('formatBytes', () => {
  it('小于 1 GB 时用 MB 且不带小数', () => {
    expect(formatBytes(820 * 1024 * 1024)).toBe('820 MB');
  });

  it('大于等于 1 GB 时用 GB 且保留一位小数', () => {
    expect(formatBytes(2.4 * 1024 * 1024 * 1024)).toBe('2.4 GB');
  });

  it('小于 1 MB 时用 KB', () => {
    expect(formatBytes(512 * 1024)).toBe('512 KB');
  });

  it('0 字节', () => {
    expect(formatBytes(0)).toBe('0 KB');
  });
});

describe('formatDuration', () => {
  const now = 1_700_000_000_000;
  const minute = 60_000;
  const hour = 60 * minute;
  const day = 24 * hour;

  it('不足一小时只显示分钟', () => {
    expect(formatDuration(now - 18 * minute, now)).toBe('18m');
  });

  it('不足一天显示时和分', () => {
    expect(formatDuration(now - (3 * hour + 12 * minute), now)).toBe('3h12m');
  });

  it('超过一天显示天和小时', () => {
    expect(formatDuration(now - (2 * day + 4 * hour), now)).toBe('2d 4h');
  });

  it('刚启动显示 0m', () => {
    expect(formatDuration(now, now)).toBe('0m');
  });

  it('startedAt 为 0 时返回空串', () => {
    expect(formatDuration(0, now)).toBe('');
  });
});

describe('shortenPath', () => {
  it('home 目录替换为 ~', () => {
    expect(shortenPath('/Users/kejinghan/projects/edt/edt-web')).toBe('~/projects/edt/edt-web');
  });

  it('非 home 路径原样保留', () => {
    expect(shortenPath('/usr/local/bin')).toBe('/usr/local/bin');
  });

  it('超长路径中段省略', () => {
    const long = '/Users/kejinghan/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/very-deep-project';
    const out = shortenPath(long, 40);
    expect(out.length).toBeLessThanOrEqual(40);
    expect(out).toContain('…');
    expect(out.startsWith('~/')).toBe(true);
    expect(out.endsWith('very-deep-project')).toBe(true);
  });

  it('恰好等于上限时不省略', () => {
    expect(shortenPath('/usr/bin', 40)).toBe('/usr/bin');
  });
});
