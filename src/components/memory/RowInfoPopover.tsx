import { useEffect, useRef, useState } from 'react';
import type { ProcNode } from '../../types';
import { processInfoText } from '../../lib/memory/processInfo';

interface RowInfoPopoverProps {
  node: ProcNode;
}

const FEEDBACK_RESET_MS = 1500;

/** 行内 ⓘ 按钮：点开一个浮层展示进程详情，右上角可一键复制 */
export function RowInfoPopover({ node }: RowInfoPopoverProps) {
  const [open, setOpen] = useState(false);
  const [copyHint, setCopyHint] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  // 点击浮层外部或按 Esc 关闭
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

  // 关闭后清掉复制反馈，下次打开是干净状态
  useEffect(() => {
    if (!open) setCopyHint(null);
  }, [open]);

  const doCopy = async () => {
    try {
      await navigator.clipboard.writeText(processInfoText(node));
      setCopyHint('已复制');
    } catch (e) {
      setCopyHint(`失败: ${e instanceof Error ? e.message : String(e)}`);
    }
    setTimeout(() => setCopyHint(null), FEEDBACK_RESET_MS);
  };

  return (
    <div ref={rootRef} className="relative shrink-0" onClick={(e) => e.stopPropagation()}>
      <button
        onClick={() => setOpen((v) => !v)}
        className={`w-5 text-[12px] rounded transition-colors ${
          open ? 'text-white/90 bg-white/10' : 'text-white/35 hover:text-white/90'
        }`}
        title="详细信息"
      >
        ⓘ
      </button>

      {open && (
        <div
          className="absolute right-0 top-full mt-1 z-20 w-[320px] max-w-[70vw] rounded-md
                     border border-white/15 bg-neutral-800/95 shadow-lg px-2.5 py-2
                     backdrop-blur-sm select-text"
        >
          <div className="flex items-start gap-2">
            <div className="flex-1 min-w-0 text-[11px] text-white/70 space-y-0.5">
              <div className="text-white/90 truncate">
                {node.name}
                {(node.tabTitle ?? node.label) && (
                  <span className="text-white/55"> — {node.tabTitle ?? node.label}</span>
                )}
              </div>
              <div>
                PID {node.pid} · 父进程 {node.ppid}
              </div>
              {node.tabTitle && <div className="break-all">服务的 Tab {node.tabTitle}</div>}
              {node.cwd && <div className="break-all">工作目录 {node.cwd}</div>}
              {node.ports.length > 0 && <div>监听端口 {node.ports.join(', ')}</div>}
              <div className="break-all font-mono text-white/45">
                {node.cmdline || '(命令行不可用)'}
              </div>
            </div>
            <button
              onClick={() => void doCopy()}
              className="shrink-0 rounded px-1.5 py-0.5 text-[11px] bg-white/10 text-white/75
                         hover:bg-white/20 hover:text-white/95 transition-colors"
              title="复制进程信息"
            >
              {copyHint ?? 'Copy'}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
