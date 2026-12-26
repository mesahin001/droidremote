mod adb;
mod discovery;
mod models;
mod network;
mod scrcpy;
mod session;
mod storage;
mod stream;

use session::SessionState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default()
        .manage(SessionState::default())
        .on_window_event(session::handle_window_event);

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(session::handle_shortcut_event)
                .build(),
        );
    }

    builder
        .invoke_handler(tauri::generate_handler![
            storage::load_devices,
            storage::save_devices,
            network::check_device_online,
            network::send_wol,
            discovery::discover_devices,
            session::open_device_session,
            session::get_session_device,
            session::toggle_viewer_fullscreen,
            session::close_viewer_window,
            session::adb_save_screenshot,
            session::adb_get_device_info,
            session::adb_input_tap,
            session::adb_input_swipe,
            session::adb_input_keyevent,
            session::adb_input_text,
            session::adb_list_apps,
            session::adb_launch_app,
            session::adb_force_stop_app,
            session::adb_uninstall_app,
            session::adb_install_apk_bytes,
            session::adb_shell_exec,
            session::scrcpy_start,
            session::scrcpy_input,
            session::scrcpy_stop,
        ])
        .run(tauri::generate_context!())
        .expect("DroidRemote çalıştırılırken hata oluştu");
}
