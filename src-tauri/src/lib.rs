mod api;
mod history;
mod memory;

use std::sync::Arc;

use crate::memory::bridge::{self, Bridge};
use crate::memory::commands::MemoryState;
use crate::memory::test_guard::{self, TestGuard};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  let bridge = Arc::new(Bridge::new());
  let guard = Arc::new(TestGuard::default());
  // 读不到设置时按默认开启
  guard.set_enabled(api::load_settings().map(|s| s.test_guard_enabled).unwrap_or(true));
  tauri::Builder::default()
    .plugin(tauri_plugin_store::Builder::new().build())
    .manage(MemoryState::new(bridge.clone(), guard.clone()))
    .manage(guard.clone())
    .setup(move |app| {
      // 浏览器扩展桥常驻后台，绑定失败只降级（进程树少了 tab 标题）不阻塞启动
      tauri::async_runtime::spawn(bridge::run_server(bridge.clone()));
      // 测试守护常驻后台，不随内存卡片的显隐启停
      test_guard::spawn(guard.clone());

      // 配置 macOS 毛玻璃效果和原生圆角
      #[cfg(target_os = "macos")]
      {
        use tauri::Manager;
        use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

        let window = app.get_webview_window("main").unwrap();

        // 应用 macOS 毛玻璃效果，始终保持在活动状态（不随焦点变化）
        apply_vibrancy(
          &window,
          NSVisualEffectMaterial::HudWindow,
          Some(NSVisualEffectState::Active),
          Some(20.0)
        ).expect("Unsupported platform! 'apply_vibrancy' is only supported on macOS");
      }

      if cfg!(debug_assertions) {
        app.handle().plugin(
          tauri_plugin_log::Builder::default()
            .level(log::LevelFilter::Info)
            .build(),
        )?;
      }
      Ok(())
    })
    .invoke_handler(tauri::generate_handler![
      api::fetch_zhipu_quota,
      api::fetch_claude_code_usage,
      api::fetch_volcengine_balance,
      api::fetch_aliyun_balance,
      api::get_disk_usage,
      api::load_settings,
      api::save_settings,
      history::record_balance,
      history::get_balance_history,
      memory::commands::get_snapshot,
      memory::commands::get_test_guard_status,
      memory::commands::kill_process,
      memory::commands::discard_tab,
      memory::commands::discard_all_tabs,
    ])
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}
