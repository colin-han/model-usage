//! 内存占用进程树：采集当前用户进程、挖掘「它到底在跑什么」，并与浏览器扩展桥接。
//!
//! 整体移植自独立项目 memory-watcher，作为 model-usage 的一张大卡片存在。

pub mod bridge;
pub mod commands;
pub mod model;
pub mod proc;
pub mod snapshot;
pub mod sysmem;
pub mod test_guard;
