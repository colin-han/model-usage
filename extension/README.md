# Memory Watcher Bridge 扩展

把 Chrome renderer 进程与 tab 的映射上报给 memory-watcher，使进程列表能显示每个
renderer 服务的 tab 标题，并支持从进程行菜单「休眠 Tab」释放后台 tab 的内存。

## 前置条件

- **浏览器通道**：依赖 `chrome.processes` API，该 API 仅在 Chrome
  **Dev / Canary / Chrome for Testing** 通道可用，正式稳定版不支持。
- memory-watcher 正在运行（扩展连接其 `127.0.0.1:8967` 的本地 WebSocket 服务）。

## 安装

方式一（手动）：打开 `chrome://extensions`，开启右上角「开发者模式」，
点「加载已解压的扩展程序」，选择本目录。

方式二（命令行，适合 Chrome for Testing）：

```sh
"/path/to/Google Chrome for Testing" \
  --load-extension=/path/to/memory-watcher/extension \
  --user-data-dir=/tmp/mw-profile
```

注意：Chrome 137 起正式稳定版已忽略 `--load-extension`；受企业策略管控
（扩展白名单）的浏览器无法加载本扩展。

## 工作原理

- 扩展与 memory-watcher 保持 WebSocket 长连接，断线每 5 秒重连；
  服务端每 20 秒发应用层 ping 保活 MV3 service worker。
- 每 3 秒调用 `chrome.processes.getProcessInfo` 上报
  `{pid, tabId, title, active}` 列表。
- 收到 `{type:"discard", id, pid}` 时对该 pid 服务的全部 tab 执行
  `chrome.tabs.discard`（前台 tab 拒绝执行），并回执结果。
- 休眠后 tab 保留在标签条上，点击即重新加载；实测约 10–15 秒内
  renderer 内存（RSS）大幅回落，但进程本身不退出。
