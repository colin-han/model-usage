//! 系统级内存指标。
//!
//! `mach2` crate 只导出了 `mach_host_self`，`host_statistics64` 与
//! `host_page_size` 需要自行声明。

use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_types::host_t;
use mach2::message::mach_msg_type_number_t;
use mach2::port::mach_port_t;
use mach2::traps::mach_task_self;
use mach2::vm_statistics::{vm_statistics64, vm_statistics64_data_t};
use serde::Serialize;
use std::ffi::CString;
use std::mem;

extern "C" {
    fn mach_host_self() -> host_t;
    fn host_statistics64(
        host_priv: host_t,
        flavor: i32,
        host_info_out: *mut i32,
        host_info_out_cnt: *mut mach_msg_type_number_t,
    ) -> i32;
    fn host_page_size(host: host_t, out_page_size: *mut u64) -> i32;
    /// `mach_host_self()` 每次调用都会给调用方 task 增加一个 host port 的
    /// send-right 引用计数，需要配对释放，否则常驻进程会缓慢泄漏。
    fn mach_port_deallocate(task: mach_port_t, name: mach_port_t) -> i32;
}

const HOST_VM_INFO64: i32 = 4;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MemoryPressure {
    Normal,
    Warn,
    Critical,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMemory {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub swap_used_bytes: u64,
    /// 当前交换文件总量。macOS 按需增减交换文件，总量会随占用动态变化
    pub swap_total_bytes: u64,
    pub pressure: MemoryPressure,
}

/// `vm.swapusage` 返回的 C 结构体
#[repr(C)]
#[derive(Default)]
struct XswUsage {
    xsu_total: u64,
    xsu_avail: u64,
    xsu_used: u64,
    xsu_pagesize: u32,
    xsu_encrypted: u32,
}

/// 读取一个定长的 sysctl 值
///
/// # Safety
/// 调用方必须保证 `T` 的布局与该 sysctl 名对应的内核结构体一致。
unsafe fn sysctl_value<T>(name: &str) -> Option<T> {
    let cname = CString::new(name).ok()?;
    let mut value: T = mem::zeroed();
    let mut size = mem::size_of::<T>();
    let rc = libc::sysctlbyname(
        cname.as_ptr(),
        &mut value as *mut T as *mut libc::c_void,
        &mut size,
        std::ptr::null_mut(),
        0,
    );
    if rc == 0 {
        Some(value)
    } else {
        None
    }
}

/// 已用内存 = (active + wired + compressor) × page_size，与活动监视器口径一致
fn read_used_bytes() -> u64 {
    unsafe {
        let host = mach_host_self();
        let result = read_used_bytes_via(host);
        // host_t 也是一个 mach port，每次 mach_host_self() 都会新增一个
        // send-right 引用，用完必须归还，否则常驻进程会缓慢泄漏。
        let rc = mach_port_deallocate(mach_task_self(), host as mach_port_t);
        if rc != KERN_SUCCESS {
            log::warn!("mach_port_deallocate 失败: {rc}");
        }
        result
    }
}

/// # Safety
/// `host` 必须是有效的 host port。
unsafe fn read_used_bytes_via(host: host_t) -> u64 {
    let mut page_size: u64 = 0;
    if host_page_size(host, &mut page_size) != KERN_SUCCESS || page_size == 0 {
        return 0;
    }

    let mut stats: vm_statistics64_data_t = mem::zeroed();
    let mut count =
        (mem::size_of::<vm_statistics64>() / mem::size_of::<i32>()) as mach_msg_type_number_t;
    let kr = host_statistics64(
        host,
        HOST_VM_INFO64,
        &mut stats as *mut _ as *mut i32,
        &mut count,
    );
    if kr != KERN_SUCCESS {
        log::warn!("host_statistics64 失败: {kr}");
        return 0;
    }

    (stats.active_count as u64 + stats.wire_count as u64 + stats.compressor_page_count as u64)
        * page_size
}

pub fn read_system_memory() -> SystemMemory {
    // SAFETY: 三个 sysctl 名与下列类型的布局一一对应
    let total_bytes = unsafe { sysctl_value::<u64>("hw.memsize") }.unwrap_or(0);
    let swap = unsafe { sysctl_value::<XswUsage>("vm.swapusage") }.unwrap_or_default();
    let level = unsafe { sysctl_value::<u32>("kern.memorystatus_vm_pressure_level") }.unwrap_or(1);

    SystemMemory {
        total_bytes,
        used_bytes: read_used_bytes(),
        swap_used_bytes: swap.xsu_used,
        swap_total_bytes: swap.xsu_total,
        pressure: match level {
            2 => MemoryPressure::Warn,
            4 => MemoryPressure::Critical,
            _ => MemoryPressure::Normal,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "依赖真实系统状态"]
    fn 读到的系统内存数值合理() {
        let m = read_system_memory();
        assert!(m.total_bytes > 1024 * 1024 * 1024, "总内存应大于 1GB");
        assert!(m.used_bytes > 0);
        assert!(m.used_bytes < m.total_bytes, "已用不应超过总量");
        assert!(m.swap_used_bytes <= m.swap_total_bytes, "swap 已用不应超过总量");

        println!(
            "总 {:.1} GB / 已用 {:.1} GB / swap {:.1} / {:.1} GB / 压力 {:?}",
            m.total_bytes as f64 / 1024.0_f64.powi(3),
            m.used_bytes as f64 / 1024.0_f64.powi(3),
            m.swap_used_bytes as f64 / 1024.0_f64.powi(3),
            m.swap_total_bytes as f64 / 1024.0_f64.powi(3),
            m.pressure
        );
    }
}
