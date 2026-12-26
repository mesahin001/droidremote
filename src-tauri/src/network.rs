use std::net::UdpSocket;

use crate::adb::probe_adb_banner;
use crate::models::DeviceStatus;

const ADB_CHECK_TIMEOUT_MS: u64 = 1800;
const WOL_PORT: u16 = 9;

#[tauri::command]
pub async fn check_device_online(host: String, port: u16) -> Result<DeviceStatus, String> {
    let trimmed = host.trim();
    if trimmed.is_empty() || port == 0 {
        return Ok(DeviceStatus {
            online: false,
            latency_ms: None,
            model: None,
            error: Some("Geçersiz host veya port".to_string()),
        });
    }

    match probe_adb_banner(trimmed, port, ADB_CHECK_TIMEOUT_MS).await {
        Ok((latency_ms, banner)) => Ok(DeviceStatus {
            online: true,
            latency_ms: Some(latency_ms),
            model: banner.model.or(banner.device).or(banner.name),
            error: None,
        }),
        Err(err) => Ok(DeviceStatus {
            online: false,
            latency_ms: None,
            model: None,
            error: Some(err),
        }),
    }
}

fn parse_mac_address(raw: &str) -> Result<[u8; 6], String> {
    let cleaned: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();

    if cleaned.len() != 12 {
        return Err("Geçersiz MAC adresi. Örnek format: AA:BB:CC:DD:EE:FF".to_string());
    }

    let mut mac = [0u8; 6];
    for (idx, chunk) in cleaned.as_bytes().chunks_exact(2).enumerate() {
        let hex_pair = std::str::from_utf8(chunk)
            .map_err(|_| "MAC adresi ayrıştırılamadı.".to_string())?;
        mac[idx] = u8::from_str_radix(hex_pair, 16)
            .map_err(|_| "MAC adresinde geçersiz hexadecimal karakter.".to_string())?;
    }

    Ok(mac)
}

fn build_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0xFFu8; 102];
    for i in 0..16 {
        let offset = 6 + i * 6;
        packet[offset..offset + 6].copy_from_slice(&mac);
    }
    packet
}

#[tauri::command]
pub async fn send_wol(mac_address: String) -> Result<(), String> {
    let mac = parse_mac_address(&mac_address)?;
    let packet = build_magic_packet(mac);

    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("UDP soketi açılamadı: {e}"))?;
    socket
        .set_broadcast(true)
        .map_err(|e| format!("UDP broadcast etkinleştirilemedi: {e}"))?;

    socket
        .send_to(&packet, ("255.255.255.255", WOL_PORT))
        .map_err(|e| format!("Magic Packet gönderilemedi: {e}"))?;

    Ok(())
}
