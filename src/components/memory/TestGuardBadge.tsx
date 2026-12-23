import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { GuardStatus } from '../../types';
import { describeEvent, groupIncidents, TOOL_LABEL } from '../../lib/memory/guardHistory';
import { shortenPath } from '../../lib/memory/format';

const REFRESH_INTERVAL_MS = 5000;

function formatTime(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/**
 * 测试守护提示：卡片标题栏上的徽标，有干预记录时才出现；
 * 点开浮层查看历史（哪个目录的 Claude Code 会话启动了什么测试、用了几个 worker、做了什么）。
 */
export function TestGuardBadge() {
  const [status, setStatus] = useState<GuardStatus | null>(null);
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const next = await invoke<GuardStatus>('get_test_guard_status');
        if (!cancelled) setStatus(next);
      } catch (e) {
        console.error('获取测试守护状态失败', e);
      }
    };
    void load();
    const timer = setInterval(() => void load(), REFRESH_INTERVAL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, []);

  // 点击浮层外部或按 Esc 关闭
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('mousedown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  if (!status || status.history.length === 0) return null;

  const incidents = groupIncidents(status.history);
  const active = status.active > 0;

  return (
    <div ref={rootRef} className="relative">
      <button
        onClick={() => setOpen((v) => !v)}
        className={`rounded px-1.5 py-0.5 text-[11px] tabular-nums transition-colors ${
          active
            ? 'bg-amber-500/25 text-amber-200 animate-pulse'
            : 'bg-white/10 text-white/60 hover:text-white/90'
        }`}
        title="测试守护：限制 Claude Code 启动的 jest / gradle test 的 worker 数"
      >
        🛡 测试守护 {active ? `处理中 ${status.active}` : incidents.length}
      </button>

      {open && (
        <div
          className="absolute right-0 top-full mt-1 z-30 w-[380px] max-w-[80vw] max-h-[320px] overflow-auto
                     rounded-md border border-white/15 bg-neutral-800/95 shadow-lg px-2.5 py-2
                     backdrop-blur-sm select-text"
        >
          <div className="text-[11px] text-white/45 mb-1.5">
            worker 超过 3 个时通知 agent 用 maxWorkers=2 重启，30 秒未停止则强制终止
          </div>
          <ul className="space-y-2">
            {incidents.map(({ id, first, events }) => (
              <li key={id} className="text-[11px] text-white/70 border-t border-white/10 pt-1.5">
                <div className="flex justify-between gap-2">
                  <span className="text-white/90">
                    {TOOL_LABEL[first.tool]} · {first.workers} 个 worker
                  </span>
                  <span className="text-white/40 tabular-nums">{formatTime(first.at)}</span>
                </div>
                <div className="break-all" title={first.sessionCwd ?? undefined}>
                  会话目录 {first.sessionCwd ? shortenPath(first.sessionCwd, 60) : '(未知)'}
                  <span className="text-white/40">
                    {' '}
                    · claude {first.sessionPid} · 测试 {first.testPid}
                  </span>
                </div>
                {events.map((e) => (
                  <div
                    key={`${e.action}-${e.at}`}
                    className={e.action === 'killed' || !e.deliveredVia ? 'text-amber-300/90' : ''}
                  >
                    <span className="text-white/40 tabular-nums">{formatTime(e.at).slice(6)}</span>{' '}
                    {describeEvent(e)}
                  </div>
                ))}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
