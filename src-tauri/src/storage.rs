use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

use crate::models::DeviceConfig;

const DEVICES_FILE_NAME: &str = "devices.json";

fn devices_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Uygulama veri klasörü alınamadı: {e}"))?;
    Ok(dir.join(DEVICES_FILE_NAME))
}

#[tauri::command]
pub fn load_devices(app: AppHandle) -> Result<Vec<DeviceConfig>, String> {
    let path = devices_file_path(&app)?;
    if !path.exists() {
        return Ok(Vec::new());
    }

    let content = fs::read_to_string(&path)
        .map_err(|e| format!("devices.json okunamadı ({}): {e}", path.display()))?;

    if content.trim().is_empty() {
        return Ok(Vec::new());
    }

    let devices: Vec<DeviceConfig> = serde_json::from_str(&content)
        .map_err(|e| format!("devices.json ayrıştırılamadı: {e}"))?;

    Ok(devices)
}

#[tauri::command]
pub fn save_devices(app: AppHandle, devices: Vec<DeviceConfig>) -> Result<Vec<DeviceConfig>, String> {
    let mut normalized = Vec::with_capacity(devices.len());
    for device in devices {
        normalized.push(device.normalized()?);
    }

    let path = devices_file_path(&app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Veri klasörü oluşturulamadı ({}): {e}", parent.display()))?;
    }

    let serialized = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, serialized)
        .map_err(|e| format!("Geçici dosya yazılamadı: {e}"))?;

    if let Err(err) = fs::rename(&tmp_path, &path) {
        if path.exists() {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp_path, &path)
                .map_err(|e| format!("devices.json güncellenemedi: {e}"))?;
        } else {
            return Err(format!("devices.json kaydedilemedi: {err}"));
        }
    }

    Ok(normalized)
}
