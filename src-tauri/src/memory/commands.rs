//! 内存进程树卡片对前端暴露的 Tauri command。

use std::sync::{Arc, Mutex};

use tauri::State;

use crate::memory::bridge::{self, Bridge};
use crate::memory::model::Snapshot;
use crate::memory::proc::project::ProjectResolver;
use crate::memory::snapshot;
use crate::memory::test_guard::{GuardStatus, TestGuard};

/// 跨次调用复用的状态。ProjectResolver 内部有缓存，必须长期持有。
pub struct MemoryState {
  resolver: Mutex<ProjectResolver>,
  bridge: Arc<Bridge>,
  guard: Arc<TestGuard>,
}

impl MemoryState {
  pub fn new(bridge: Arc<Bridge>, guard: Arc<TestGuard>) -> Self {
    Self {
      resolver: Mutex::new(ProjectResolver::new()),
      bridge,
      guard,
    }
  }
}

// `capture()` 里有两次 fork/exec + wait（ps + lsof），中位数耗时约 130ms；
// 默认的 Blocking 执行策略会在主线程同步跑掉这段时间，让 UI 周期性顿挫。
// 改成 async 让 tauri 把它扔到线程池执行，函数体本身仍是同步代码。
#[tauri::command(async)]
pub fn get_snapshot(state: State<'_, MemoryState>) -> Result<Snapshot, String> {
  let mut resolver = state
    .resolver
    .lock()
    .map_err(|e| format!("获取 resolver 锁失败: {e}"))?;
  let mut snapshot = snapshot::capture(&mut resolver);
  // 扩展在线时把 pid→tab 标题映射与浏览器主进程标记标注到进程树上
  let tabs = state.bridge.tabs();
  let browser_pids = state.bridge.browser_pids();
  if !tabs.is_empty() || !browser_pids.is_empty() {
    bridge::annotate_tree(&mut snapshot.roots, &tabs, &browser_pids);
  }
  Ok(snapshot)
}

/// 测试守护的干预状态与操作历史
#[tauri::command]
pub fn get_test_guard_status(state: State<'_, MemoryState>) -> GuardStatus {
  state.guard.status()
}

/// 请求浏览器扩展休眠（discard）pid 对应的 tab。
#[tauri::command]
pub async fn discard_tab(pid: u32, state: State<'_, MemoryState>) -> Result<(), String> {
  let bridge = state.bridge.clone();
  bridge.discard(pid).await
}

/// 请求浏览器扩展休眠某浏览器实例（按主进程 pid）的全部 tab，返回休眠的进程数。
#[tauri::command]
pub async fn discard_all_tabs(pid: u32, state: State<'_, MemoryState>) -> Result<u32, String> {
  let bridge = state.bridge.clone();
  bridge.discard_all(pid).await
}

/// 向指定进程发信号：force = false 发 SIGTERM，force = true 发 SIGKILL。
#[tauri::command]
pub fn kill_process(pid: u32, force: bool) -> Result<(), String> {
  let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
  // SAFETY: kill(2) 只接受 pid 与信号编号，无内存安全问题；失败通过 errno 上报。
  let ret = unsafe { libc::kill(pid as libc::pid_t, signal) };
  if ret == 0 {
    Ok(())
  } else {
    Err(std::io::Error::last_os_error().to_string())
  }
}
