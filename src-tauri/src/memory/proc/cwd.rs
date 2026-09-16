//! 通过一次 `lsof` 调用批量获取指定进程的工作目录。
//!
//! 为什么不用 libproc：`libproc::proc_pid::pidcwd` 在 macOS 下直接返回
//! `Err("pidcwd is not implemented for macos")`（其实现依赖 /proc）。
//! crate 里虽有 `PidInfoFlavor::VNodePathInfo`，却没有对应的
//! `proc_vnodepathinfo` 结构体绑定，手写 repr(C) 布局风险过高。

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

/// 只对确实需要 cwd 的进程调用（见 `Runtime::needs_cwd`）——
/// lsof 是整条采集流水线最贵的一步。
pub fn read_cwds(pids: &[u32]) -> HashMap<u32, PathBuf> {
    if pids.is_empty() {
        return HashMap::new();
    }
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");

    let output = match Command::new("lsof")
        .args(["-a", "-d", "cwd", "-Fn", "-p", &list])
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            log::warn!("执行 lsof 失败: {e}");
            return HashMap::new();
        }
    };
    parse_lsof_output(&String::from_utf8_lossy(&output.stdout))
}

/// lsof -Fn 的输出是「字段行」序列：`p<pid>` 开启一个进程块，
/// 其后的 `n<路径>` 属于该进程。
pub fn parse_lsof_output(text: &str) -> HashMap<u32, PathBuf> {
    let mut map = HashMap::new();
    let mut current: Option<u32> = None;

    for line in text.lines() {
        let mut chars = line.chars();
        match chars.next() {
            Some('p') => {
                current = chars.as_str().parse::<u32>().ok();
            }
            Some('n') => {
                if let Some(pid) = current {
                    let path = chars.as_str();
                    if !path.is_empty() {
                        map.insert(pid, PathBuf::from(path));
                    }
                }
            }
            _ => {}
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析_lsof_三行一组的输出() {
        let text = "p51209\nfcwd\nn/Users/k/projects/web\n";
        let map = parse_lsof_output(text);
        assert_eq!(map[&51209], PathBuf::from("/Users/k/projects/web"));
    }

    #[test]
    fn 解析多个进程() {
        let text = "p100\nfcwd\nn/a/b\np200\nfcwd\nn/c/d\n";
        let map = parse_lsof_output(text);
        assert_eq!(map.len(), 2);
        assert_eq!(map[&100], PathBuf::from("/a/b"));
        assert_eq!(map[&200], PathBuf::from("/c/d"));
    }

    #[test]
    fn 根目录也被记录() {
        let text = "p300\nfcwd\nn/\n";
        let map = parse_lsof_output(text);
        assert_eq!(map[&300], PathBuf::from("/"));
    }

    #[test]
    fn 路径含空格被完整保留() {
        let text = "p400\nfcwd\nn/Users/k/My Projects/app\n";
        let map = parse_lsof_output(text);
        assert_eq!(map[&400], PathBuf::from("/Users/k/My Projects/app"));
    }

    #[test]
    fn 有_p_行但没有_n_行时跳过() {
        let text = "p500\nfcwd\np600\nfcwd\nn/x\n";
        let map = parse_lsof_output(text);
        assert_eq!(map.len(), 1);
        assert_eq!(map[&600], PathBuf::from("/x"));
    }

    #[test]
    fn 空输入返回空_map() {
        assert!(parse_lsof_output("").is_empty());
    }

    #[test]
    fn 空_pid_列表不执行命令() {
        assert!(read_cwds(&[]).is_empty());
    }
}
