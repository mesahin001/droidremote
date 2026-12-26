use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn default_port() -> u16 {
    5555
}

fn default_start_fullscreen() -> bool {
    false
}

fn default_stream_quality() -> String {
    "720p".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub mac_address: Option<String>,
    #[serde(default = "default_start_fullscreen")]
    pub start_fullscreen: bool,
    #[serde(default = "default_stream_quality")]
    pub stream_quality: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatus {
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub model: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredDevice {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub model: Option<String>,
    pub device: Option<String>,
    pub source: String,
    pub latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub model: String,
    pub manufacturer: String,
    pub device: String,
    pub android_version: String,
    pub sdk_version: String,
    pub build_id: String,
    pub width: u32,
    pub height: u32,
    pub ip_address: String,
    pub storage_summary: String,
    pub memory_summary: String,
    pub foreground_app: String,
    pub uptime: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppEntry {
    pub package_name: String,
    pub is_system: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewerLaunchInfo {
    pub window_label: String,
    pub stream_url: String,
    pub snapshot_url: String,
    pub token: String,
    pub ffmpeg_available: bool,
}

impl DeviceConfig {
    /// Normalizes host/port fields (supports pasting `ip:port`) and validates required properties.
    pub fn normalized(mut self) -> Result<Self, String> {
        self.id = self.id.trim().to_string();
        if self.id.is_empty() {
            self.id = Uuid::new_v4().to_string();
        }

        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err("Cihaz adı boş olamaz.".to_string());
        }

        let mut raw_host = self.host.trim().to_string();
        if raw_host.is_empty() {
            return Err("Host / IP adresi boş olamaz.".to_string());
        }

        if let Some(stripped) = raw_host.strip_prefix("adb://") {
            raw_host = stripped.to_string();
        }

        // Allow pasting `192.168.1.50:5555` into the Host field.
        if !raw_host.starts_with('[') && raw_host.matches(':').count() == 1 {
            if let Some((h, p)) = raw_host.split_once(':') {
                if let Ok(parsed_port) = p.trim().parse::<u16>() {
                    if parsed_port > 0 {
                        raw_host = h.trim().to_string();
                        self.port = parsed_port;
                    }
                }
            }
        }

        self.host = raw_host;

        if self.port == 0 {
            return Err("Port 1 ile 65535 arasında olmalıdır.".to_string());
        }

        self.mac_address = self
            .mac_address
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());

        let q = self.stream_quality.trim().to_ascii_lowercase();
        self.stream_quality = match q.as_str() {
            "1080p" | "720p" | "480p" | "snapshot" => q,
            _ => "720p".to_string(),
        };

        Ok(self)
    }

    pub fn socket_addr_string(&self) -> String {
        let host = self.host.trim();
        if host.contains(':') && !host.starts_with('[') && !host.ends_with(']') {
            format!("[{}]:{}", host, self.port)
        } else {
            format!("{}:{}", host, self.port)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_device_config_normalized_host_port() {
        let cfg = DeviceConfig {
            id: "".into(),
            name: "TV Box".into(),
            host: "adb://192.168.1.50:5555".into(),
            port: 1234,
            mac_address: Some(" ".into()),
            start_fullscreen: false,
            stream_quality: "1080P".into(),
        };
        let norm = cfg.normalized().unwrap();
        assert!(!norm.id.is_empty());
        assert_eq!(norm.host, "192.168.1.50");
        assert_eq!(norm.port, 5555);
        assert_eq!(norm.mac_address, None);
        assert_eq!(norm.stream_quality, "1080p");
    }
}
