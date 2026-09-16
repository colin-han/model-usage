//! 序列化给前端的数据模型。字段名统一转 camelCase。

use serde::Serialize;

use crate::memory::sysmem::SystemMemory;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcNode {
    pub pid: u32,
    pub ppid: u32,
    /// 进程自身内存
    pub footprint_bytes: u64,
    /// 子树内存总和（含自身，基于全量数据而非仅关注集）
    pub subtree_bytes: u64,
    /// 短名，如 "node"
    pub name: String,
    /// 语义标签，如 "vite dev"
    pub label: Option<String>,
    /// 附加提示，如 ["-Xmx4g", "local"]
    pub extra_hints: Vec<String>,
    pub project_name: Option<String>,
    pub cwd: Option<String>,
    pub cmdline: String,
    pub ports: Vec<u16>,
    /// 进程启动时刻，unix 毫秒
    pub started_at: u64,
    /// true = 内存 top N 本尊；false = 仅作为祖先被拉进树里
    pub is_hot: bool,
    /// 浏览器扩展上报的该 renderer 进程所服务的 tab 标题（无映射时为 None）
    pub tab_title: Option<String>,
    /// true = 该进程是某个已连接扩展的浏览器主进程（支持「休眠所有 Tab」）
    pub is_connected_browser: bool,
    pub children: Vec<ProcNode>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub roots: Vec<ProcNode>,
    pub memory: SystemMemory,
    /// 关注集大小（树中节点总数）
    pub proc_count: usize,
    /// 采集时刻，unix 毫秒
    pub captured_at: u64,
    /// 本轮采集耗时
    pub elapsed_ms: u64,
}
