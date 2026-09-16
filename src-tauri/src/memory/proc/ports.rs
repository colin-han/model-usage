//! 枚举进程监听的 TCP 端口。
//!
//! 注意：libproc 的 `ProcFDType` / `SocketInfoKind` / `TcpSIState`
//! 都没有实现 `PartialEq`，必须用 `matches!` 比较。

use libproc::bsd_info::BSDInfo;
use libproc::file_info::{pidfdinfo, ListFDs, ProcFDInfo, ProcFDType};
use libproc::net_info::{SocketFDInfo, SocketInfoKind, TcpSIState};
use libproc::proc_pid::{listpidinfo, pidinfo};

/// 返回该进程处于 LISTEN 状态的 TCP 端口，去重且升序。
pub fn listening_ports(pid: u32) -> Vec<u16> {
    let Ok(info) = pidinfo::<BSDInfo>(pid as i32, 0) else {
        return Vec::new();
    };
    let Ok(fds) = listpidinfo::<ListFDs>(pid as i32, info.pbi_nfiles as usize) else {
        return Vec::new();
    };

    let mut ports = Vec::new();
    for ProcFDInfo {
        proc_fd,
        proc_fdtype,
    } in fds
    {
        if !matches!(ProcFDType::from(proc_fdtype), ProcFDType::Socket) {
            continue;
        }
        let Ok(sock) = pidfdinfo::<SocketFDInfo>(pid as i32, proc_fd) else {
            continue;
        };
        if !matches!(SocketInfoKind::from(sock.psi.soi_kind), SocketInfoKind::Tcp) {
            continue;
        }

        // SAFETY: 上面已确认 soi_kind 是 Tcp，读取 pri_tcp 分支是合法的
        let tcp = unsafe { sock.psi.soi_proto.pri_tcp };
        if matches!(TcpSIState::from(tcp.tcpsi_state), TcpSIState::Listen) {
            // insi_lport 是网络字节序
            ports.push(u16::from_be(tcp.tcpsi_ini.insi_lport as u16));
        }
    }

    ports.sort_unstable();
    ports.dedup();
    ports
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "依赖真实系统状态"]
    fn 当前进程没有监听端口时返回空() {
        // 测试进程自身通常不监听端口，主要验证不 panic
        let ports = listening_ports(std::process::id());
        println!("测试进程监听端口: {ports:?}");
    }

    #[test]
    fn 不存在的_pid_返回空而非_panic() {
        assert!(listening_ports(999_999).is_empty());
    }
}
