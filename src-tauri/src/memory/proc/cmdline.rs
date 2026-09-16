//! 通过一次 `ps` 调用批量获取全部进程（不受 uid 过滤）的命令行与父进程 id。
//!
//! 多取的 `ppid=` 字段不需要任何额外系统调用，却能免费拿到全量父子关系，
//! 用于在快照阶段桥接被 uid 过滤挡住的父进程（见 snapshot.rs）。

use std::collections::HashMap;
use std::process::Command;

/// 一个 pid 在 ps 全量表里对应的父进程 id 与命令行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsEntry {
    pub ppid: u32,
    pub cmdline: String,
}

/// 跑一次 `ps -axww -o pid=,ppid=,args=`，覆盖全部用户的全部进程。
/// 任何失败都返回空 map——命令行与父子关系缺失只会让识别/桥接退化，
/// 不应让整轮采集失败。
pub fn read_ps_entries() -> HashMap<u32, PsEntry> {
    let output = match Command::new("ps")
        .args(["-axww", "-o", "pid=,ppid=,args="])
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            log::warn!("执行 ps 失败: {e}");
            return HashMap::new();
        }
    };
    parse_ps_output(&String::from_utf8_lossy(&output.stdout))
}

/// 每行形如 `    1     0 /sbin/launchd`：pid 右对齐补空格，单空格，
/// ppid 右对齐补空格，单空格，其后是完整命令行（可能含空格）。
pub fn parse_ps_output(text: &str) -> HashMap<u32, PsEntry> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let Some(sep1) = trimmed.find(' ') else {
            continue;
        };
        let Ok(pid) = trimmed[..sep1].parse::<u32>() else {
            continue;
        };

        let rest = trimmed[sep1 + 1..].trim_start();
        let Some(sep2) = rest.find(' ') else {
            continue;
        };
        let Ok(ppid) = rest[..sep2].parse::<u32>() else {
            continue;
        };

        let cmd = rest[sep2 + 1..].trim_end();
        if !cmd.is_empty() {
            map.insert(
                pid,
                PsEntry {
                    ppid,
                    cmdline: cmd.to_string(),
                },
            );
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析_ps_标准输出() {
        // pid、ppid 右对齐补空格，其后单空格，再其后是完整命令行
        let text = "    1     0 /sbin/launchd\n  524     1 /usr/libexec/logd\n";
        let map = parse_ps_output(text);
        assert_eq!(map[&1].cmdline, "/sbin/launchd");
        assert_eq!(map[&1].ppid, 0);
        assert_eq!(map[&524].cmdline, "/usr/libexec/logd");
        assert_eq!(map[&524].ppid, 1);
    }

    #[test]
    fn 命令行中的空格被完整保留() {
        let text = "  526     1 /usr/libexec/UserEventAgent (System)\n";
        let map = parse_ps_output(text);
        assert_eq!(map[&526].cmdline, "/usr/libexec/UserEventAgent (System)");
    }

    #[test]
    fn 含参数的长命令行() {
        let text = "12345     1 node /a/b/node_modules/.bin/vite dev --host --port 3000\n";
        let map = parse_ps_output(text);
        assert_eq!(
            map[&12345].cmdline,
            "node /a/b/node_modules/.bin/vite dev --host --port 3000"
        );
    }

    #[test]
    fn 跳过空行与格式异常的行() {
        let text = "\n  garbage line\n   7     1 /bin/sh\n\n";
        let map = parse_ps_output(text);
        assert_eq!(map.len(), 1);
        assert_eq!(map[&7].cmdline, "/bin/sh");
    }

    #[test]
    fn 空输入返回空_map() {
        assert!(parse_ps_output("").is_empty());
    }

    #[test]
    fn ppid_被正确解析() {
        let text = "37108 37107 -zsh\n37354 37108 claude\n";
        let map = parse_ps_output(text);
        assert_eq!(map[&37108].ppid, 37107);
        assert_eq!(map[&37354].ppid, 37108);
    }
}
