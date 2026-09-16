// Memory Watcher Bridge
//
// 与 memory-watcher（Tauri 应用）的本地 WebSocket 服务保持长连接：
// - 每 3 秒上报 renderer 进程 pid → tab 的映射（依赖 chrome.processes，
//   该 API 仅在 Chrome Dev/Canary/for Testing 通道可用）
// - 接收 discard 命令，休眠指定 pid 对应的 tab
// - 服务端每 20 秒发应用层 ping，收发消息会重置 MV3 service worker
//   的空闲计时，从而保持 worker 常驻

const BRIDGE_URL = 'ws://127.0.0.1:8967';
const REPORT_INTERVAL_MS = 3000;
const RECONNECT_DELAY_MS = 5000;

const hasProcessesApi = typeof chrome.processes !== 'undefined';
if (!hasProcessesApi) {
  console.warn('chrome.processes 不可用（需要 Dev/Canary/for Testing 通道），无法上报 pid→tab 映射');
}

let ws = null;
let reportTimer = null;

function connect() {
  // service worker 被回收后 timer 全部丢失，alarm 唤醒时可能重复触发
  if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
    return;
  }
  ws = new WebSocket(BRIDGE_URL);

  ws.onopen = () => {
    console.log('已连接 memory-watcher');
    void reportTabs();
    reportTimer = setInterval(() => void reportTabs(), REPORT_INTERVAL_MS);
  };

  ws.onmessage = (event) => {
    let msg;
    try {
      msg = JSON.parse(event.data);
    } catch {
      return;
    }
    if (msg.type === 'ping') {
      send({ type: 'pong' });
    } else if (msg.type === 'discard') {
      void handleDiscard(msg.id, msg.pid);
    } else if (msg.type === 'discardAll') {
      void handleDiscardAll(msg.id);
    }
  };

  ws.onclose = () => {
    clearInterval(reportTimer);
    ws = null;
    setTimeout(connect, RECONNECT_DELAY_MS);
  };
  // onerror 之后必然触发 onclose，重连只挂在 onclose 上
}

function send(obj) {
  if (ws && ws.readyState === WebSocket.OPEN) {
    ws.send(JSON.stringify(obj));
  }
}

/**
 * 采集本浏览器实例的进程快照：主进程 pid 与所有 renderer 进程服务的 tab。
 * 一个 renderer 可能服务多个同站 tab（进程共享），每进程一条 entry，
 * 标题取第一个 tab，附 (+n) 提示。
 */
async function collectSnapshot() {
  const [processes, tabs] = await Promise.all([
    chrome.processes.getProcessInfo([], false),
    chrome.tabs.query({}),
  ]);
  const tabById = new Map(tabs.map((t) => [t.id, t]));
  const browserProc = Object.values(processes).find((p) => p.type === 'browser');

  const entries = [];
  for (const proc of Object.values(processes)) {
    if (proc.type !== 'renderer') continue;
    const tabIds = proc.tasks.map((t) => t.tabId).filter((id) => id !== undefined);
    const known = tabIds.map((id) => tabById.get(id)).filter(Boolean);
    if (known.length === 0) continue;
    const title = known.length > 1 ? `${known[0].title} (+${known.length - 1})` : known[0].title;
    entries.push({
      pid: proc.osProcessId,
      tabId: known[0].id,
      title,
      active: known.some((t) => t.active),
      audible: known.some((t) => t.audible),
      allTabIds: tabIds,
    });
  }
  return { browserPid: browserProc ? browserProc.osProcessId : null, entries };
}

async function reportTabs() {
  if (!hasProcessesApi) return;
  try {
    const { browserPid, entries } = await collectSnapshot();
    send({
      type: 'tabs',
      browserPid,
      tabs: entries.map(({ pid, tabId, title, active }) => ({ pid, tabId, title, active })),
    });
  } catch (e) {
    console.warn('上报 tab 映射失败', e);
  }
}

async function handleDiscard(id, pid) {
  const fail = (error) => send({ type: 'result', id, ok: false, error });
  if (!hasProcessesApi) {
    fail('chrome.processes 不可用（需要 Dev/Canary/for Testing 通道）');
    return;
  }
  try {
    const { entries } = await collectSnapshot();
    const entry = entries.find((e) => e.pid === pid);
    if (!entry) {
      fail(`pid ${pid} 没有对应的 tab`);
      return;
    }
    // 前台 tab discard 无效（实测会立即重新加载），明确拒绝
    if (entry.active) {
      fail('前台 tab 无法休眠，请先切换到其他 tab');
      return;
    }
    // 正在出声的 tab 会被 Chrome 拒绝，提前给出具体原因
    if (entry.audible) {
      fail('该 tab 正在播放声音，无法休眠');
      return;
    }
    // 进程被多个 tab 共享时全部休眠，否则进程内存不会回落
    for (const tabId of entry.allTabIds) {
      await chrome.tabs.discard(tabId);
    }
    send({ type: 'result', id, ok: true });
  } catch (e) {
    fail(friendlyDiscardError(String(e && e.message ? e.message : e)));
  }
}

/** 休眠本浏览器实例的全部后台 tab，回执成功休眠的进程数。 */
async function handleDiscardAll(id) {
  if (!hasProcessesApi) {
    send({ type: 'result', id, ok: false, error: 'chrome.processes 不可用（需要 Dev/Canary/for Testing 通道）' });
    return;
  }
  try {
    const { entries } = await collectSnapshot();
    let discarded = 0;
    for (const entry of entries) {
      // 前台/出声/受保护的进程跳过，不算失败
      if (entry.active || entry.audible) continue;
      try {
        for (const tabId of entry.allTabIds) {
          await chrome.tabs.discard(tabId);
        }
        discarded++;
      } catch {
        // 受保护 tab（DevTools/媒体采集等）跳过
      }
    }
    send({ type: 'result', id, ok: true, discarded });
  } catch (e) {
    send({ type: 'result', id, ok: false, error: String(e && e.message ? e.message : e) });
  }
}

/**
 * 把 Chrome 原生的 discard 拒绝错误翻译成可理解的提示。
 * "Cannot discard tab with id: N." 的常见原因：开着 DevTools、
 * 正在使用摄像头/麦克风/屏幕共享、画中画等受保护状态。
 */
function friendlyDiscardError(message) {
  if (message.startsWith('Cannot discard tab')) {
    return '该 tab 处于受保护状态，无法休眠（可能开着 DevTools、正在使用摄像头/麦克风或画中画）';
  }
  return message;
}

// service worker 被终止后 setTimeout 重连会随之丢失，
// 用 alarm（最小周期 30s）唤醒 worker 兜底重连
chrome.alarms.create('reconnect', { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(() => connect());

connect();
