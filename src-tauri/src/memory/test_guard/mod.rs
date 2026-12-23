//! 测试守护：Claude Code 会话启动的 jest / gradle test 用了超过 3 个 worker 时，
//! 给该会话发消息要求用 maxWorkers=2 重跑；半分钟后原进程还在就直接杀掉。
//! 若此时机器上其它测试的 worker 已超过 8 个，消息里要求推迟 5 分钟再启动。
//!
//! 常驻后台线程轮询，独立于内存卡片是否显示；操作历史保存在内存里供卡片展示。

pub mod cmux;
pub mod detect;
pub mod flagship;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::memory::proc::cmdline::{read_ps_entries, PsEntry};
use crate::memory::proc::cwd::read_cwds;
use detect::{ancestors, detect_runs, gradle_pids_needing_cwd, TestRun, TestTool};

/// worker 数超过它即干预
pub const MAX_WORKERS: usize = 3;
/// 要求 agent 改用的 worker 数
pub const SUGGESTED_WORKERS: usize = 2;
/// 其它测试的 worker 总数超过它，要求 agent 推迟启动
pub const BUSY_TOTAL_WORKERS: usize = 8;
pub const POSTPONE_MINUTES: u64 = 5;
/// 发消息后原进程还活着多久就杀掉
pub const KILL_AFTER: Duration = Duration::from_secs(30);
/// SIGTERM 之后还活着多久补 SIGKILL
const FORCE_KILL_AFTER: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_secs(3);
const HISTORY_CAP: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GuardAction {
    /// 已通知 agent 重启
    Notified,
    /// agent 自己在期限内停掉了原进程
    Stopped,
    /// 期限已过，强制终止
    Killed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardEvent {
    /// 同一次干预的多条事件共享 id
    pub incident_id: u64,
    pub at: u64,
    pub action: GuardAction,
    pub tool: TestTool,
    /// Claude Code 会话的工作目录
    pub session_cwd: Option<String>,
    pub session_pid: u32,
    pub test_pid: u32,
    pub workers: usize,
    /// 干预时其它测试正在用的 worker 总数
    pub other_workers: usize,
    /// 是否要求推迟 5 分钟启动
    pub postponed: bool,
    /// 消息送达的渠道，如 `flagship 项目/成员`、`cmux term_xxx`；送达失败时为 None，原因见 detail
    pub delivered_via: Option<String>,
    pub detail: Option<String>,
}

struct Tracked {
    notified_at: Instant,
    term_sent_at: Option<Instant>,
    /// 首次发现时的 worker 与归属信息，用于后续事件
    template: GuardEvent,
}

#[derive(Default)]
struct Inner {
    next_incident: u64,
    tracked: HashMap<u32, Tracked>,
    /// 新的在前
    history: Vec<GuardEvent>,
}

pub struct TestGuard {
    inner: Mutex<Inner>,
    /// 设置里的开关；关闭时不检测、不通知、不终止
    enabled: AtomicBool,
}

impl Default for TestGuard {
    fn default() -> Self {
        Self {
            inner: Mutex::default(),
            enabled: AtomicBool::new(true),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardStatus {
    /// 正在等待重启（已通知、尚未结束）的干预数
    pub active: usize,
    pub history: Vec<GuardEvent>,
}

impl TestGuard {
    pub fn set_enabled(&self, enabled: bool) {
        let was = self.enabled.swap(enabled, Ordering::Relaxed);
        if was && !enabled {
            // 关闭时放弃所有待终止的跟踪，已通知的测试不再被杀
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.tracked.clear();
        }
        if was != enabled {
            log::info!("测试守护已{}", if enabled { "开启" } else { "关闭" });
        }
    }

    pub fn status(&self) -> GuardStatus {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        GuardStatus {
            active: inner.tracked.len(),
            history: inner.history.clone(),
        }
    }

    fn push(inner: &mut Inner, event: GuardEvent) {
        log::info!(
            "测试守护 {:?}: {:?} pid={} workers={} 会话目录={:?} detail={:?}",
            event.action,
            event.tool,
            event.test_pid,
            event.workers,
            event.session_cwd,
            event.detail
        );
        inner.history.insert(0, event);
        inner.history.truncate(HISTORY_CAP);
    }

    /// 一轮检查。
    pub fn tick(&self) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let entries = read_ps_entries();
        if entries.is_empty() {
            return;
        }
        let cwds = read_cwds(&gradle_pids_needing_cwd(&entries));
        let runs = detect_runs(&entries, &cwds);
        let total_workers: usize = runs.iter().map(|r| r.worker_pids.len()).sum();

        let (killed, candidates): (Vec<GuardEvent>, Vec<&TestRun>) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let killed = self.follow_up(&mut inner, &entries, &runs);
            let candidates = runs
                .iter()
                .filter(|r| {
                    r.session_pid.is_some()
                        && r.worker_pids.len() > MAX_WORKERS
                        && !inner.tracked.contains_key(&r.owner_pid)
                })
                .collect();
            (killed, candidates)
        };

        // 发消息要跑好几次 cmux / flagship，放在锁外，免得卡住前端的 status 查询
        for mut event in killed {
            let other_workers = total_workers.saturating_sub(event.workers);
            let message = build_killed_message(&event, other_workers > BUSY_TOTAL_WORKERS, other_workers);
            let chain = ancestors(&entries, event.session_pid);
            let key = format!("test-guard-{}-killed", event.test_pid);
            let result = match deliver(event.test_pid, &chain, &key, &message) {
                Ok(via) => format!("已告知 agent（经 {via}）"),
                Err(e) => format!("终止通知未送达: {e}"),
            };
            event.detail = Some(match event.detail.take() {
                Some(d) => format!("{d}；{result}"),
                None => result,
            });
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            Self::push(&mut inner, event);
        }

        for run in candidates {
            let other_workers = total_workers - run.worker_pids.len();
            let mut event = notify(run, other_workers, &entries);
            let notified_at = Instant::now();
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.next_incident += 1;
            event.incident_id = inner.next_incident;
            inner.tracked.insert(
                run.owner_pid,
                Tracked {
                    notified_at,
                    term_sent_at: None,
                    template: event.clone(),
                },
            );
            Self::push(&mut inner, event);
        }
    }

    /// 处理已通知的测试：结束了就记一笔，超时就杀。
    /// 返回本轮杀掉的 Killed 事件，由调用方在锁外通知 agent 后再记入历史。
    fn follow_up(
        &self,
        inner: &mut Inner,
        entries: &HashMap<u32, PsEntry>,
        runs: &[TestRun],
    ) -> Vec<GuardEvent> {
        let mut killed = Vec::new();
        let pids: Vec<u32> = inner.tracked.keys().copied().collect();
        for pid in pids {
            let alive = entries.contains_key(&pid);
            let Some(t) = inner.tracked.get_mut(&pid) else { continue };
            if !alive {
                let killed = t.term_sent_at.is_some();
                let mut event = t.template.clone();
                inner.tracked.remove(&pid);
                if !killed {
                    event.action = GuardAction::Stopped;
                    event.at = now_ms();
                    event.detail = Some("agent 已自行停止原测试进程".to_string());
                    Self::push(inner, event);
                }
                continue;
            }
            match t.term_sent_at {
                None if t.notified_at.elapsed() >= KILL_AFTER => {
                    // 杀 owner 及当前仍属于它的 worker；gradle 的 executor 挂在 daemon 下，
                    // 只杀客户端的话 daemon 也会取消构建，一并杀掉是为了立刻释放内存
                    let mut victims = vec![pid];
                    if let Some(run) = runs.iter().find(|r| r.owner_pid == pid) {
                        victims.extend(&run.worker_pids);
                    }
                    let failures = signal_all(&victims, libc::SIGTERM);
                    t.term_sent_at = Some(Instant::now());
                    let mut event = t.template.clone();
                    event.action = GuardAction::Killed;
                    event.at = now_ms();
                    event.detail = Some(if failures.is_empty() {
                        format!("{}s 内未重启，已终止 {} 个进程", KILL_AFTER.as_secs(), victims.len())
                    } else {
                        format!("终止失败: {}", failures.join("; "))
                    });
                    killed.push(event);
                }
                Some(sent) if sent.elapsed() >= FORCE_KILL_AFTER => {
                    signal_all(&[pid], libc::SIGKILL);
                }
                _ => {}
            }
        }
        killed
    }
}

/// 给会话发消息，返回待编号（incident_id 为 0）的 Notified 事件
fn notify(run: &TestRun, other_workers: usize, entries: &HashMap<u32, PsEntry>) -> GuardEvent {
    let session_pid = run.session_pid.unwrap_or(run.owner_pid);
    let postponed = other_workers > BUSY_TOTAL_WORKERS;
    let message = build_message(run, other_workers, postponed);
    let chain = ancestors(entries, session_pid);
    let key = format!("test-guard-{}", run.owner_pid);
    let (delivered_via, detail) = match deliver(run.owner_pid, &chain, &key, &message) {
        Ok(via) => (Some(via), None),
        Err(e) => (None, Some(format!("消息未送达: {e}"))),
    };
    GuardEvent {
        incident_id: 0,
        at: now_ms(),
        action: GuardAction::Notified,
        tool: run.tool,
        session_cwd: read_cwds(&[session_pid])
            .remove(&session_pid)
            .map(|p: PathBuf| p.to_string_lossy().into_owned()),
        session_pid,
        test_pid: run.owner_pid,
        workers: run.worker_pids.len(),
        other_workers,
        postponed,
        delivered_via,
        detail,
    }
}

/// Flagship 启动的会话走 `flagship send`，其余走 cmux。返回送达渠道描述。
/// `key` 供 Flagship 去重：同一 key 的消息还没送达时不重复排队。
fn deliver(test_pid: u32, chain: &[u32], key: &str, message: &str) -> Result<String, String> {
    let session_pid = chain.first().copied().unwrap_or(test_pid);
    if let Some((cli, session)) = flagship::lookup(chain) {
        return flagship::send(&cli, session_pid, key, message).map(|()| session.label());
    }
    cmux::send_to_session(chain, message).map(|term| format!("cmux {term}"))
}

/// 消息开头：说明来源与原因，避免 agent 把它当成无关噪音或可疑指令而忽略
fn message_preamble() -> String {
    format!(
        "【内存守护：用户配置的自动监控，请务必处理】这台机器上同时跑着多个 Claude Code 会话，\
         jest / gradle test 的每个 worker 都是独立进程，各占数百 MB 到数 GB 内存；\
         worker 一多就会耗尽内存，系统大量换页，所有会话和用户自己的应用都会一起卡死。\
         因此用户规定每次测试最多 {MAX_WORKERS} 个 worker，超出的会被要求重启、到期未重启的会被终止。"
    )
}

fn tool_name_and_flag(tool: TestTool) -> (&'static str, String) {
    match tool {
        TestTool::Jest => ("jest", format!("--maxWorkers={SUGGESTED_WORKERS}")),
        TestTool::Gradle => ("gradle test", format!("--max-workers={SUGGESTED_WORKERS}")),
    }
}

fn postpone_note(other_workers: usize) -> String {
    format!(
        "当前机器上其它测试已占用 {other_workers} 个 worker（超过 {BUSY_TOTAL_WORKERS} 个），\
         请先等待 {POSTPONE_MINUTES} 分钟再重新启动，避免叠加。"
    )
}

pub fn build_message(run: &TestRun, other_workers: usize, postponed: bool) -> String {
    let (name, flag) = tool_name_and_flag(run.tool);
    let mut msg = format!(
        "{}你启动的 {name}（pid {}）正在使用 {} 个 worker，超过上限。\
         请停止它，改用 {flag} 重新运行。原进程 {} 秒后若仍在运行将被强制终止。",
        message_preamble(),
        run.owner_pid,
        run.worker_pids.len(),
        KILL_AFTER.as_secs(),
    );
    if postponed {
        msg.push_str(&postpone_note(other_workers));
    }
    msg
}

/// 杀掉之后的通知：讲清楚测试是被守护终止的，不是测试或代码本身出了问题
pub fn build_killed_message(event: &GuardEvent, postponed: bool, other_workers: usize) -> String {
    let (name, flag) = tool_name_and_flag(event.tool);
    let mut msg = format!(
        "{}你启动的 {name}（pid {}，{} 个 worker）在收到通知 {} 秒后仍在运行，已被内存守护强制终止。\
         命令因此异常退出（如退出码 143 / 137）是守护造成的，不是测试失败或代码问题，不要据此排查或修改代码。\
         如仍需要测试结果，请改用 {flag} 重新运行。",
        message_preamble(),
        event.test_pid,
        event.workers,
        KILL_AFTER.as_secs(),
    );
    if postponed {
        msg.push_str(&postpone_note(other_workers));
    }
    msg
}

/// 向一组进程发信号，返回失败描述（已退出的进程不算失败）
fn signal_all(pids: &[u32], signal: libc::c_int) -> Vec<String> {
    let unique: HashSet<u32> = pids.iter().copied().collect();
    let mut failures = Vec::new();
    for pid in unique {
        // SAFETY: kill(2) 只接受 pid 与信号编号，无内存安全问题；失败通过 errno 上报。
        let ret = unsafe { libc::kill(pid as libc::pid_t, signal) };
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ESRCH) {
                failures.push(format!("pid {pid}: {err}"));
            }
        }
    }
    failures
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 启动常驻轮询线程
pub fn spawn(guard: Arc<TestGuard>) {
    let spawned = std::thread::Builder::new()
        .name("test-guard".into())
        .spawn(move || loop {
            guard.tick();
            std::thread::sleep(POLL_INTERVAL);
        });
    if let Err(e) = spawned {
        log::error!("启动测试守护线程失败: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(tool: TestTool, workers: usize) -> TestRun {
        TestRun {
            tool,
            owner_pid: 42,
            worker_pids: (100..100 + workers as u32).collect(),
            session_pid: Some(7),
        }
    }

    #[test]
    fn 关闭守护会放弃待终止的跟踪() {
        let guard = TestGuard::default();
        let event = GuardEvent {
            incident_id: 1,
            at: 0,
            action: GuardAction::Notified,
            tool: TestTool::Jest,
            session_cwd: None,
            session_pid: 7,
            test_pid: 42,
            workers: 6,
            other_workers: 0,
            postponed: false,
            delivered_via: None,
            detail: None,
        };
        guard.inner.lock().unwrap().tracked.insert(
            42,
            Tracked { notified_at: Instant::now(), term_sent_at: None, template: event },
        );
        assert_eq!(guard.status().active, 1);
        guard.set_enabled(false);
        assert_eq!(guard.status().active, 0);
        // 关闭后 tick 直接返回，不读进程表
        guard.tick();
        assert_eq!(guard.status().history.len(), 0);
    }

    #[test]
    fn 消息开头说明来源与原因() {
        let msg = build_message(&run(TestTool::Jest, 6), 0, false);
        assert!(msg.starts_with("【内存守护：用户配置的自动监控"));
        assert!(msg.contains("耗尽内存"));
    }

    #[test]
    fn 终止通知说明是守护所为并要求重跑() {
        let event = GuardEvent {
            incident_id: 1,
            at: 0,
            action: GuardAction::Killed,
            tool: TestTool::Gradle,
            session_cwd: None,
            session_pid: 7,
            test_pid: 42,
            workers: 6,
            other_workers: 0,
            postponed: false,
            delivered_via: None,
            detail: None,
        };
        let msg = build_killed_message(&event, false, 0);
        assert!(msg.contains("gradle test（pid 42，6 个 worker）"));
        assert!(msg.contains("已被内存守护强制终止"));
        assert!(msg.contains("不是测试失败"));
        assert!(msg.contains("--max-workers=2"));
        assert!(!msg.contains("等待 5 分钟"));
        assert!(build_killed_message(&event, true, 10).contains("等待 5 分钟"));
    }

    #[test]
    fn jest_消息要求_max_workers_2() {
        let msg = build_message(&run(TestTool::Jest, 6), 0, false);
        assert!(msg.contains("jest（pid 42）正在使用 6 个 worker"));
        assert!(msg.contains("--maxWorkers=2"));
        assert!(!msg.contains("等待 5 分钟"));
    }

    #[test]
    fn gradle_消息用_max_workers_参数并可要求推迟() {
        let msg = build_message(&run(TestTool::Gradle, 4), 9, true);
        assert!(msg.contains("--max-workers=2"));
        assert!(msg.contains("其它测试已占用 9 个 worker"));
        assert!(msg.contains("等待 5 分钟"));
    }

    /// 端到端：手动在某个 Claude Code 会话里启动 worker 超过 3 个的 jest 后运行
    /// `cargo test --lib test_guard::tests::真实轮询 -- --ignored --nocapture`
    #[test]
    #[ignore = "依赖真实系统状态"]
    fn 真实轮询() {
        let guard = TestGuard::default();
        let until = Instant::now() + Duration::from_secs(90);
        while Instant::now() < until {
            guard.tick();
            std::thread::sleep(POLL_INTERVAL);
        }
        for e in guard.status().history.iter().rev() {
            println!("{}", serde_json::to_string(e).unwrap_or_default());
        }
    }
}
