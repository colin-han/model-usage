//! 通过 Flagship CLI 给 Flagship 启动的 Claude Code 会话发消息。
//!
//! Flagship 的会话是 `claude --bg` 后台会话，不在任何 cmux 终端里，
//! 只能经 `flagship send` 投递。`flagship sessions --json` 里每个会话的 pid
//! 就是测试进程祖先链上最近的那个 claude 进程。

use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

/// 首次使用时用户需要在 Flagship 里允许这个来源
const SOURCE_NAME: &str = "内存守护";

#[derive(Debug, Clone, Deserialize)]
pub struct FlagshipSession {
    pub project: String,
    pub name: String,
    pub pid: Option<u32>,
}

impl FlagshipSession {
    pub fn label(&self) -> String {
        format!("flagship {}/{}", self.project, self.name)
    }
}

fn cli_path() -> Option<PathBuf> {
    // GUI 应用的 PATH 很短，不能指望 `which`，按已知安装位置逐个找
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    [
        home.join(".local/bin/flagship"),
        home.join("Applications/Flagship.app/Contents/Resources/bin/flagship"),
        PathBuf::from("/Applications/Flagship.app/Contents/Resources/bin/flagship"),
    ]
    .into_iter()
    .find(|p| p.exists())
}

pub fn parse_sessions(json: &str) -> Vec<FlagshipSession> {
    serde_json::from_str(json).unwrap_or_default()
}

/// session 祖先链（含自身）上有 Flagship 会话的 pid 即视为 Flagship 启动的
pub fn find_session<'a>(
    sessions: &'a [FlagshipSession],
    session_chain: &[u32],
) -> Option<&'a FlagshipSession> {
    session_chain
        .iter()
        .find_map(|pid| sessions.iter().find(|s| s.pid == Some(*pid)))
}

/// 不是 Flagship 启动的会话（或没装 / 没运行 Flagship）返回 None
pub fn lookup(session_chain: &[u32]) -> Option<(PathBuf, FlagshipSession)> {
    let cli = cli_path()?;
    let out = Command::new(&cli).args(["sessions", "--json"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let sessions = parse_sessions(&String::from_utf8_lossy(&out.stdout));
    let found = find_session(&sessions, session_chain)?.clone();
    Some((cli, found))
}

fn exit_reason(code: Option<i32>) -> &'static str {
    match code {
        Some(3) => "Flagship 找不到该会话",
        Some(4) => "Flagship 没在运行",
        Some(5) => "来源「内存守护」尚未在 Flagship 里获允许",
        Some(6) => "发得太频繁",
        Some(7) => "会话休眠或离线，没有送达",
        _ => "flagship send 失败",
    }
}

/// `key` 用于去重：同一测试进程的消息还没送达时不重复排队
pub fn send(cli: &PathBuf, session_pid: u32, key: &str, message: &str) -> Result<(), String> {
    let out = Command::new(cli)
        .args(["send", "--pid", &session_pid.to_string(), "--from", SOURCE_NAME])
        .args(["--key", key, "--expires", "2m", "--message", message])
        .output()
        .map_err(|e| format!("执行 flagship 失败: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!("{}: {}", exit_reason(out.status.code()), stderr.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"[
      {"project":"p","projectName":"P","name":"W-M-1","id":"W-2","role":"worker-2","status":"busy","pid":23716},
      {"project":"p","projectName":"P","name":"W-M-2","id":"W-3","role":"worker-2","status":"dormant","pid":null}
    ]"#;

    #[test]
    fn 按祖先链匹配_flagship_会话() {
        let sessions = parse_sessions(JSON);
        assert_eq!(sessions.len(), 2);
        let s = find_session(&sessions, &[23716, 23713, 1]).map(FlagshipSession::label);
        assert_eq!(s.as_deref(), Some("flagship p/W-M-1"));
        assert!(find_session(&sessions, &[999, 1]).is_none());
    }

    #[test]
    fn 解析失败返回空列表() {
        assert!(parse_sessions("not json").is_empty());
    }
}
