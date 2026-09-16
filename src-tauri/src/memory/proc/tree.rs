//! 剪枝进程树的构建。纯拓扑与算术，不涉及任何系统调用。

use std::collections::{HashMap, HashSet};

/// 采集到的扁平进程记录（只含建树需要的字段）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatProc {
    pub pid: u32,
    pub ppid: u32,
    pub footprint_bytes: u64,
}

/// 只含拓扑的树节点，pid 到完整信息的映射由调用方负责
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PidTree {
    pub pid: u32,
    pub children: Vec<PidTree>,
}

/// 取 footprint 最高的 top_n 个进程。footprint 并列时按 pid 升序，
/// 避免内核枚举顺序变化导致截断边界处的进程在 UI 上凭空进出。
pub fn hot_set(all: &[FlatProc], top_n: usize) -> HashSet<u32> {
    let mut sorted: Vec<&FlatProc> = all.iter().collect();
    sorted.sort_by_key(|p| (std::cmp::Reverse(p.footprint_bytes), p.pid));
    sorted.iter().take(top_n).map(|p| p.pid).collect()
}

/// 热点集并上它们的全部祖先。用 seen 做环保护。
pub fn watch_set(all: &[FlatProc], hot: &HashSet<u32>) -> HashSet<u32> {
    let parent: HashMap<u32, u32> = all.iter().map(|p| (p.pid, p.ppid)).collect();
    let mut watch = HashSet::new();

    for &pid in hot {
        let mut cur = pid;
        loop {
            if !watch.insert(cur) {
                // 已经走过这条链（或撞上环），停止
                break;
            }
            match parent.get(&cur) {
                Some(&pp) if pp != 0 && pp != cur && parent.contains_key(&pp) => cur = pp,
                _ => break,
            }
        }
    }
    watch
}

/// 每个进程的子树内存总和（含自身）。基于全量数据，不受关注集影响。
pub fn subtree_totals(all: &[FlatProc]) -> HashMap<u32, u64> {
    let mut totals: HashMap<u32, u64> =
        all.iter().map(|p| (p.pid, p.footprint_bytes)).collect();
    let parent: HashMap<u32, u32> = all.iter().map(|p| (p.pid, p.ppid)).collect();

    // 把每个进程的自身内存，沿祖先链逐级累加上去。
    // 每条链用局部 seen 做环保护，避免互为父子时无限累加。
    for p in all {
        let mut seen = HashSet::from([p.pid]);
        let mut cur = p.pid;
        while let Some(&pp) = parent.get(&cur) {
            if pp == 0 || !parent.contains_key(&pp) || !seen.insert(pp) {
                break;
            }
            *totals.entry(pp).or_insert(0) += p.footprint_bytes;
            cur = pp;
        }
    }
    totals
}

/// 只保留关注集里的进程，构成剪枝森林。
/// 父进程不在关注集（或已退出）的节点提升为根。同层按子树内存降序。
pub fn build_pid_forest(
    all: &[FlatProc],
    watch: &HashSet<u32>,
    totals: &HashMap<u32, u64>,
) -> Vec<PidTree> {
    let parent: HashMap<u32, u32> = all.iter().map(|p| (p.pid, p.ppid)).collect();

    let mut children_of: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut roots: Vec<u32> = Vec::new();

    for &pid in watch {
        match parent.get(&pid) {
            Some(&pp) if pp != pid && watch.contains(&pp) => {
                children_of.entry(pp).or_default().push(pid);
            }
            _ => roots.push(pid),
        }
    }

    // 环会让所有成员都有「在关注集里的父节点」，导致一个根都挑不出来。
    // 兜底：若关注集非空却无根，取 pid 最小者当根。
    if roots.is_empty() && !watch.is_empty() {
        let min = *watch.iter().min().expect("watch 非空");
        roots.push(min);
        if let Some(&pp) = parent.get(&min) {
            if let Some(sibs) = children_of.get_mut(&pp) {
                sibs.retain(|&c| c != min);
            }
        }
    }

    let by_total_desc = |a: &u32, b: &u32| {
        totals
            .get(b)
            .unwrap_or(&0)
            .cmp(totals.get(a).unwrap_or(&0))
            .then(a.cmp(b))
    };

    roots.sort_by(by_total_desc);
    let mut visited = HashSet::new();
    roots
        .iter()
        .map(|&pid| build_node(pid, &children_of, totals, &mut visited))
        .collect()
}

fn build_node(
    pid: u32,
    children_of: &HashMap<u32, Vec<u32>>,
    totals: &HashMap<u32, u64>,
    visited: &mut HashSet<u32>,
) -> PidTree {
    if !visited.insert(pid) {
        // 环保护：同一个 pid 不重复展开
        return PidTree {
            pid,
            children: Vec::new(),
        };
    }

    let mut kids = children_of.get(&pid).cloned().unwrap_or_default();
    kids.sort_by(|a, b| {
        totals
            .get(b)
            .unwrap_or(&0)
            .cmp(totals.get(a).unwrap_or(&0))
            .then(a.cmp(b))
    });

    PidTree {
        pid,
        children: kids
            .into_iter()
            .map(|c| build_node(c, children_of, totals, visited))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, mb: u64) -> FlatProc {
        FlatProc {
            pid,
            ppid,
            footprint_bytes: mb * 1024 * 1024,
        }
    }

    /// 1(root) -> 10 -> 100, 200 ; 1 -> 20
    fn sample() -> Vec<FlatProc> {
        vec![
            p(1, 0, 10),
            p(10, 1, 50),
            p(100, 10, 800),
            p(200, 10, 400),
            p(20, 1, 5),
        ]
    }

    #[test]
    fn hot_set_取内存最高的_n_个() {
        let hot = hot_set(&sample(), 2);
        assert_eq!(hot, HashSet::from([100, 200]));
    }

    #[test]
    fn hot_set_个数不足时全取() {
        let hot = hot_set(&sample(), 99);
        assert_eq!(hot.len(), 5);
    }

    #[test]
    fn hot_set_footprint并列时按pid升序稳定截断() {
        // 200 与 100 内存并列，且都排在截断线上：无论输入顺序如何，
        // pid 更小的 100 必须稳定胜出，不能因为进程枚举顺序变化而改变结果。
        let all_a = vec![p(200, 1, 800), p(100, 1, 800), p(1, 0, 10)];
        let all_b = vec![p(1, 0, 10), p(100, 1, 800), p(200, 1, 800)];
        assert_eq!(hot_set(&all_a, 1), HashSet::from([100]));
        assert_eq!(hot_set(&all_b, 1), HashSet::from([100]));
    }

    #[test]
    fn watch_set_包含热点及其全部祖先() {
        let hot = HashSet::from([100]);
        let watch = watch_set(&sample(), &hot);
        // 100 -> 10 -> 1
        assert_eq!(watch, HashSet::from([100, 10, 1]));
    }

    #[test]
    fn subtree_totals_求和包含自身与全部后代() {
        let totals = subtree_totals(&sample());
        let mb = |n: u64| n * 1024 * 1024;
        assert_eq!(totals[&100], mb(800));
        assert_eq!(totals[&10], mb(50 + 800 + 400));
        assert_eq!(totals[&1], mb(10 + 50 + 800 + 400 + 5));
    }

    #[test]
    fn subtree_totals_统计全量而非只统计关注集() {
        // 即使 200 不在任何关注集里，10 的子树也必须把它算进去
        let totals = subtree_totals(&sample());
        assert_eq!(totals[&10], 1250 * 1024 * 1024);
    }

    #[test]
    fn build_pid_forest_只保留关注集节点() {
        let watch = HashSet::from([1, 10, 100]);
        let totals = subtree_totals(&sample());
        let forest = build_pid_forest(&sample(), &watch, &totals);

        assert_eq!(forest.len(), 1);
        assert_eq!(forest[0].pid, 1);
        assert_eq!(forest[0].children.len(), 1);
        assert_eq!(forest[0].children[0].pid, 10);
        assert_eq!(forest[0].children[0].children.len(), 1);
        assert_eq!(forest[0].children[0].children[0].pid, 100);
    }

    #[test]
    fn build_pid_forest_同层按子树内存降序() {
        let watch = HashSet::from([10, 100, 200]);
        let totals = subtree_totals(&sample());
        let forest = build_pid_forest(&sample(), &watch, &totals);

        // 10 的父节点 1 不在关注集，所以 10 成为根
        assert_eq!(forest.len(), 1);
        let kids: Vec<u32> = forest[0].children.iter().map(|c| c.pid).collect();
        assert_eq!(kids, vec![100, 200]); // 800MB 在 400MB 前
    }

    #[test]
    fn 父进程已退出的孤儿成为根节点() {
        // 999 的父进程 888 不在进程表里
        let all = vec![p(999, 888, 100)];
        let watch = HashSet::from([999]);
        let totals = subtree_totals(&all);
        let forest = build_pid_forest(&all, &watch, &totals);
        assert_eq!(forest.len(), 1);
        assert_eq!(forest[0].pid, 999);
    }

    #[test]
    fn ppid_指向自己不会死循环() {
        let all = vec![p(5, 5, 100)];
        let hot = HashSet::from([5]);
        let watch = watch_set(&all, &hot);
        assert_eq!(watch, HashSet::from([5]));

        let totals = subtree_totals(&all);
        let forest = build_pid_forest(&all, &watch, &totals);
        assert_eq!(forest.len(), 1);
    }

    /// 把森林展平成全部出现过的 pid 集合，用来断言「环里的节点都出现且不重复」
    fn flatten(forest: &[PidTree]) -> Vec<u32> {
        let mut pids = Vec::new();
        fn visit(node: &PidTree, out: &mut Vec<u32>) {
            out.push(node.pid);
            for c in &node.children {
                visit(c, out);
            }
        }
        for node in forest {
            visit(node, &mut pids);
        }
        pids
    }

    #[test]
    fn 两个进程互为父子不会死循环() {
        let all = vec![p(5, 6, 100), p(6, 5, 100)];
        let hot = HashSet::from([5]);
        let watch = watch_set(&all, &hot);
        assert_eq!(watch, HashSet::from([5, 6]));

        // subtree_totals 不能无限递归，且两者的子树和都应该恰好是 100MB + 100MB
        let totals = subtree_totals(&all);
        assert_eq!(totals[&5], 200 * 1024 * 1024);
        assert_eq!(totals[&6], 200 * 1024 * 1024);

        let forest = build_pid_forest(&all, &watch, &totals);
        // 环里的两个节点必须都出现，且各自恰好出现一次（不会因为环无限展开）
        let mut pids = flatten(&forest);
        pids.sort_unstable();
        assert_eq!(pids, vec![5, 6]);
    }

    #[test]
    fn 空输入返回空结果() {
        let all: Vec<FlatProc> = vec![];
        assert!(hot_set(&all, 50).is_empty());
        assert!(subtree_totals(&all).is_empty());
        assert!(build_pid_forest(&all, &HashSet::new(), &HashMap::new()).is_empty());
    }
}
