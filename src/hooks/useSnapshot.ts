import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { Snapshot } from '../types';

/** 自动刷新间隔：内存变化快，独立于其它卡片的 refreshIntervalSec */
const REFRESH_INTERVAL_MS = 5000;

export function useSnapshot(enabled: boolean) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(enabled);
  // 防止上一轮请求还没回来就又发一轮
  const inFlight = useRef(false);

  const refresh = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setLoading(true);
    try {
      const next = await invoke<Snapshot>('get_snapshot');
      setSnapshot(next);
      setError(null);
    } catch (e) {
      // 采集失败时保留上一次的树，只显示错误提示
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      inFlight.current = false;
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    // 卡片被隐藏时不轮询——采集一次约 130ms 且要 fork ps/lsof，没人看就不该付这个代价
    if (!enabled) return;
    void refresh();
    const timer = setInterval(() => void refresh(), REFRESH_INTERVAL_MS);
    return () => clearInterval(timer);
  }, [enabled, refresh]);

  return { snapshot, error, loading, refresh };
}
