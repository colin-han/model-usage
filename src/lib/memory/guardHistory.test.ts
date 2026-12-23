import { describe, expect, it } from 'vitest';
import type { GuardEvent } from '../../types';
import { describeEvent, groupIncidents } from './guardHistory';

function ev(partial: Partial<GuardEvent>): GuardEvent {
  return {
    incidentId: 1,
    at: 0,
    action: 'notified',
    tool: 'jest',
    sessionCwd: '/w/a',
    sessionPid: 10,
    testPid: 20,
    workers: 6,
    otherWorkers: 0,
    postponed: false,
    deliveredVia: 'cmux term_1',
    detail: null,
    ...partial,
  };
}

describe('groupIncidents', () => {
  it('按 incidentId 聚合，干预新在前、事件按时间正序', () => {
    const history = [
      ev({ incidentId: 2, at: 300, action: 'notified' }),
      ev({ incidentId: 1, at: 200, action: 'killed' }),
      ev({ incidentId: 1, at: 100, action: 'notified' }),
    ];
    const incidents = groupIncidents(history);
    expect(incidents.map((i) => i.id)).toEqual([2, 1]);
    expect(incidents[1].events.map((e) => e.action)).toEqual(['notified', 'killed']);
    expect(incidents[1].first.at).toBe(100);
  });

  it('空历史返回空数组', () => {
    expect(groupIncidents([])).toEqual([]);
  });
});

describe('describeEvent', () => {
  it('送达失败时展示原因', () => {
    expect(describeEvent(ev({ deliveredVia: null, detail: '消息未送达: x' }))).toBe('消息未送达: x');
  });

  it('展示送达渠道', () => {
    expect(describeEvent(ev({ deliveredVia: 'flagship p/W-M-1' }))).toBe(
      '经 flagship p/W-M-1 通知用 maxWorkers=2 重启',
    );
  });

  it('要求推迟时带上其它测试的 worker 数', () => {
    expect(describeEvent(ev({ postponed: true, otherWorkers: 9 }))).toContain('9 个 worker');
  });
});
