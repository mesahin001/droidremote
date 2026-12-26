use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use crate::adb::probe_adb_banner;
use crate::models::DiscoveredDevice;

const ADB_DEFAULT_PORT: u16 = 5555;
const LAN_PROBE_TIMEOUT_MS: u64 = 850;
const TAILSCALE_PROBE_TIMEOUT_MS: u64 = 900;
const MAX_LAN_SUBNETS: usize = 2;

fn detect_local_ipv4s() -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    for target in ["1.1.1.1:80", "192.168.1.1:80", "10.0.0.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(local) = sock.local_addr() {
                    if let IpAddr::V4(v4) = local.ip() {
                        if !v4.is_loopback() && !v4.is_link_local() && !ips.contains(&v4) {
                            ips.push(v4);
                        }
                    }
                }
            }
        }
    }
    ips
}

fn is_tailscale_cgnat(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

async fn scan_lan_adb_devices() -> Vec<DiscoveredDevice> {
    let local_ips = detect_local_ipv4s();
    let mut seen_prefixes: HashSet<[u8; 3]> = HashSet::new();
    let mut targets: Vec<Ipv4Addr> = Vec::new();

    for ip in local_ips {
        if is_tailscale_cgnat(ip) {
            continue;
        }
        let octets = ip.octets();
        let prefix = [octets[0], octets[1], octets[2]];
        if !seen_prefixes.insert(prefix) {
            continue;
        }
        if seen_prefixes.len() > MAX_LAN_SUBNETS {
            break;
        }
        for last in 1u8..=254u8 {
            if last == octets[3] {
                continue;
            }
            targets.push(Ipv4Addr::new(prefix[0], prefix[1], prefix[2], last));
        }
    }

    if targets.is_empty() {
        return Vec::new();
    }

    let mut set = tokio::task::JoinSet::new();
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(64));

    for ip in targets {
        let permit = sem.clone();
        set.spawn(async move {
            let _guard = permit.acquire().await.ok()?;
            let host = ip.to_string();
            let (latency_ms, banner) = probe_adb_banner(&host, ADB_DEFAULT_PORT, LAN_PROBE_TIMEOUT_MS).await.ok()?;
            let label = banner
                .model
                .clone()
                .or(banner.device.clone())
                .or(banner.name.clone())
                .unwrap_or_else(|| format!("Android ({host})"));
            Some(DiscoveredDevice {
                name: label,
                host,
                port: ADB_DEFAULT_PORT,
                model: banner.model,
                device: banner.device,
                source: "lan".to_string(),
                latency_ms: Some(latency_ms),
            })
        });
    }

    let mut found = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(Some(dev)) = res {
            found.push(dev);
        }
    }
    found
}

async fn scan_tailscale_adb_devices() -> Vec<DiscoveredDevice> {
    let mut cmd = tokio::process::Command::new("tailscale");
    cmd.args(["status", "--json"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    let out = match tokio::time::timeout(std::time::Duration::from_millis(1200), cmd.output()).await {
        Ok(Ok(o)) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };

    let json: serde_json::Value = match serde_json::from_slice(&out) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let Some(peers) = json.get("Peer").and_then(|v| v.as_object()) else {
        return Vec::new();
    };

    let mut candidates: Vec<(String, String)> = Vec::new();
    for (_key, peer) in peers {
        let online = peer.get("Online").and_then(|v| v.as_bool()).unwrap_or(false);
        if !online {
            continue;
        }
        let host_name = peer
            .get("HostName")
            .and_then(|v| v.as_str())
            .unwrap_or("Android")
            .to_string();
        if let Some(ips) = peer.get("TailscaleIPs").and_then(|v| v.as_array()) {
            if let Some(ip) = ips.iter().filter_map(|v| v.as_str()).find(|s| !s.contains(':')) {
                candidates.push((ip.to_string(), host_name));
            }
        }
    }

    let mut set = tokio::task::JoinSet::new();
    for (ip, ts_name) in candidates {
        set.spawn(async move {
            let (latency_ms, banner) =
                probe_adb_banner(&ip, ADB_DEFAULT_PORT, TAILSCALE_PROBE_TIMEOUT_MS).await.ok()?;
            let name = banner.model.clone().unwrap_or(ts_name);
            Some(DiscoveredDevice {
                name,
                host: ip,
                port: ADB_DEFAULT_PORT,
                model: banner.model,
                device: banner.device,
                source: "tailscale".to_string(),
                latency_ms: Some(latency_ms),
            })
        });
    }

    let mut found = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(Some(dev)) = res {
            found.push(dev);
        }
    }
    found
}

#[tauri::command]
pub async fn discover_devices() -> Result<Vec<DiscoveredDevice>, String> {
    let (lan, ts) = tokio::join!(scan_lan_adb_devices(), scan_tailscale_adb_devices());
    let mut by_host: HashMap<String, DiscoveredDevice> = HashMap::new();
    for dev in lan.into_iter().chain(ts.into_iter()) {
        by_host.entry(format!("{}:{}", dev.host, dev.port)).or_insert(dev);
    }
    let mut list: Vec<DiscoveredDevice> = by_host.into_values().collect();
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(list)
}
