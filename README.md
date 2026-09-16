# ai-coding-plan-monitor

macOS 桌面小工具：把各家 AI 编码服务的额度 / 余额、磁盘占用、内存占用进程树汇总在一个窗口里。

## 卡片

| 卡片 | 内容 |
| --- | --- |
| Claude Code | 订阅五小时 / 七天窗口用量、按量付费额度、本地日志统计 |
| 智谱 | 各限制项用量与重置时间 |
| DeepSeek / 火山 / 阿里云 | 账户余额、每日花费柱状图、余额历史 |
| 磁盘使用量 | 主卷容量与可用空间 |
| 内存占用进程树 | 当前用户内存 top 进程及其祖先链，标出「它到底在跑什么」 |

每张卡片都能在设置里单独开关。

## 开发

```bash
volta run yarn install
volta run yarn tauri:dev
```

## 检查

```bash
volta run yarn lint                                  # 前端 lint
volta run yarn test                                  # 前端单测
cd src-tauri && cargo test                           # Rust 单测
cd src-tauri && cargo test -- --ignored --nocapture  # 依赖真实系统的冒烟测试
cd src-tauri && cargo clippy --all-targets -- -D warnings
```

## 内存占用进程树

移植自独立项目 `memory-watcher`，实现要点：

- 内存口径是 `phys_footprint`（活动监视器「内存」列同款），只统计当前用户的进程
- 取内存 top 50 的进程及其祖先闭包作为「关注集」，只对关注集做昂贵的信息挖掘
- 子树内存求和用**全量**数据，所以父节点显示的总和不会因只显示 top 50 而少算
- `lsof` 是最贵的一步（约 100ms），因此只对 node / java / python 进程调用
- 独立 5 秒轮询，与其它卡片的刷新周期无关；卡片关闭时停止采集

### 浏览器扩展

`extension/` 是配套的 Chrome 扩展，通过 `ws://127.0.0.1:8967` 上报 pid→tab 标题映射，
让进程树里的 renderer 进程能显示具体是哪个标签页，并支持「休眠标签页」操作。
加载方式见 `extension/README.md`。

扩展桥用的是固定端口：本应用与 `memory-watcher` 同时运行时，后启动的一方绑定失败，
会降级为「没有 tab 标题」，进程树本身不受影响。
