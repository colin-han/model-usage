import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { ProcNode } from '../../types';
import { processInfoText } from '../../lib/memory/processInfo';

interface RowActionMenuProps {
  node: ProcNode;
}

/** kill / force kill 点击后进入确认态，二次确认才真正发信号 */
type MenuState =
  | { view: 'menu' }
  | { view: 'confirm'; force: boolean }
  | { view: 'feedback'; text: string; isError: boolean };

const FEEDBACK_DISMISS_MS = 1500;

export function RowActionMenu({ node }: RowActionMenuProps) {
  const [open, setOpen] = useState(false);
  const [state, setState] = useState<MenuState>({ view: 'menu' });
  const rootRef = useRef<HTMLDivElement>(null);

  // 点击菜单外部或按 Esc 关闭
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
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

  // 关闭后重置回菜单首页，避免下次打开还停在确认态
  useEffect(() => {
    if (!open) setState({ view: 'menu' });
  }, [open]);

  const showFeedback = (text: string, isError: boolean) => {
    setState({ view: 'feedback', text, isError });
    setTimeout(() => setOpen(false), FEEDBACK_DISMISS_MS);
  };

  const doKill = async (force: boolean) => {
    try {
      await invoke('kill_process', { pid: node.pid, force });
      showFeedback('信号已发送', false);
    } catch (e) {
      showFeedback(`失败: ${e instanceof Error ? e.message : String(e)}`, true);
    }
  };

  // 休眠可逆（点回 tab 即重新加载），不做二次确认
  const doDiscard = async () => {
    try {
      await invoke('discard_tab', { pid: node.pid });
      showFeedback('Tab 已休眠', false);
    } catch (e) {
      showFeedback(`失败: ${e instanceof Error ? e.message : String(e)}`, true);
    }
  };

  // 浏览器主进程行：休眠该实例的全部后台 tab，回报休眠的进程数
  const doDiscardAll = async () => {
    try {
      const count = await invoke<number>('discard_all_tabs', { pid: node.pid });
      showFeedback(`已休眠 ${count} 个进程`, false);
    } catch (e) {
      showFeedback(`失败: ${e instanceof Error ? e.message : String(e)}`, true);
    }
  };

  const doCopy = async () => {
    try {
      await navigator.clipboard.writeText(processInfoText(node));
      showFeedback('已复制', false);
    } catch (e) {
      showFeedback(`复制失败: ${e instanceof Error ? e.message : String(e)}`, true);
    }
  };

  const itemClass =
    'w-full text-left px-2.5 py-1 text-[12px] hover:bg-white/10 transition-colors';

  return (
    <div ref={rootRef} className="relative shrink-0" onClick={(e) => e.stopPropagation()}>
      <button
        onClick={() => setOpen((v) => !v)}
        className={`w-5 text-[13px] rounded transition-colors ${
          open ? 'text-white/90 bg-white/10' : 'text-white/35 hover:text-white/90'
        }`}
        title="操作"
      >
        ⋯
      </button>

      {open && (
        <div
          className="absolute right-0 top-full mt-1 z-20 min-w-[140px] rounded-md
                     border border-white/15 bg-neutral-800/95 shadow-lg py-1
                     backdrop-blur-sm"
        >
          {state.view === 'menu' && (
            <>
              {node.tabTitle && (
                <button
                  className={`${itemClass} text-white/85`}
                  onClick={() => void doDiscard()}
                >
                  休眠 Tab
                </button>
              )}
              {node.isConnectedBrowser && (
                <button
                  className={`${itemClass} text-white/85`}
                  onClick={() => void doDiscardAll()}
                >
                  休眠所有 Tab
                </button>
              )}
              <button
                className={`${itemClass} text-white/85`}
                onClick={() => setState({ view: 'confirm', force: false })}
              >
                Kill
              </button>
              <button
                className={`${itemClass} text-red-300`}
                onClick={() => setState({ view: 'confirm', force: true })}
              >
                Force Kill
              </button>
              <button className={`${itemClass} text-white/85`} onClick={() => void doCopy()}>
                Copy
              </button>
            </>
          )}

          {state.view === 'confirm' && (
            <div className="px-2.5 py-1.5 space-y-1.5">
              <div className="text-[11px] text-white/70">
                {state.force ? '强制结束' : '结束'}进程 {node.pid}？
              </div>
              <div className="flex gap-1.5">
                <button
                  className={`flex-1 rounded px-1.5 py-0.5 text-[11px] transition-colors ${
                    state.force
                      ? 'bg-red-500/30 text-red-200 hover:bg-red-500/45'
                      : 'bg-white/15 text-white/90 hover:bg-white/25'
                  }`}
                  onClick={() => void doKill(state.force)}
                >
                  确认
                </button>
                <button
                  className="flex-1 rounded px-1.5 py-0.5 text-[11px] bg-white/5
                             text-white/60 hover:bg-white/15 transition-colors"
                  onClick={() => setState({ view: 'menu' })}
                >
                  取消
                </button>
              </div>
            </div>
          )}

          {state.view === 'feedback' && (
            <div
              className={`px-2.5 py-1.5 text-[11px] break-all ${
                state.isError ? 'text-red-300' : 'text-emerald-300'
              }`}
            >
              {state.text}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
