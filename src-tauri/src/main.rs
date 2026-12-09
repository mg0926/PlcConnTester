#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod sidecar;

use sidecar::{BackendMode, SidecarManager};
use tauri::{Manager, RunEvent};

fn main() -> tauri::Result<()> {
    let app = tauri::Builder::default()
        .setup(|app| {
            let manager = SidecarManager::ensure_running();
            let _mode: BackendMode = manager.mode();
            let _bind: &str = manager.bind_addr();
            app.manage(manager);
            Ok(())
        })
        .build(tauri::generate_context!())?;

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            app_handle.state::<SidecarManager>().shutdown();
        }
    });

    Ok(())
}
