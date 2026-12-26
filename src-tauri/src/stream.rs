use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::sync::{mpsc, watch, Mutex};
use uuid::Uuid;

use crate::adb::AdbConnection;

#[derive(Clone)]
pub struct StreamTarget {
    pub host: String,
    pub port: u16,
    pub quality: String,
    pub key_dir: PathBuf,
}

pub struct StreamServer {
    pub port: u16,
    pub token: String,
    targets: Arc<Mutex<HashMap<String, StreamTarget>>>,
    ffmpeg_ok: bool,
}

pub fn check_ffmpeg_available() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

impl StreamServer {
    pub async fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Yerel akış sunucusu başlatılamadı: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Yerel port alınamadı: {e}"))?
            .port();
        let token = Uuid::new_v4().simple().to_string();
        let targets = Arc::new(Mutex::new(HashMap::new()));
        let ffmpeg_ok = check_ffmpeg_available();

        let server_token = token.clone();
        let server_targets = targets.clone();

        tokio::spawn(async move {
            loop {
                let Ok((socket, _addr)) = listener.accept().await else {
                    break;
                };
                let tok = server_token.clone();
                let map = server_targets.clone();
                tokio::spawn(async move {
                    let _ = handle_http_client(socket, &tok, map, ffmpeg_ok).await;
                });
            }
        });

        Ok(Self {
            port,
            token,
            targets,
            ffmpeg_ok,
        })
    }

    pub fn ffmpeg_available(&self) -> bool {
        self.ffmpeg_ok
    }

    pub async fn register_target(&self, session_id: String, target: StreamTarget) {
        let mut guard = self.targets.lock().await;
        guard.insert(session_id, target);
    }

    pub async fn remove_target(&self, session_id: &str) {
        let mut guard = self.targets.lock().await;
        guard.remove(session_id);
    }
}

fn parse_query_params(path: &str) -> (&str, HashMap<String, String>) {
    let mut map = HashMap::new();
    let Some((route, query)) = path.split_once('?') else {
        return (path, map);
    };
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    (route, map)
}

async fn handle_http_client(
    mut socket: TcpStream,
    expected_token: &str,
    targets: Arc<Mutex<HashMap<String, StreamTarget>>>,
    ffmpeg_ok: bool,
) -> Result<(), String> {
    let _ = socket.set_nodelay(true);
    let mut req_buf = vec![0u8; 4096];
    let n = socket
        .read(&mut req_buf)
        .await
        .map_err(|e| format!("HTTP okuma hatası: {e}"))?;
    if n == 0 {
        return Ok(());
    }
    let req_text = String::from_utf8_lossy(&req_buf[..n]);
    let first_line = req_text.lines().next().unwrap_or("");
    let raw_path = first_line.split_whitespace().nth(1).unwrap_or("/");
    let (route, params) = parse_query_params(raw_path);

    if params.get("token").map(String::as_str) != Some(expected_token) {
        let _ = socket
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nForbidden")
            .await;
        return Ok(());
    }

    let Some(session_id) = params.get("session") else {
        let _ = socket
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 15\r\nConnection: close\r\n\r\nMissing session")
            .await;
        return Ok(());
    };

    let target = {
        let guard = targets.lock().await;
        guard.get(session_id).cloned()
    };

    let Some(mut target) = target else {
        let _ = socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 17\r\nConnection: close\r\n\r\nSession not found")
            .await;
        return Ok(());
    };

    if let Some(q) = params.get("quality") {
        target.quality = q.clone();
    }

    match route {
        "/snapshot.png" => serve_snapshot(&mut socket, &target).await,
        "/stream.mjpeg" => {
            if ffmpeg_ok && target.quality != "snapshot" {
                serve_h264_mjpeg_stream(&mut socket, &target).await
            } else {
                serve_screencap_mjpeg_stream(&mut socket, &target).await
            }
        }
        _ => {
            let _ = socket
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found")
                .await;
            Ok(())
        }
    }
}

async fn serve_snapshot(socket: &mut TcpStream, target: &StreamTarget) -> Result<(), String> {
    let mut conn = AdbConnection::connect(&target.host, target.port, Some(&target.key_dir)).await?;
    let png = conn.screencap_png().await?;
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        png.len()
    );
    socket
        .write_all(header.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    socket.write_all(&png).await.map_err(|e| e.to_string())?;
    let _ = socket.flush().await;
    Ok(())
}

async fn write_mjpeg_part(
    socket: &mut TcpStream,
    content_type: &str,
    payload: &[u8],
) -> Result<(), String> {
    let header = format!(
        "--droidframe\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
        payload.len()
    );
    socket
        .write_all(header.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    socket.write_all(payload).await.map_err(|e| e.to_string())?;
    socket.write_all(b"\r\n").await.map_err(|e| e.to_string())?;
    socket.flush().await.map_err(|e| e.to_string())?;
    Ok(())
}

async fn serve_screencap_mjpeg_stream(
    socket: &mut TcpStream,
    target: &StreamTarget,
) -> Result<(), String> {
    socket
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=droidframe\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        )
        .await
        .map_err(|e| e.to_string())?;

    let mut conn = AdbConnection::connect(&target.host, target.port, Some(&target.key_dir)).await?;
    loop {
        match conn.screencap_png().await {
            Ok(png) => {
                if write_mjpeg_part(socket, "image/png", &png).await.is_err() {
                    break;
                }
            }
            Err(_) => {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if let Ok(new_conn) =
                    AdbConnection::connect(&target.host, target.port, Some(&target.key_dir)).await
                {
                    conn = new_conn;
                } else {
                    break;
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    Ok(())
}

fn quality_params(quality: &str) -> (&'static str, &'static str) {
    match quality {
        "1080p" => ("1920x1080", "6000000"),
        "480p" => ("854x480", "2000000"),
        _ => ("1280x720", "4000000"),
    }
}

async fn serve_h264_mjpeg_stream(
    socket: &mut TcpStream,
    target: &StreamTarget,
) -> Result<(), String> {
    socket
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=droidframe\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        )
        .await
        .map_err(|e| e.to_string())?;
    socket.flush().await.map_err(|e| e.to_string())?;

    let (size, bitrate) = quality_params(&target.quality);
    let service = format!(
        "exec:screenrecord --output-format=h264 --size {size} --bit-rate {bitrate} --time-limit 175 -"
    );

    loop {
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-loglevel",
            "error",
            "-f",
            "h264",
            "-i",
            "pipe:0",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "-strict",
            "unofficial",
            "-q:v",
            "6",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(0x08000000);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => return serve_screencap_mjpeg_stream(socket, target).await,
        };

        let mut ff_stdin = child.stdin.take().unwrap();
        let mut ff_stdout = child.stdout.take().unwrap();

        let (h264_tx, mut h264_rx) = mpsc::channel::<Vec<u8>>(32);
        let (stop_tx, stop_rx) = watch::channel(false);

        let host = target.host.clone();
        let port = target.port;
        let key_dir = target.key_dir.clone();
        let svc = service.clone();

        let adb_task = tokio::spawn(async move {
            if let Ok(conn) = AdbConnection::connect(&host, port, Some(&key_dir)).await {
                let _ = conn.stream_service(&svc, h264_tx, stop_rx).await;
            }
        });

        let feed_task = tokio::spawn(async move {
            while let Some(chunk) = h264_rx.recv().await {
                if ff_stdin.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = ff_stdin.shutdown().await;
        });

        let mut buf = Vec::with_capacity(256 * 1024);
        let mut read_tmp = [0u8; 32 * 1024];
        let mut client_disconnected = false;

        loop {
            match ff_stdout.read(&mut read_tmp).await {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&read_tmp[..n]);
                    // Extract complete JPEG frames (SOI 0xFF 0xD8 ... EOI 0xFF 0xD9)
                    while let Some(soi) = buf.windows(2).position(|w| w == [0xFF, 0xD8]) {
                        if soi > 0 {
                            buf.drain(..soi);
                        }
                        if buf.len() < 4 {
                            break;
                        }
                        if let Some(eoi_rel) = buf[2..].windows(2).position(|w| w == [0xFF, 0xD9]) {
                            let end_idx = 2 + eoi_rel + 2;
                            let frame: Vec<u8> = buf.drain(..end_idx).collect();
                            if write_mjpeg_part(socket, "image/jpeg", &frame).await.is_err() {
                                client_disconnected = true;
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    if client_disconnected {
                        break;
                    }
                }
                Err(_) => break,
            }
        }

        let _ = stop_tx.send(true);
        let _ = child.kill().await;
        let _ = child.wait().await;
        adb_task.abort();
        feed_task.abort();

        if client_disconnected {
            break;
        }
        // Seamless restart when screenrecord hits its 175s segment limit
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::{fetch_device_info, list_apps, probe_adb_banner};

    #[tokio::test]
    #[ignore = "Requires a live device: set DROIDREMOTE_TEST_HOST"]
    async fn live_tvbox_end_to_end() {
        let host = std::env::var("DROIDREMOTE_TEST_HOST").expect("set DROIDREMOTE_TEST_HOST");
        let host = host.as_str();
        let port = 5555;

        let (lat, banner) = probe_adb_banner(host, port, 3000).await.expect("probe failed");
        println!("Banner ({lat} ms): {:?}", banner);

        let key_dir = std::env::temp_dir().join("droidremote_test_keys");
        let info = fetch_device_info(host, port, Some(&key_dir)).await.expect("device info failed");
        println!("Info: {:?}", info);
        assert!(info.width > 0 && info.height > 0);

        let apps = list_apps(host, port, false, Some(&key_dir)).await.expect("list apps failed");
        println!("User apps count: {}", apps.len());

        let srv = StreamServer::start().await.expect("stream server failed");
        srv.register_target(
            "test-1".into(),
            StreamTarget {
                host: host.into(),
                port,
                quality: "720p".into(),
                key_dir,
            },
        )
        .await;

        // Fetch /snapshot.png over HTTP from our local StreamServer
        let mut sock = TcpStream::connect(("127.0.0.1", srv.port)).await.unwrap();
        let req = format!(
            "GET /snapshot.png?token={}&session=test-1 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            srv.token
        );
        sock.write_all(req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        sock.read_to_end(&mut resp).await.unwrap();
        let hdr_end = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let hdr = String::from_utf8_lossy(&resp[..hdr_end]);
        assert!(hdr.starts_with("HTTP/1.1 200 OK"), "bad hdr: {hdr}");
        let body = &resp[hdr_end + 4..];
        assert!(body.starts_with(b"\x89PNG\r\n\x1a\n"), "not PNG");
        println!("HTTP /snapshot.png returned {} bytes of valid PNG", body.len());

        // Fetch /stream.mjpeg initial chunk(s) over HTTP from our local StreamServer
        let mut mjpeg_sock = TcpStream::connect(("127.0.0.1", srv.port)).await.unwrap();
        let mreq = format!(
            "GET /stream.mjpeg?token={}&session=test-1&quality=720p HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            srv.token
        );
        mjpeg_sock.write_all(mreq.as_bytes()).await.unwrap();
        let mut all_mjpeg = Vec::new();
        let mut tmp = [0u8; 32 * 1024];
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                panic!("mjpeg timeout waiting for first JPEG frame (received {} bytes)", all_mjpeg.len());
            }
            let n = tokio::time::timeout(remaining, mjpeg_sock.read(&mut tmp))
                .await
                .expect("mjpeg read timeout")
                .unwrap();
            if n == 0 {
                break;
            }
            all_mjpeg.extend_from_slice(&tmp[..n]);
            if all_mjpeg.windows(2).any(|w| w == [0xFF, 0xD9]) {
                break;
            }
        }
        let mhead = String::from_utf8_lossy(&all_mjpeg[..all_mjpeg.len().min(256)]);
        assert!(mhead.contains("multipart/x-mixed-replace; boundary=droidframe"), "bad mjpeg hdr: {mhead}");
        assert!(all_mjpeg.windows(2).any(|w| w == [0xFF, 0xD8]), "missing JPEG SOI");
        assert!(all_mjpeg.windows(2).any(|w| w == [0xFF, 0xD9]), "missing JPEG EOI");
        println!("HTTP /stream.mjpeg verified ({} bytes, complete JPEG frame received)", all_mjpeg.len());
    }
}
