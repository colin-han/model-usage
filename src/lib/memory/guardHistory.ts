import type { GuardEvent } from '../../types';

/** 一次干预：首条是「已通知」事件，后续是停止 / 终止 */
export interface GuardIncident {
  id: number;
  /** 通知事件；历史被截断时可能缺失，退而用最早的一条 */
  first: GuardEvent;
  /** 按时间正序 */
  events: GuardEvent[];
}

/** 把新在前的扁平事件列表按 incidentId 聚成干预，干预本身仍新在前 */
export function groupIncidents(history: GuardEvent[]): GuardIncident[] {
  const byId = new Map<number, GuardEvent[]>();
  for (const e of history) {
    const list = byId.get(e.incidentId);
    if (list) list.push(e);
    else byId.set(e.incidentId, [e]);
  }
  return [...byId.entries()]
    .map(([id, list]) => {
      const events = [...list].sort((a, b) => a.at - b.at);
      return { id, first: events[0], events };
    })
    .sort((a, b) => b.first.at - a.first.at);
}

export const TOOL_LABEL: Record<GuardEvent['tool'], string> = {
  jest: 'jest',
  gradle: 'gradle test',
};

/** 单条事件的一句话描述 */
export function describeEvent(e: GuardEvent): string {
  switch (e.action) {
    case 'notified':
      if (!e.deliveredVia) return e.detail ?? '消息未送达';
      return e.postponed
        ? `经 ${e.deliveredVia} 通知重启（maxWorkers=2），其它测试占 ${e.otherWorkers} 个 worker，要求推迟 5 分钟`
        : `经 ${e.deliveredVia} 通知用 maxWorkers=2 重启`;
    case 'stopped':
      return 'agent 已自行停止原进程';
    case 'killed':
      return e.detail ?? '已强制终止';
  }
}
