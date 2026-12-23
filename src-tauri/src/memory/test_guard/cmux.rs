//! 通过 cmux CLI 给运行在 cmux 终端里的 Claude Code 会话发消息。
//!
//! cmux 的终端记录里没有进程信息，要先 `terminal list` 拿全部终端 id，
//! 再逐个 `process show` 取终端里 shell 的 pid，与 claude 进程的祖先链比对。
//! 只在需要发消息时才走这一趟，平时的轮询不调用 cmux。

use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

const BUNDLED_CLI: &str = "/Applications/cmux.app/Contents/Resources/bin/cmux";

#[derive(Deserialize)]
struct TerminalRecord {
    id: String,
}

#[derive(Deserialize)]
struct ProcessRecord {
    pid: u32,
    #[serde(default)]
    children: Vec<u32>,
}

fn cli_path() -> Option<PathBuf> {
    std::env::var_os("CMUX_TUI_CLI")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| Some(PathBuf::from(BUNDLED_CLI)).filter(|p| p.exists()))
}

fn run_json(cli: &PathBuf, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cli)
        .arg("--json")
        .args(args)
        .output()
        .map_err(|e| format!("执行 cmux 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cmux {} 失败: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 找到承载 session 的 cmux 终端：终端进程（或它的直接子进程）出现在
/// session 自身及其祖先链上即命中。
fn find_terminal(cli: &PathBuf, session_chain: &[u32]) -> Result<String, String> {
    let list = run_json(cli, &["terminal", "list"])?;
    let terminals: Vec<TerminalRecord> =
        serde_json::from_str(&list).map_err(|e| format!("解析 cmux 终端列表失败: {e}"))?;
    for t in terminals {
        let Ok(text) = run_json(cli, &["terminal", &t.id, "process", "show"]) else {
            continue;
        };
        let Ok(proc) = serde_json::from_str::<ProcessRecord>(&text) else {
            continue;
        };
        let hit = session_chain.contains(&proc.pid)
            || proc.children.iter().any(|c| session_chain.contains(c));
        if hit {
            return Ok(t.id);
        }
    }
    Err("该会话不在任何 cmux 终端里".to_string())
}

/// 把 message 作为一条用户消息发给 session 所在的 cmux 终端。
/// 返回终端 id；agent 正忙时 Claude Code 会把它排进队列，等当前工具调用返回后读到。
pub fn send_to_session(session_chain: &[u32], message: &str) -> Result<String, String> {
    let cli = cli_path().ok_or("未找到 cmux CLI")?;
    let term = find_terminal(&cli, session_chain)?;
    run_json(
        &cli,
        &["terminal", &term, "send", "--text", message, "--wait", "none"],
    )?;
    Ok(term)
}
