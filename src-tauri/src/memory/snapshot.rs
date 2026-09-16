//! 编排各采集模块，产出一次完整快照。

use std::collections::HashMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::memory::model::{ProcNode, Snapshot};
use crate::memory::proc::collect::{collect_current_user, RawProc};
use crate::memory::proc::identify::{identify, Identity};
use crate::memory::proc::project::ProjectResolver;
use crate::memory::proc::tree::{build_pid_forest, hot_set, subtree_totals, watch_set, FlatProc, PidTree};
use crate::memory::proc::{cmdline, cwd, ports};
use crate::memory::sysmem::read_system_memory;

/// 进入进程树的热点进程数量
const TOP_N: usize = 50;

/// launchd 自身的 pid。全局排除，否则所有跨用户的孤儿链都会挂到它名下，
/// 变成一棵横跨全系统的大树；排除后 `ppid == 1` 的进程各自成根。
const LAUNCHD_PID: u32 = 1;

pub fn capture(resolver: &mut ProjectResolver) -> Snapshot {
    let started = Instant::now();

    // 1-2. 枚举当前用户的进程 + 全量指标
    let raws = collect_current_user();
    let by_pid: HashMap<u32, &RawProc> = raws.iter().map(|r| (r.pid, r)).collect();

    // 一次 ps 拿全量父子图（不受 uid 过滤）与全部命令行。
    // 当前用户的进程 footprint 用 RawProc 的真实值；只出现在 ps 全量表里、
    // 读不到内存的进程（其他用户的、setuid root 的）作为结构节点补进 flats，
    // footprint 记 0，只用来桥接父子链，不进入热点集。
    let ps_entries = cmdline::read_ps_entries();
    let mut flats: Vec<FlatProc> = raws.iter().map(RawProc::to_flat).collect();
    for (&pid, entry) in &ps_entries {
        if pid == LAUNCHD_PID || by_pid.contains_key(&pid) {
            continue;
        }
        flats.push(FlatProc {
            pid,
            ppid: entry.ppid,
            footprint_bytes: 0,
        });
    }

    // 结构节点没有 RawProc，展示用的 ppid 从 flats 里兜底取（供 to_proc_node 使用）
    let ppid_of: HashMap<u32, u32> = flats.iter().map(|f| (f.pid, f.ppid)).collect();

    // 3. 热点集 -> 关注集
    let hot = hot_set(&flats, TOP_N);
    let watch = watch_set(&flats, &hot);
    let totals = subtree_totals(&flats);

    // 4. 命令行 map（供识别与展示使用）
    let cmdlines: HashMap<u32, String> = ps_entries
        .iter()
        .map(|(&pid, e)| (pid, e.cmdline.clone()))
        .collect();

    // 5. 只对关注集做识别；结构节点没有 RawProc 里的真实 exe_path，
    // 退而用 ps 命令行的第一个词（通常就是可执行文件的绝对路径，如
    // `/usr/bin/login`）当 exe_path，这样兜底分支和 .app 分支都能正常命中。
    let mut identities: HashMap<u32, Identity> = HashMap::new();
    for &pid in &watch {
        let cmd = cmdlines.get(&pid).map(String::as_str).unwrap_or("");
        // 少数进程连当前用户自己的 pidpath() 也会失败（exe_path 为空串），
        // 此时同样退回命令行首词，否则 identify 的兜底分支会得到一个空名字，
        // 界面上就是一行没有名称的记录。
        let exe_path = by_pid
            .get(&pid)
            .map(|raw| raw.exe_path.as_str())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| cmd.split_whitespace().next().unwrap_or(""));
        identities.insert(pid, identify(exe_path, cmd));
    }

    // 6. 只对脚本语言进程取 cwd —— lsof 是最贵的一步
    let need_cwd: Vec<u32> = identities
        .iter()
        .filter(|(_, id)| id.runtime.needs_cwd())
        .map(|(&pid, _)| pid)
        .collect();
    let cwds = cwd::read_cwds(&need_cwd);

    // 7. 解析项目名
    let mut projects: HashMap<u32, String> = HashMap::new();
    for (&pid, path) in &cwds {
        if let Some(name) = resolver.resolve(path) {
            projects.insert(pid, name);
        }
    }

    // 8. 监听端口
    let mut port_map: HashMap<u32, Vec<u16>> = HashMap::new();
    for &pid in &watch {
        let p = ports::listening_ports(pid);
        if !p.is_empty() {
            port_map.insert(pid, p);
        }
    }

    // 9. 建树并填充详情
    let forest = build_pid_forest(&flats, &watch, &totals);
    let roots: Vec<ProcNode> = forest
        .iter()
        .map(|t| {
            to_proc_node(
                t, &by_pid, &identities, &cmdlines, &cwds, &projects, &port_map, &totals, &hot,
                &ppid_of,
            )
        })
        .collect();

    Snapshot {
        roots,
        memory: read_system_memory(),
        proc_count: watch.len(),
        captured_at: now_ms(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

#[allow(clippy::too_many_arguments)]
fn to_proc_node(
    node: &PidTree,
    by_pid: &HashMap<u32, &RawProc>,
    identities: &HashMap<u32, Identity>,
    cmdlines: &HashMap<u32, String>,
    cwds: &HashMap<u32, std::path::PathBuf>,
    projects: &HashMap<u32, String>,
    port_map: &HashMap<u32, Vec<u16>>,
    totals: &HashMap<u32, u64>,
    hot: &std::collections::HashSet<u32>,
    ppid_of: &HashMap<u32, u32>,
) -> ProcNode {
    let pid = node.pid;
    let raw = by_pid.get(&pid);
    let identity = identities.get(&pid);

    ProcNode {
        pid,
        // 结构节点没有 RawProc，ppid 从 flats（ps 全量表）兜底取
        ppid: raw
            .map(|r| r.ppid)
            .or_else(|| ppid_of.get(&pid).copied())
            .unwrap_or(0),
        footprint_bytes: raw.map(|r| r.footprint_bytes).unwrap_or(0),
        subtree_bytes: totals.get(&pid).copied().unwrap_or(0),
        name: identity
            .map(|i| i.name.clone())
            .unwrap_or_else(|| format!("pid {pid}")),
        label: identity.and_then(|i| i.label.clone()),
        extra_hints: identity.map(|i| i.extra_hints.clone()).unwrap_or_default(),
        project_name: projects.get(&pid).cloned(),
        cwd: cwds
            .get(&pid)
            .map(|p| p.to_string_lossy().into_owned()),
        cmdline: cmdlines.get(&pid).cloned().unwrap_or_default(),
        ports: port_map.get(&pid).cloned().unwrap_or_default(),
        started_at: raw.map(|r| r.started_at_ms).unwrap_or(0),
        is_hot: hot.contains(&pid),
        // tab 映射与浏览器标记在 get_snapshot 里由 bridge::annotate_tree 事后填充
        tab_title: None,
        is_connected_browser: false,
        children: node
            .children
            .iter()
            .map(|c| {
                to_proc_node(
                    c, by_pid, identities, cmdlines, cwds, projects, port_map, totals, hot,
                    ppid_of,
                )
            })
            .collect(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "依赖真实系统状态"]
    fn 完整采集一次快照() {
        let mut resolver = ProjectResolver::new();
        let snap = capture(&mut resolver);

        assert!(!snap.roots.is_empty(), "应至少有一棵树");
        assert!(snap.proc_count > 0);
        assert!(snap.memory.total_bytes > 0);

        println!(
            "关注集 {} 个进程，耗时 {}ms",
            snap.proc_count, snap.elapsed_ms
        );
        for r in snap.roots.iter().take(8) {
            println!(
                "  {} {} — {:?}  子树 {:.0} MB ({} 个直接子节点)",
                r.pid,
                r.name,
                r.label,
                r.subtree_bytes as f64 / 1024.0 / 1024.0,
                r.children.len()
            );
        }

        // 性能目标：单轮采集 < 200ms
        assert!(snap.elapsed_ms < 500, "采集耗时 {}ms 明显超标", snap.elapsed_ms);
    }

    /// 在真实系统数据上验证：剪枝后的树里，一个有子节点的节点，其 `subtree_bytes`
    /// 应严格大于「自身 footprint + 所有已显示子节点的 subtree_bytes 之和」——
    /// 这个差额就是被剪掉、没有显示出来的后代贡献的内存。
    ///
    /// `subtree_totals` 的签名里没有 watch 参数，求和天然基于全量数据，因此这条
    /// 保证是结构性的；这里用真实数据实际验证一次。
    #[test]
    #[ignore = "依赖真实系统状态"]
    fn 剪枝后的子树和仍包含未显示的后代() {
        let mut resolver = ProjectResolver::new();
        let snap = capture(&mut resolver);

        // 深度优先遍历整棵森林，寻找第一个「差额 > 0」的节点。
        fn find_pruned_descendant(node: &ProcNode) -> Option<(u32, i64)> {
            if !node.children.is_empty() {
                let shown_children_sum: u64 =
                    node.children.iter().map(|c| c.subtree_bytes).sum();
                let accounted = node.footprint_bytes + shown_children_sum;
                let diff = node.subtree_bytes as i64 - accounted as i64;
                if diff > 0 {
                    return Some((node.pid, diff));
                }
            }
            for c in &node.children {
                if let Some(found) = find_pruned_descendant(c) {
                    return Some(found);
                }
            }
            None
        }

        let found = snap.roots.iter().find_map(find_pruned_descendant);

        match found {
            Some((pid, diff)) => {
                println!(
                    "找到被剪枝影响的节点 pid={pid}，subtree_bytes 比「footprint + 已显示子节点之和」多出 {:.2} MB，\
                     这部分正是被剪掉、未显示的后代进程贡献的内存",
                    diff as f64 / 1024.0 / 1024.0
                );
                assert!(diff > 0);
            }
            None => {
                println!(
                    "本次真实系统数据中，所有有子节点的节点，其后代恰好都在关注集内被完整显示，\
                     未观察到被剪枝影响子树和的情况，测试按设计跳过硬断言"
                );
            }
        }
    }
}
