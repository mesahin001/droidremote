use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut, ShortcutEvent, ShortcutState};
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "linux")))]
use tauri_plugin_global_shortcut::GlobalShortcutExt;

use crate::adb::{
    escape_android_input_text, fetch_device_info, list_apps, probe_adb_banner, AdbConnection,
};
use crate::models::{AppEntry, DeviceConfig, DeviceInfo, ViewerLaunchInfo};
use crate::scrcpy::{self, ControlMessage};
use crate::stream::{StreamServer, StreamTarget};

const VIEWER_LABEL_PREFIX: &str = "viewer-";

#[derive(Default)]
pub struct SessionState {
    counter: AtomicUsize,
    sessions: Mutex<HashMap<String, DeviceConfig>>,
    stream_server: tokio::sync::OnceCell<Arc<StreamServer>>,
    adb_pool: tokio::sync::Mutex<HashMap<(String, u16), AdbConnection>>,
    scrcpy_counter: AtomicU64,
    scrcpy: Mutex<HashMap<String, ScrcpyHandle>>,
}

/// A running scrcpy stream of one viewer window. Dropping it ends the stream.
struct ScrcpyHandle {
    id: u64,
    control: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ScrcpyHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SessionState {
    async fn get_stream_server(&self) -> Result<Arc<StreamServer>, String> {
        self.stream_server
            .get_or_try_init(|| async {
                let srv = StreamServer::start().await?;
                Ok(Arc::new(srv))
            })
            .await
            .cloned()
    }

    async fn run_adb_shell(
        &self,
        host: &str,
        port: u16,
        key_dir: &PathBuf,
        command: &str,
    ) -> Result<String, String> {
        let key = (host.to_string(), port);
        let mut pool = self.adb_pool.lock().await;

        if let Some(conn) = pool.get_mut(&key) {
            if let Ok(out) = conn.shell(command).await {
                return Ok(out);
            }
            pool.remove(&key);
        }

        let mut conn = AdbConnection::connect(host, port, Some(key_dir)).await?;
        let out = conn.shell(command).await?;
        pool.insert(key, conn);
        Ok(out)
    }
}

fn key_dir_for(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|e| format!("Uygulama veri klasörü alınamadı: {e}"))
}

fn is_viewer_label(label: &str) -> bool {
    label.starts_with(VIEWER_LABEL_PREFIX)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn shortcut_fullscreen() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyF)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn shortcut_disconnect() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyD)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn register_viewer_shortcuts(app: &AppHandle) {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let gs = app.global_shortcut();
    for shortcut in [shortcut_fullscreen(), shortcut_disconnect()] {
        let _ = gs.register(shortcut);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn unregister_viewer_shortcuts(app: &AppHandle) {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let gs = app.global_shortcut();
    for shortcut in [shortcut_fullscreen(), shortcut_disconnect()] {
        let _ = gs.unregister(shortcut);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn find_focused_viewer(app: &AppHandle) -> Option<WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .find(|(label, win)| is_viewer_label(label) && win.is_focused().unwrap_or(false))
        .map(|(_, win)| win)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn handle_shortcut_event(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state() != ShortcutState::Pressed {
        return;
    }
    let Some(win) = find_focused_viewer(app) else {
        return;
    };

    if *shortcut == shortcut_fullscreen() {
        let next = !win.is_fullscreen().unwrap_or(false);
        let _ = win.set_fullscreen(next);
    } else if *shortcut == shortcut_disconnect() {
        let _ = win.set_fullscreen(false);
        let _ = win.close();
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = main_win.show();
            let _ = main_win.set_focus();
        }
    }
}

pub fn handle_window_event(window: &Window, event: &WindowEvent) {
    let label = window.label().to_string();
    if !is_viewer_label(&label) {
        return;
    }
    let app = window.app_handle();

    match event {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        WindowEvent::Focused(true) => {
            register_viewer_shortcuts(app);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        WindowEvent::Focused(false) => {
            if find_focused_viewer(app).is_none() {
                unregister_viewer_shortcuts(app);
            }
        }
        WindowEvent::Destroyed => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if find_focused_viewer(app).is_none() {
                unregister_viewer_shortcuts(app);
            }
            let app_clone = app.clone();
            let label_clone = label.clone();
            tauri::async_runtime::spawn(async move {
                let state = app_clone.state::<SessionState>();
                if let Ok(mut guard) = state.sessions.lock() {
                    guard.remove(&label_clone);
                }
                if let Ok(mut guard) = state.scrcpy.lock() {
                    guard.remove(&label_clone);
                }
                if let Some(srv) = state.stream_server.get() {
                    srv.remove_target(&label_clone).await;
                }
            });
        }
        _ => {}
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "device".to_string()
    } else {
        cleaned
    }
}

#[tauri::command]
pub async fn open_device_session(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    device: DeviceConfig,
) -> Result<ViewerLaunchInfo, String> {
    let normalized = device.normalized()?;
    let addr = normalized.socket_addr_string();

    // Pre-flight ADB handshake check
    probe_adb_banner(&normalized.host, normalized.port, 2500)
        .await
        .map_err(|e| format!("{addr} ADB bağlantısı başarısız: {e}"))?;

    let key_dir = key_dir_for(&app)?;
    let server = state.get_stream_server().await?;

    let idx = state.counter.fetch_add(1, Ordering::Relaxed) + 1;
    let label = format!("{VIEWER_LABEL_PREFIX}{idx}");

    server
        .register_target(
            label.clone(),
            StreamTarget {
                host: normalized.host.clone(),
                port: normalized.port,
                quality: normalized.stream_quality.clone(),
                key_dir,
            },
        )
        .await;

    {
        let mut guard = state
            .sessions
            .lock()
            .map_err(|_| "Oturum kilidi alınamadı".to_string())?;
        guard.insert(label.clone(), normalized.clone());
    }

    let stream_url = format!(
        "http://127.0.0.1:{}/stream.mjpeg?token={}&session={}&quality={}",
        server.port, server.token, label, normalized.stream_quality
    );
    let snapshot_url = format!(
        "http://127.0.0.1:{}/snapshot.png?token={}&session={}",
        server.port, server.token, label
    );

    let viewer_path = format!(
        "viewer.html?session={}&streamPort={}&token={}&ffmpeg={}",
        label,
        server.port,
        server.token,
        if server.ffmpeg_available() { "1" } else { "0" }
    );

    let title = format!("DroidRemote - {} ({})", normalized.name, addr);

    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(viewer_path.into()))
        .title(title)
        .inner_size(1280.0, 820.0)
        .min_inner_size(900.0, 620.0)
        .center()
        .resizable(true);

    if normalized.start_fullscreen {
        builder = builder.fullscreen(true);
    }

    let window = builder
        .build()
        .map_err(|e| format!("Kontrol penceresi açılamadı: {e}"))?;
    let _ = window.set_focus();

    Ok(ViewerLaunchInfo {
        window_label: label,
        stream_url,
        snapshot_url,
        token: server.token.clone(),
        ffmpeg_available: server.ffmpeg_available(),
    })
}

#[tauri::command]
pub fn get_session_device(
    state: tauri::State<'_, SessionState>,
    session_id: String,
) -> Result<DeviceConfig, String> {
    let guard = state
        .sessions
        .lock()
        .map_err(|_| "Oturum kilidi alınamadı".to_string())?;
    guard
        .get(&session_id)
        .cloned()
        .ok_or_else(|| "Oturum bulunamadı.".to_string())
}

#[tauri::command]
pub fn toggle_viewer_fullscreen(window: WebviewWindow) -> Result<bool, String> {
    let next = !window.is_fullscreen().unwrap_or(false);
    window
        .set_fullscreen(next)
        .map_err(|e| format!("Tam ekran değiştirilemedi: {e}"))?;
    Ok(next)
}

#[tauri::command]
pub fn close_viewer_window(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    let _ = window.set_fullscreen(false);
    window
        .close()
        .map_err(|e| format!("Pencere kapatılamadı: {e}"))?;
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.show();
        let _ = main_win.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub async fn adb_save_screenshot(
    app: AppHandle,
    host: String,
    port: u16,
    device_name: String,
) -> Result<String, String> {
    let key_dir = key_dir_for(&app)?;
    let mut conn = AdbConnection::connect(&host, port, Some(&key_dir)).await?;
    let png = conn.screencap_png().await?;

    let base_dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| format!("Kayıt klasörü bulunamadı: {e}"))?;
    fs::create_dir_all(&base_dir)
        .map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file_name = format!("droidremote_{}_{}.png", sanitize_filename(&device_name), ts);
    let target_path = base_dir.join(file_name);
    fs::write(&target_path, &png)
        .map_err(|e| format!("Ekran görüntüsü kaydedilemedi: {e}"))?;

    Ok(target_path.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn adb_get_device_info(
    app: AppHandle,
    host: String,
    port: u16,
) -> Result<DeviceInfo, String> {
    let key_dir = key_dir_for(&app)?;
    fetch_device_info(&host, port, Some(&key_dir)).await
}

#[tauri::command]
pub async fn adb_input_tap(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    x: i32,
    y: i32,
) -> Result<(), String> {
    let key_dir = key_dir_for(&app)?;
    let cmd = format!("input tap {x} {y}");
    state.run_adb_shell(&host, port, &key_dir, &cmd).await?;
    Ok(())
}

#[tauri::command]
pub async fn adb_input_swipe(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Result<(), String> {
    let key_dir = key_dir_for(&app)?;
    let dur = duration_ms.clamp(50, 3000);
    let cmd = format!("input swipe {x1} {y1} {x2} {y2} {dur}");
    state.run_adb_shell(&host, port, &key_dir, &cmd).await?;
    Ok(())
}

#[tauri::command]
pub async fn adb_input_keyevent(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    keycode: u32,
) -> Result<(), String> {
    let key_dir = key_dir_for(&app)?;
    let cmd = format!("input keyevent {keycode}");
    state.run_adb_shell(&host, port, &key_dir, &cmd).await?;
    Ok(())
}

#[tauri::command]
pub async fn adb_input_text(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    text: String,
) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    let key_dir = key_dir_for(&app)?;
    let escaped = escape_android_input_text(&text);
    let cmd = format!("input text {escaped}");
    state.run_adb_shell(&host, port, &key_dir, &cmd).await?;
    Ok(())
}

#[tauri::command]
pub async fn adb_list_apps(
    app: AppHandle,
    host: String,
    port: u16,
    include_system: bool,
) -> Result<Vec<AppEntry>, String> {
    let key_dir = key_dir_for(&app)?;
    list_apps(&host, port, include_system, Some(&key_dir)).await
}

fn validate_package_name(pkg: &str) -> Result<&str, String> {
    let trimmed = pkg.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
    {
        return Err("Geçersiz paket adı.".to_string());
    }
    Ok(trimmed)
}

#[tauri::command]
pub async fn adb_launch_app(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    package_name: String,
) -> Result<String, String> {
    let pkg = validate_package_name(&package_name)?;
    let key_dir = key_dir_for(&app)?;
    let cmd = format!(
        "monkey -p {pkg} -c android.intent.category.LEANBACK_LAUNCHER 1 2>/dev/null || monkey -p {pkg} -c android.intent.category.LAUNCHER 1"
    );
    state.run_adb_shell(&host, port, &key_dir, &cmd).await
}

#[tauri::command]
pub async fn adb_force_stop_app(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    package_name: String,
) -> Result<(), String> {
    let pkg = validate_package_name(&package_name)?;
    let key_dir = key_dir_for(&app)?;
    state
        .run_adb_shell(&host, port, &key_dir, &format!("am force-stop {pkg}"))
        .await?;
    Ok(())
}

#[tauri::command]
pub async fn adb_uninstall_app(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    package_name: String,
) -> Result<String, String> {
    let pkg = validate_package_name(&package_name)?;
    let key_dir = key_dir_for(&app)?;
    state
        .run_adb_shell(&host, port, &key_dir, &format!("pm uninstall {pkg}"))
        .await
}

#[tauri::command]
pub async fn adb_install_apk_bytes(
    app: AppHandle,
    host: String,
    port: u16,
    bytes: Vec<u8>,
) -> Result<String, String> {
    if bytes.is_empty() {
        return Err("Boş APK dosyası.".to_string());
    }
    let key_dir = key_dir_for(&app)?;
    let mut conn = AdbConnection::connect(&host, port, Some(&key_dir)).await?;
    let remote_tmp = "/data/local/tmp/droidremote_upload.apk";
    conn.sync_push(remote_tmp, &bytes, 0o644).await?;
    let res = conn
        .shell(&format!("pm install -r {remote_tmp}; rm -f {remote_tmp}"))
        .await?;
    Ok(res)
}

#[tauri::command]
pub async fn adb_shell_exec(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    host: String,
    port: u16,
    command: String,
) -> Result<String, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let key_dir = key_dir_for(&app)?;
    state.run_adb_shell(&host, port, &key_dir, trimmed).await
}

/// Starts the temporary scrcpy server and forwards its packets to the viewer.
/// Each message is a 12-byte scrcpy header plus payload; a 1-byte message means the end.
#[tauri::command]
pub async fn scrcpy_start(
    app: AppHandle,
    state: tauri::State<'_, SessionState>,
    session_id: String,
    quality: String,
    on_packet: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    scrcpy_stop(state.clone(), session_id.clone())?;
    let device = get_session_device(state.clone(), session_id.clone())?;
    let key_dir = key_dir_for(&app)?;
    let session = scrcpy::start(&device.host, device.port, &key_dir, &quality).await?;

    let id = state.scrcpy_counter.fetch_add(1, Ordering::Relaxed);
    let control = session.control_sender();
    let mut sessions = state.scrcpy.lock().map_err(|_| "Oturum kilidi alınamadı".to_string())?;
    // The window may have been closed while the server was starting.
    get_session_device(state.clone(), session_id.clone())?;

    let app_task = app.clone();
    let label = session_id.clone();
    let task = tokio::spawn(async move {
        let mut session = session;
        while let Ok(packet) = session.next_packet().await {
            if on_packet.send(InvokeResponseBody::Raw(packet)).is_err() {
                break;
            }
        }
        let _ = on_packet.send(InvokeResponseBody::Raw(vec![0]));
        if let Ok(mut guard) = app_task.state::<SessionState>().scrcpy.lock() {
            if guard.get(&label).is_some_and(|h| h.id == id) {
                guard.remove(&label);
            }
        }
    });
    sessions.insert(session_id, ScrcpyHandle { id, control, task });
    Ok(())
}

/// Queues an input event. Returns false when no scrcpy stream is active.
/// Not async on purpose: sync commands run in order, so touch events cannot overtake each other.
#[tauri::command]
pub fn scrcpy_input(
    state: tauri::State<'_, SessionState>,
    session_id: String,
    message: ControlMessage,
) -> Result<bool, String> {
    let guard = state.scrcpy.lock().map_err(|_| "Oturum kilidi alınamadı".to_string())?;
    Ok(guard
        .get(&session_id)
        .is_some_and(|h| message.encode().into_iter().all(|m| h.control.send(m).is_ok())))
}

#[tauri::command]
pub fn scrcpy_stop(state: tauri::State<'_, SessionState>, session_id: String) -> Result<(), String> {
    state
        .scrcpy
        .lock()
        .map_err(|_| "Oturum kilidi alınamadı".to_string())?
        .remove(&session_id);
    Ok(())
}
