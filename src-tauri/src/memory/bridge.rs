//! 与浏览器扩展的 WebSocket 桥：接收 pid→tab 映射上报，下发 discard 命令。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::memory::model::ProcNode;

/// 扩展上报的单个 renderer 进程 → tab 的映射。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub pid: u32,
    // tab_id / active 是扩展协议的一部分，眼下只有测试读它们：进程树目前按 pid 聚合，
    // 不区分同一 renderer 下的多个 tab。保留字段是为了协议完整，别因为「没人读」删掉。
    #[allow(dead_code)]
    pub tab_id: i64,
    pub title: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub active: bool,
}

/// 扩展发来的消息。
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ClientMsg {
    Tabs {
        tabs: Vec<TabInfo>,
        /// 该浏览器实例主进程的 OS pid，用于把主进程行关联到连接
        #[serde(default, rename = "browserPid")]
        browser_pid: Option<u32>,
    },
    Result {
        id: u64,
        ok: bool,
        #[serde(default)]
        error: Option<String>,
        /// discardAll 回执：成功休眠的进程数
        #[serde(default)]
        discarded: Option<u32>,
    },
}

pub fn parse_client_msg(text: &str) -> Option<ClientMsg> {
    serde_json::from_str(text).ok()
}

/// 扩展桥的共享状态。server task 与 tauri 命令两侧都持 Arc。
pub struct Bridge {
    inner: Mutex<Inner>,
}

/// 单个扩展连接（一个浏览器实例一条）的状态。
struct Conn {
    /// 发往该扩展的 JSON 文本
    sender: mpsc::UnboundedSender<String>,
    /// 该浏览器实例上报的 pid→tab 映射
    tabs: HashMap<u32, TabInfo>,
    /// 该浏览器实例主进程的 OS pid
    browser_pid: Option<u32>,
}

#[derive(Default)]
struct Inner {
    /// 所有在线的扩展连接。多个浏览器实例（如 Chrome Dev 与
    /// Chrome for Testing）可同时连接，映射合并共存
    conns: HashMap<u64, Conn>,
    /// 等待扩展回执的 discard 请求（请求 id 全局唯一）。
    /// 回执值：成功休眠的进程数（单 tab 命令忽略该数字）
    pending: HashMap<u64, oneshot::Sender<Result<u32, String>>>,
    next_conn_id: u64,
    next_req_id: u64,
}

const DISCARD_TIMEOUT: Duration = Duration::from_secs(3);
/// discardAll 要遍历几十个 tab，超时放宽
const DISCARD_ALL_TIMEOUT: Duration = Duration::from_secs(10);
/// 应用层心跳间隔。Chrome 116+ 收发 WebSocket 消息会重置扩展
/// service worker 的空闲计时，20s < 30s 的回收阈值。
const PING_INTERVAL: Duration = Duration::from_secs(20);
pub const BRIDGE_ADDR: &str = "127.0.0.1:8967";

impl Default for Bridge {
    fn default() -> Self {
        Self::new()
    }
}

impl Bridge {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // 持锁期间无 panic 路径，中毒即编程错误，直接展开
        self.inner.lock().expect("bridge 锁中毒")
    }

    /// 所有连接映射合并后的快照，供 get_snapshot 合入进程树。
    /// pid 是系统全局唯一的，不同浏览器实例之间不会冲突。
    pub fn tabs(&self) -> HashMap<u32, TabInfo> {
        let inner = self.lock();
        inner
            .conns
            .values()
            .flat_map(|c| c.tabs.iter().map(|(pid, t)| (*pid, t.clone())))
            .collect()
    }

    /// 请求扩展休眠 pid 对应的 tab：路由到上报了该 pid 的连接，等待回执或超时。
    pub async fn discard(&self, pid: u32) -> Result<(), String> {
        let sender = {
            let inner = self.lock();
            if inner.conns.is_empty() {
                return Err("扩展未连接".into());
            }
            inner
                .conns
                .values()
                .find(|c| c.tabs.contains_key(&pid))
                .map(|c| c.sender.clone())
                .ok_or("该进程没有对应的 tab 映射")?
        };
        self.request(sender, "discard", Some(pid), DISCARD_TIMEOUT)
            .await
            .map(|_| ())
    }

    /// 请求扩展休眠某浏览器实例（按主进程 pid 路由）的全部 tab，返回休眠的进程数。
    pub async fn discard_all(&self, browser_pid: u32) -> Result<u32, String> {
        let sender = {
            let inner = self.lock();
            if inner.conns.is_empty() {
                return Err("扩展未连接".into());
            }
            inner
                .conns
                .values()
                .find(|c| c.browser_pid == Some(browser_pid))
                .map(|c| c.sender.clone())
                .ok_or("该进程不是已连接扩展的浏览器主进程")?
        };
        self.request(sender, "discardAll", None, DISCARD_ALL_TIMEOUT)
            .await
    }

    /// 发送一条带回执的命令并等待结果。
    async fn request(
        &self,
        sender: mpsc::UnboundedSender<String>,
        cmd: &str,
        pid: Option<u32>,
        timeout: Duration,
    ) -> Result<u32, String> {
        let (id, rx) = {
            let mut inner = self.lock();
            inner.next_req_id += 1;
            let id = inner.next_req_id;
            let (tx, rx) = oneshot::channel();
            inner.pending.insert(id, tx);
            let msg = match pid {
                Some(pid) => format!(r#"{{"type":"{cmd}","id":{id},"pid":{pid}}}"#),
                None => format!(r#"{{"type":"{cmd}","id":{id}}}"#),
            };
            if sender.send(msg).is_err() {
                inner.pending.remove(&id);
                return Err("扩展连接已断开".into());
            }
            (id, rx)
        };
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            // sender 被 drop（连接断开清理）或超时
            Ok(Err(_)) => Err("扩展连接已断开".into()),
            Err(_) => {
                self.lock().pending.remove(&id);
                Err("扩展响应超时".into())
            }
        }
    }

    fn handle_msg(&self, conn_id: u64, msg: ClientMsg) {
        match msg {
            ClientMsg::Tabs { tabs, browser_pid } => {
                let mut inner = self.lock();
                let Some(conn) = inner.conns.get_mut(&conn_id) else {
                    return; // 连接刚断开，迟到的上报直接丢弃
                };
                // 只在空→非空的边沿打一次，避免每 3 秒刷屏
                if conn.tabs.is_empty() && !tabs.is_empty() {
                    log::info!("连接 {conn_id} 开始上报 tab 映射({} 条)", tabs.len());
                }
                conn.tabs = tabs.into_iter().map(|t| (t.pid, t)).collect();
                conn.browser_pid = browser_pid;
            }
            ClientMsg::Result { id, ok, error, discarded } => {
                if let Some(tx) = self.lock().pending.remove(&id) {
                    let result = if ok {
                        Ok(discarded.unwrap_or(0))
                    } else {
                        Err(error.unwrap_or_else(|| "未知错误".into()))
                    };
                    let _ = tx.send(result);
                }
            }
        }
    }

    /// 新连接登记，返回连接 id。多连接共存，互不影响。
    fn attach(&self, sender: mpsc::UnboundedSender<String>) -> u64 {
        let mut inner = self.lock();
        inner.next_conn_id += 1;
        let id = inner.next_conn_id;
        inner.conns.insert(
            id,
            Conn {
                sender,
                tabs: HashMap::new(),
                browser_pid: None,
            },
        );
        id
    }

    /// 所有已连接浏览器实例的主进程 pid 集合。
    pub fn browser_pids(&self) -> std::collections::HashSet<u32> {
        self.lock()
            .conns
            .values()
            .filter_map(|c| c.browser_pid)
            .collect()
    }

    /// 连接断开：只移除该连接及其映射。
    fn detach(&self, conn_id: u64) {
        self.lock().conns.remove(&conn_id);
    }
}

/// WebSocket server 主循环，spawn 到 tauri 的 async runtime 上常驻。
pub async fn run_server(bridge: Arc<Bridge>) {
    let listener = match TcpListener::bind(BRIDGE_ADDR).await {
        Ok(l) => l,
        Err(e) => {
            log::warn!("扩展桥端口 {BRIDGE_ADDR} 绑定失败，休眠功能不可用: {e}");
            return;
        }
    };
    log::info!("扩展桥监听 {BRIDGE_ADDR}");
    loop {
        let (stream, addr) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                log::warn!("扩展桥 accept 失败: {e}");
                continue;
            }
        };
        log::info!("扩展已连接: {addr}");
        tokio::spawn(handle_conn(bridge.clone(), stream));
    }
}

async fn handle_conn(bridge: Arc<Bridge>, stream: tokio::net::TcpStream) {
    let ws = match tokio_tungstenite::accept_async(stream).await {
        Ok(ws) => ws,
        Err(e) => {
            log::warn!("WebSocket 握手失败: {e}");
            return;
        }
    };
    let (mut write, mut read) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let conn_id = bridge.attach(tx);

    let mut ping = tokio::time::interval(PING_INTERVAL);
    loop {
        tokio::select! {
            outgoing = rx.recv() => {
                // sender 在 detach 后被 drop，rx 才会收到 None
                let Some(text) = outgoing else { break };
                if write.send(Message::text(text)).await.is_err() {
                    break;
                }
            }
            incoming = read.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(msg) = parse_client_msg(&text) {
                            bridge.handle_msg(conn_id, msg);
                        }
                    }
                    Some(Ok(_)) => {} // 忽略二进制/协议层 ping-pong
                    Some(Err(_)) | None => break,
                }
            }
            _ = ping.tick() => {
                // 应用层心跳：扩展收到消息即重置 service worker 空闲计时
                if write.send(Message::text(r#"{"type":"ping"}"#)).await.is_err() {
                    break;
                }
            }
        }
    }
    bridge.detach(conn_id);
    log::info!("扩展连接断开(连接 {conn_id})");
}

/// 把扩展上报的信息写入进程树：renderer 节点填 tab_title，
/// 已连接浏览器的主进程节点标 is_connected_browser。
pub fn annotate_tree(
    nodes: &mut [ProcNode],
    map: &HashMap<u32, TabInfo>,
    browser_pids: &std::collections::HashSet<u32>,
) {
    for node in nodes {
        if let Some(tab) = map.get(&node.pid) {
            node.tab_title = Some(tab.title.clone());
        }
        if browser_pids.contains(&node.pid) {
            node.is_connected_browser = true;
        }
        annotate_tree(&mut node.children, map, browser_pids);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::model::ProcNode;

    fn node(pid: u32, children: Vec<ProcNode>) -> ProcNode {
        ProcNode {
            pid,
            ppid: 1,
            footprint_bytes: 0,
            subtree_bytes: 0,
            name: "chrome".into(),
            label: None,
            extra_hints: vec![],
            project_name: None,
            cwd: None,
            cmdline: String::new(),
            ports: vec![],
            started_at: 0,
            is_hot: true,
            tab_title: None,
            is_connected_browser: false,
            children,
        }
    }

    fn tabs_msg(tabs: Vec<TabInfo>) -> ClientMsg {
        ClientMsg::Tabs {
            tabs,
            browser_pid: None,
        }
    }

    #[test]
    fn parse_tabs_message_with_browser_pid() {
        let msg = parse_client_msg(r#"{"type":"tabs","browserPid":999,"tabs":[]}"#);
        match msg {
            Some(ClientMsg::Tabs { browser_pid, .. }) => assert_eq!(browser_pid, Some(999)),
            other => panic!("期望 Tabs，得到 {other:?}"),
        }
    }

    #[test]
    fn parse_result_message_with_discarded_count() {
        let msg = parse_client_msg(r#"{"type":"result","id":3,"ok":true,"discarded":7}"#);
        match msg {
            Some(ClientMsg::Result { discarded, .. }) => assert_eq!(discarded, Some(7)),
            other => panic!("期望 Result，得到 {other:?}"),
        }
    }

    #[test]
    fn parse_tabs_message() {
        let msg = parse_client_msg(
            r#"{"type":"tabs","tabs":[{"pid":123,"tabId":5,"title":"Wikipedia","active":false}]}"#,
        );
        match msg {
            Some(ClientMsg::Tabs { tabs, .. }) => {
                assert_eq!(tabs.len(), 1);
                assert_eq!(tabs[0].pid, 123);
                assert_eq!(tabs[0].tab_id, 5);
                assert_eq!(tabs[0].title, "Wikipedia");
                assert!(!tabs[0].active);
            }
            other => panic!("期望 Tabs，得到 {other:?}"),
        }
    }

    #[test]
    fn parse_result_message() {
        let msg = parse_client_msg(r#"{"type":"result","id":7,"ok":false,"error":"前台 tab"}"#);
        match msg {
            Some(ClientMsg::Result { id, ok, error, .. }) => {
                assert_eq!(id, 7);
                assert!(!ok);
                assert_eq!(error.as_deref(), Some("前台 tab"));
            }
            other => panic!("期望 Result，得到 {other:?}"),
        }
    }

    #[test]
    fn parse_result_message_without_error_field() {
        let msg = parse_client_msg(r#"{"type":"result","id":1,"ok":true}"#);
        match msg {
            Some(ClientMsg::Result { id, ok, error, .. }) => {
                assert_eq!(id, 1);
                assert!(ok);
                assert!(error.is_none());
            }
            other => panic!("期望 Result，得到 {other:?}"),
        }
    }

    #[test]
    fn parse_rejects_invalid_json() {
        assert!(parse_client_msg("not json").is_none());
        assert!(parse_client_msg(r#"{"type":"unknown"}"#).is_none());
    }

    fn tab(pid: u32, title: &str) -> TabInfo {
        TabInfo {
            pid,
            tab_id: 1,
            title: title.into(),
            active: false,
        }
    }

    #[tokio::test]
    async fn discard_without_connection_fails() {
        let bridge = Bridge::new();
        assert_eq!(bridge.discard(123).await, Err("扩展未连接".to_string()));
    }

    #[tokio::test]
    async fn discard_unknown_pid_fails() {
        let bridge = Bridge::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        let conn = bridge.attach(tx);
        bridge.handle_msg(conn, tabs_msg(vec![tab(1, "A")]));
        assert_eq!(
            bridge.discard(999).await,
            Err("该进程没有对应的 tab 映射".to_string())
        );
    }

    #[tokio::test]
    async fn discard_resolves_when_extension_acks() {
        let bridge = Arc::new(Bridge::new());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let conn = bridge.attach(tx);
        bridge.handle_msg(conn, tabs_msg(vec![tab(38765, "Wikipedia")]));

        let task = tokio::spawn({
            let bridge = bridge.clone();
            async move { bridge.discard(38765).await }
        });

        // 模拟扩展：收到 discard 命令后回执成功
        let sent = rx.recv().await.expect("应收到 discard 命令");
        let cmd: serde_json::Value = serde_json::from_str(&sent).unwrap();
        assert_eq!(cmd["type"], "discard");
        assert_eq!(cmd["pid"], 38765);
        let id = cmd["id"].as_u64().unwrap();
        bridge.handle_msg(conn, ClientMsg::Result { id, ok: true, error: None, discarded: None });

        assert_eq!(task.await.unwrap(), Ok(()));
    }

    #[tokio::test]
    async fn discard_propagates_extension_error() {
        let bridge = Arc::new(Bridge::new());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let conn = bridge.attach(tx);
        bridge.handle_msg(conn, tabs_msg(vec![tab(1, "A")]));

        let task = tokio::spawn({
            let bridge = bridge.clone();
            async move { bridge.discard(1).await }
        });

        let sent = rx.recv().await.expect("应收到 discard 命令");
        let cmd: serde_json::Value = serde_json::from_str(&sent).unwrap();
        bridge.handle_msg(
            conn,
            ClientMsg::Result {
                id: cmd["id"].as_u64().unwrap(),
                ok: false,
                error: Some("前台 tab 无法休眠".into()),
                discarded: None,
            },
        );

        assert_eq!(task.await.unwrap(), Err("前台 tab 无法休眠".to_string()));
    }

    #[test]
    fn tabs_merges_mappings_from_multiple_connections() {
        // 两个浏览器实例同时连接（如日常 Chrome Dev 和 Chrome for Testing），
        // 映射应合并共存，而不是互相顶替
        let bridge = Bridge::new();
        let (tx1, _rx1) = mpsc::unbounded_channel();
        let (tx2, _rx2) = mpsc::unbounded_channel();
        let conn1 = bridge.attach(tx1);
        let conn2 = bridge.attach(tx2);
        bridge.handle_msg(conn1, tabs_msg(vec![tab(100, "A")]));
        bridge.handle_msg(conn2, tabs_msg(vec![tab(200, "B")]));

        let tabs = bridge.tabs();
        assert_eq!(tabs.get(&100).map(|t| t.title.as_str()), Some("A"));
        assert_eq!(tabs.get(&200).map(|t| t.title.as_str()), Some("B"));
    }

    #[test]
    fn detach_only_removes_own_mapping() {
        let bridge = Bridge::new();
        let (tx1, _rx1) = mpsc::unbounded_channel();
        let (tx2, _rx2) = mpsc::unbounded_channel();
        let conn1 = bridge.attach(tx1);
        let conn2 = bridge.attach(tx2);
        bridge.handle_msg(conn1, tabs_msg(vec![tab(100, "A")]));
        bridge.handle_msg(conn2, tabs_msg(vec![tab(200, "B")]));

        bridge.detach(conn1);

        let tabs = bridge.tabs();
        assert!(!tabs.contains_key(&100));
        assert_eq!(tabs.get(&200).map(|t| t.title.as_str()), Some("B"));
    }

    #[tokio::test]
    async fn discard_routes_to_connection_owning_the_pid() {
        let bridge = Arc::new(Bridge::new());
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let conn1 = bridge.attach(tx1);
        let conn2 = bridge.attach(tx2);
        bridge.handle_msg(conn1, tabs_msg(vec![tab(100, "A")]));
        bridge.handle_msg(conn2, tabs_msg(vec![tab(200, "B")]));

        let task = tokio::spawn({
            let bridge = bridge.clone();
            async move { bridge.discard(200).await }
        });

        // 命令应发给持有 pid 200 的 conn2，而不是 conn1
        let sent = rx2.recv().await.expect("conn2 应收到 discard 命令");
        assert!(rx1.try_recv().is_err(), "conn1 不应收到命令");
        let cmd: serde_json::Value = serde_json::from_str(&sent).unwrap();
        bridge.handle_msg(
            conn2,
            ClientMsg::Result { id: cmd["id"].as_u64().unwrap(), ok: true, error: None, discarded: None },
        );
        assert_eq!(task.await.unwrap(), Ok(()));
    }

    #[tokio::test]
    async fn discard_all_routes_by_browser_pid_and_returns_count() {
        let bridge = Arc::new(Bridge::new());
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let conn1 = bridge.attach(tx1);
        let conn2 = bridge.attach(tx2);
        bridge.handle_msg(
            conn1,
            ClientMsg::Tabs { tabs: vec![tab(100, "A")], browser_pid: Some(900) },
        );
        bridge.handle_msg(
            conn2,
            ClientMsg::Tabs { tabs: vec![tab(200, "B")], browser_pid: Some(901) },
        );

        let task = tokio::spawn({
            let bridge = bridge.clone();
            async move { bridge.discard_all(901).await }
        });

        // 命令应发给 browser_pid=901 的 conn2
        let sent = rx2.recv().await.expect("conn2 应收到 discardAll 命令");
        assert!(rx1.try_recv().is_err(), "conn1 不应收到命令");
        let cmd: serde_json::Value = serde_json::from_str(&sent).unwrap();
        assert_eq!(cmd["type"], "discardAll");
        bridge.handle_msg(
            conn2,
            ClientMsg::Result {
                id: cmd["id"].as_u64().unwrap(),
                ok: true,
                error: None,
                discarded: Some(5),
            },
        );
        assert_eq!(task.await.unwrap(), Ok(5));
    }

    #[tokio::test]
    async fn discard_all_unknown_browser_pid_fails() {
        let bridge = Bridge::new();
        let (tx, _rx) = mpsc::unbounded_channel();
        let conn = bridge.attach(tx);
        bridge.handle_msg(
            conn,
            ClientMsg::Tabs { tabs: vec![], browser_pid: Some(900) },
        );
        assert_eq!(
            bridge.discard_all(12345).await,
            Err("该进程不是已连接扩展的浏览器主进程".to_string())
        );
    }

    #[test]
    fn annotate_tree_marks_connected_browser() {
        let mut roots = vec![node(1703, vec![node(38765, vec![])])];
        let browser_pids: std::collections::HashSet<u32> = [1703].into();

        annotate_tree(&mut roots, &HashMap::new(), &browser_pids);

        assert!(roots[0].is_connected_browser);
        assert!(!roots[0].children[0].is_connected_browser);
    }

    #[test]
    fn annotate_tree_sets_tab_title_recursively() {
        let mut roots = vec![node(1703, vec![node(38765, vec![]), node(40000, vec![])])];
        let tabs = vec![TabInfo {
            pid: 38765,
            tab_id: 5,
            title: "Wikipedia".into(),
            active: false,
        }];
        let map: std::collections::HashMap<u32, TabInfo> =
            tabs.into_iter().map(|t| (t.pid, t)).collect();

        annotate_tree(&mut roots, &map, &std::collections::HashSet::new());

        assert_eq!(roots[0].tab_title, None);
        assert_eq!(roots[0].children[0].tab_title.as_deref(), Some("Wikipedia"));
        assert_eq!(roots[0].children[1].tab_title, None);
    }
}
