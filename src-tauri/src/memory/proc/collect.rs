//! 枚举当前用户的进程并采集基础指标。
//!
//! 内存口径统一为 `phys_footprint`（活动监视器「内存」列同款），
//! 实测对当前用户的全部进程零失败。

use libproc::bsd_info::BSDInfo;
use libproc::pid_rusage::{pidrusage, RUsageInfoV2};
use libproc::proc_pid::{pidinfo, pidpath};
use libproc::processes::{pids_by_type, ProcFilter};

use crate::memory::proc::tree::FlatProc;

#[derive(Debug, Clone)]
pub struct RawProc {
    pub pid: u32,
    pub ppid: u32,
    pub footprint_bytes: u64,
    /// 进程启动时刻，unix 毫秒
    pub started_at_ms: u64,
    /// 可执行文件绝对路径，取不到时为空串
    pub exe_path: String,
}

impl RawProc {
    pub fn to_flat(&self) -> FlatProc {
        FlatProc {
            pid: self.pid,
            ppid: self.ppid,
            footprint_bytes: self.footprint_bytes,
        }
    }
}

/// 枚举当前用户的全部进程。单个进程取信息失败就跳过它，不影响其余。
pub fn collect_current_user() -> Vec<RawProc> {
    let uid = unsafe { libc::getuid() };
    let pids = match pids_by_type(ProcFilter::ByUID { uid }) {
        Ok(p) => p,
        Err(e) => {
            log::error!("枚举进程失败: {e}");
            return Vec::new();
        }
    };

    let mut out = Vec::with_capacity(pids.len());
    for pid in pids {
        // 进程可能在枚举后、取信息前退出，失败直接跳过
        let Ok(info) = pidinfo::<BSDInfo>(pid as i32, 0) else {
            continue;
        };
        let Ok(usage) = pidrusage::<RUsageInfoV2>(pid as i32) else {
            continue;
        };

        out.push(RawProc {
            pid,
            ppid: info.pbi_ppid,
            footprint_bytes: usage.ri_phys_footprint,
            started_at_ms: info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000,
            exe_path: pidpath(pid as i32).unwrap_or_default(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 冒烟测试：依赖真实系统状态，手动运行
    /// `cargo test --lib collect -- --ignored --nocapture`
    #[test]
    #[ignore = "依赖真实系统状态"]
    fn 能采集到当前进程自身() {
        let procs = collect_current_user();
        assert!(procs.len() > 10, "应能枚举到多个进程");

        let me = std::process::id();
        let found = procs.iter().find(|p| p.pid == me).expect("应包含测试进程自身");
        assert!(found.footprint_bytes > 0);
        assert!(found.started_at_ms > 1_600_000_000_000, "启动时间应是合理的 unix 毫秒");
        assert!(!found.exe_path.is_empty());

        println!("采集到 {} 个进程", procs.len());
    }
}
