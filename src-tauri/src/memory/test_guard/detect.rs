//! 从 ps 全量表里识别正在运行的 jest / gradle test，以及它们各用了几个 worker、
//! 归属哪个 Claude Code 会话。纯函数，不做系统调用（cwd 由调用方传入）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::memory::proc::cmdline::PsEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TestTool {
    Jest,
    Gradle,
}

/// 一次正在运行的测试。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRun {
    pub tool: TestTool,
    /// Claude 的 Bash 调用在等的那个进程：jest 主进程 / gradle 客户端进程。
    /// gradle 的 executor 若匹配不到客户端，则记为它们的 daemon。
    pub owner_pid: u32,
    pub worker_pids: Vec<u32>,
    /// owner 祖先链上最近的 claude 进程；None = 不是 Claude Code 启动的
    pub session_pid: Option<u32>,
}

/// 祖先链最多向上走的层数，防御 ppid 成环之类的异常数据
const MAX_ANCESTOR_DEPTH: usize = 64;

pub fn is_jest_worker(cmd: &str) -> bool {
    // jest 29: jest-worker/build/workers/processChild.js；jest 30: jest-worker/build/processChild.js
    cmd.contains("jest-worker") && cmd.contains("processChild")
}

pub fn is_gradle_test_executor(cmd: &str) -> bool {
    cmd.contains("Gradle Test Executor")
}

pub fn is_gradle_client(cmd: &str) -> bool {
    !cmd.contains("GradleDaemon")
        && (cmd.contains("org.gradle.wrapper.GradleWrapperMain")
            || cmd.contains("org.gradle.launcher.GradleMain"))
}

/// argv[0] 的 basename 是 `claude`，或可执行文件位于 claude 的版本目录下
pub fn is_claude_process(cmd: &str) -> bool {
    let argv0 = cmd.split_whitespace().next().unwrap_or("");
    let base = argv0.rsplit('/').next().unwrap_or(argv0);
    base == "claude" || argv0.contains("/claude/versions/")
}

/// pid 自身及其祖先链（自身在前）
pub fn ancestors(entries: &HashMap<u32, PsEntry>, pid: u32) -> Vec<u32> {
    let mut chain = vec![pid];
    let mut cur = pid;
    for _ in 0..MAX_ANCESTOR_DEPTH {
        let Some(e) = entries.get(&cur) else { break };
        if e.ppid == 0 || e.ppid == cur || chain.contains(&e.ppid) {
            break;
        }
        chain.push(e.ppid);
        cur = e.ppid;
    }
    chain
}

/// 祖先链上最近的 claude 进程（不含 pid 自身）
pub fn find_claude_session(entries: &HashMap<u32, PsEntry>, pid: u32) -> Option<u32> {
    ancestors(entries, pid)
        .into_iter()
        .skip(1)
        .find(|p| entries.get(p).is_some_and(|e| is_claude_process(&e.cmdline)))
}

/// 需要 cwd 才能把 gradle executor 归到客户端的那些进程
pub fn gradle_pids_needing_cwd(entries: &HashMap<u32, PsEntry>) -> Vec<u32> {
    if !entries.values().any(|e| is_gradle_test_executor(&e.cmdline)) {
        return Vec::new();
    }
    entries
        .iter()
        .filter(|(_, e)| is_gradle_test_executor(&e.cmdline) || is_gradle_client(&e.cmdline))
        .map(|(&pid, _)| pid)
        .collect()
}

pub fn detect_runs(entries: &HashMap<u32, PsEntry>, cwds: &HashMap<u32, PathBuf>) -> Vec<TestRun> {
    let mut runs = detect_jest(entries);
    runs.extend(detect_gradle(entries, cwds));
    for run in &mut runs {
        run.session_pid = find_claude_session(entries, run.owner_pid);
    }
    runs.sort_by_key(|r| r.owner_pid);
    runs
}

fn detect_jest(entries: &HashMap<u32, PsEntry>) -> Vec<TestRun> {
    let mut by_owner: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, e) in entries {
        if is_jest_worker(&e.cmdline) {
            by_owner.entry(e.ppid).or_default().push(pid);
        }
    }
    by_owner
        .into_iter()
        .map(|(owner_pid, mut worker_pids)| {
            worker_pids.sort_unstable();
            TestRun {
                tool: TestTool::Jest,
                owner_pid,
                worker_pids,
                session_pid: None,
            }
        })
        .collect()
}

/// gradle 的 test executor 是 daemon 的子进程，跟 Claude 会话下的客户端进程之间
/// 没有父子关系。一个 daemon 同时只服务一次构建，executor 的 cwd 是所测模块的
/// 目录，客户端的 cwd 是执行 gradlew 的目录，按目录包含关系把两者配上对。
fn detect_gradle(entries: &HashMap<u32, PsEntry>, cwds: &HashMap<u32, PathBuf>) -> Vec<TestRun> {
    let executors: Vec<u32> = entries
        .iter()
        .filter(|(_, e)| is_gradle_test_executor(&e.cmdline))
        .map(|(&pid, _)| pid)
        .collect();
    if executors.is_empty() {
        return Vec::new();
    }
    let clients: Vec<u32> = entries
        .iter()
        .filter(|(_, e)| is_gradle_client(&e.cmdline))
        .map(|(&pid, _)| pid)
        .collect();

    let mut by_owner: HashMap<u32, Vec<u32>> = HashMap::new();
    for exec in executors {
        let owner = match_client(exec, &clients, cwds)
            .unwrap_or_else(|| entries.get(&exec).map(|e| e.ppid).unwrap_or(exec));
        by_owner.entry(owner).or_default().push(exec);
    }
    by_owner
        .into_iter()
        .map(|(owner_pid, mut worker_pids)| {
            worker_pids.sort_unstable();
            TestRun {
                tool: TestTool::Gradle,
                owner_pid,
                worker_pids,
                session_pid: None,
            }
        })
        .collect()
}

fn match_client(exec: u32, clients: &[u32], cwds: &HashMap<u32, PathBuf>) -> Option<u32> {
    if clients.len() == 1 && cwds.get(&exec).is_none() {
        return Some(clients[0]);
    }
    let exec_cwd = cwds.get(&exec)?;
    clients
        .iter()
        .filter_map(|&c| {
            let client_cwd = cwds.get(&c)?;
            related_dirs(exec_cwd, client_cwd).then(|| (c, client_cwd.components().count()))
        })
        // 嵌套项目时取目录最深（最具体）的客户端
        .max_by_key(|&(_, depth)| depth)
        .map(|(c, _)| c)
        .or_else(|| (clients.len() == 1).then(|| clients[0]))
}

fn related_dirs(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(rows: &[(u32, u32, &str)]) -> HashMap<u32, PsEntry> {
        rows.iter()
            .map(|&(pid, ppid, cmd)| {
                (
                    pid,
                    PsEntry {
                        ppid,
                        cmdline: cmd.to_string(),
                    },
                )
            })
            .collect()
    }

    const WORKER: &str = "/usr/local/bin/node /p/node_modules/jest-worker/build/workers/processChild.js";

    #[test]
    fn 识别_claude_启动的_jest_及其_worker_数() {
        let e = entries(&[
            (100, 1, "-zsh"),
            (200, 100, "claude --dangerously-skip-permissions"),
            (300, 200, "/bin/zsh -c source snapshot.sh && yarn test"),
            (400, 300, "node /p/node_modules/.bin/jest"),
            (401, 400, WORKER),
            (402, 400, WORKER),
            (403, 400, WORKER),
            (404, 400, WORKER),
        ]);
        let runs = detect_runs(&e, &HashMap::new());
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].tool, TestTool::Jest);
        assert_eq!(runs[0].owner_pid, 400);
        assert_eq!(runs[0].worker_pids, vec![401, 402, 403, 404]);
        assert_eq!(runs[0].session_pid, Some(200));
    }

    #[test]
    fn 不是_claude_启动的测试没有会话() {
        let e = entries(&[(400, 1, "node jest"), (401, 400, WORKER)]);
        let runs = detect_runs(&e, &HashMap::new());
        assert_eq!(runs[0].session_pid, None);
    }

    #[test]
    fn claude_版本目录下的可执行文件也算_claude() {
        assert!(is_claude_process("/Users/k/.local/share/claude/versions/2.1.353 --resume x"));
        assert!(is_claude_process("claude bg-spare --bg-spare /tmp/a.sock"));
        assert!(!is_claude_process("node /x/claude-mermaid"));
    }

    #[test]
    fn gradle_executor_按_cwd_归到对应的客户端() {
        let e = entries(&[
            (200, 1, "claude"),
            (300, 200, "java -cp gradle-wrapper.jar org.gradle.wrapper.GradleWrapperMain test"),
            (210, 1, "claude"),
            (310, 210, "java -cp gradle-wrapper.jar org.gradle.wrapper.GradleWrapperMain build"),
            (500, 1, "java ... org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.6.1"),
            (501, 500, "java ... worker.org.gradle.process.internal.worker.GradleWorkerMain 'Gradle Test Executor 1'"),
            (502, 500, "java ... GradleWorkerMain 'Gradle Test Executor 2'"),
            (600, 1, "java ... org.gradle.launcher.daemon.bootstrap.GradleDaemon 9.6.1"),
            (601, 600, "java ... GradleWorkerMain 'Gradle Test Executor 3'"),
        ]);
        let cwds: HashMap<u32, PathBuf> = [
            (300, "/w/a"),
            (310, "/w/b"),
            (501, "/w/a/backend"),
            (502, "/w/a/core"),
            (601, "/w/b"),
        ]
        .into_iter()
        .map(|(p, d)| (p, PathBuf::from(d)))
        .collect();

        let mut pids = gradle_pids_needing_cwd(&e);
        pids.sort_unstable();
        assert_eq!(pids, vec![300, 310, 501, 502, 601]);

        let runs = detect_runs(&e, &cwds);
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[0].owner_pid, runs[0].worker_pids.clone()), (300, vec![501, 502]));
        assert_eq!(runs[0].session_pid, Some(200));
        assert_eq!((runs[1].owner_pid, runs[1].worker_pids.clone()), (310, vec![601]));
        assert_eq!(runs[1].session_pid, Some(210));
    }

    #[test]
    fn 匹配不到客户端的_executor_归到_daemon() {
        let e = entries(&[
            (500, 1, "java GradleDaemon"),
            (501, 500, "java 'Gradle Test Executor 1'"),
        ]);
        let runs = detect_runs(&e, &HashMap::new());
        assert_eq!(runs[0].owner_pid, 500);
        assert_eq!(runs[0].session_pid, None);
    }

    #[test]
    fn 没有_executor_时不需要取_cwd() {
        let e = entries(&[(300, 1, "java org.gradle.wrapper.GradleWrapperMain test")]);
        assert!(gradle_pids_needing_cwd(&e).is_empty());
    }
}
