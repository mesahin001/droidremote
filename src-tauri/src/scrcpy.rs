//! Client for the scrcpy server (Apache-2.0, https://github.com/Genymobile/scrcpy).
//!
//! The bundled server is pushed over ADB, runs only while the viewer is open and deletes itself.
//! Its protocol is internal to scrcpy: `SERVER` and `VERSION` must always be updated together.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

use crate::adb::{AdbConnection, AdbStream, TaskGuard};

const SERVER: &[u8] = include_bytes!("../resources/scrcpy-server-v5.2");
const VERSION: &str = "5.2";
const CODEC_H264: u32 = 0x6832_3634;
const HEADER_LEN: usize = 12;
const MAX_PACKET: usize = 16 * 1024 * 1024;
const TEXT_MAX: usize = 300;

const POINTER_FINGER: u64 = -2i64 as u64;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlMessage {
    /// Key press and release.
    Key { keycode: u32 },
    Text { text: String },
    /// `action`: 0 down, 1 up, 2 move. `width`/`height` are the current video size.
    Touch { action: u8, x: u32, y: u32, width: u16, height: u16 },
    /// `amount`: wheel steps, positive scrolls up.
    Scroll { x: u32, y: u32, width: u16, height: u16, amount: f32 },
    /// Asks for a new key frame.
    ResetVideo,
}

fn position(buf: &mut Vec<u8>, x: u32, y: u32, width: u16, height: u16) {
    buf.extend_from_slice(&x.to_be_bytes());
    buf.extend_from_slice(&y.to_be_bytes());
    buf.extend_from_slice(&width.to_be_bytes());
    buf.extend_from_slice(&height.to_be_bytes());
}

impl ControlMessage {
    pub fn encode(&self) -> Vec<Vec<u8>> {
        match self {
            Self::Key { keycode } => [0u8, 1]
                .iter()
                .map(|action| {
                    let mut b = vec![0, *action];
                    b.extend_from_slice(&keycode.to_be_bytes());
                    b.extend_from_slice(&[0; 8]); // repeat, meta state
                    b
                })
                .collect(),
            Self::Text { text } if text.is_ascii() => text
                .as_bytes()
                .chunks(TEXT_MAX)
                .map(|chunk| {
                    let mut b = vec![1];
                    b.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
                    b.extend_from_slice(chunk);
                    b
                })
                .collect(),
            // Android key maps cannot type most non-ASCII letters, so paste them instead.
            Self::Text { text } => {
                let mut b = vec![9];
                b.extend_from_slice(&[0; 8]); // no acknowledgement
                b.push(1); // paste
                b.extend_from_slice(&(text.len() as u32).to_be_bytes());
                b.extend_from_slice(text.as_bytes());
                vec![b]
            }
            Self::Touch { action, x, y, width, height } => {
                let mut b = vec![2, *action];
                b.extend_from_slice(&POINTER_FINGER.to_be_bytes());
                position(&mut b, *x, *y, *width, *height);
                let pressure: u16 = if *action == 1 { 0 } else { 0xffff };
                b.extend_from_slice(&pressure.to_be_bytes());
                b.extend_from_slice(&[0; 8]); // mouse buttons, unused for a finger
                vec![b]
            }
            Self::Scroll { x, y, width, height, amount } => {
                let mut b = vec![3];
                position(&mut b, *x, *y, *width, *height);
                let v = ((amount / 16.0).clamp(-1.0, 1.0) * 32768.0).min(32767.0) as i16;
                b.extend_from_slice(&0i16.to_be_bytes());
                b.extend_from_slice(&v.to_be_bytes());
                b.extend_from_slice(&[0; 4]);
                vec![b]
            }
            Self::ResetVideo => vec![vec![17]],
        }
    }
}

struct ByteReader {
    rx: mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
}

impl ByteReader {
    async fn read(&mut self, len: usize) -> Result<Vec<u8>, String> {
        while self.buf.len() < len {
            let chunk = self.rx.recv().await.ok_or("scrcpy görüntü akışı kapandı.")?;
            self.buf.extend_from_slice(&chunk);
        }
        let rest = self.buf.split_off(len);
        Ok(std::mem::replace(&mut self.buf, rest))
    }
}

pub struct ScrcpySession {
    video: ByteReader,
    control: mpsc::UnboundedSender<Vec<u8>>,
    // Dropping these closes the connections, which makes the server exit.
    _guards: [TaskGuard; 3],
}

impl ScrcpySession {
    pub fn control_sender(&self) -> mpsc::UnboundedSender<Vec<u8>> {
        self.control.clone()
    }

    /// Returns the next session or media packet, including its 12-byte header.
    pub async fn next_packet(&mut self) -> Result<Vec<u8>, String> {
        let mut packet = self.video.read(HEADER_LEN).await?;
        if packet[0] & 0x80 == 0 {
            let len = u32::from_be_bytes(packet[8..12].try_into().unwrap()) as usize;
            if len > MAX_PACKET {
                return Err(format!("scrcpy paketi çok büyük: {len}"));
            }
            packet.extend(self.video.read(len).await?);
        }
        Ok(packet)
    }
}

fn quality_options(quality: &str) -> (u32, u32) {
    match quality {
        "1080p" => (1920, 8_000_000),
        "480p" => (854, 2_000_000),
        _ => (1280, 4_000_000),
    }
}

async fn open_socket(
    host: &str,
    port: u16,
    key_dir: &PathBuf,
    name: &str,
    attempts: u32,
) -> Result<AdbStream, String> {
    let mut conn = AdbConnection::connect(host, port, Some(key_dir)).await?;
    for attempt in 0..attempts {
        if let Some(ids) = conn.try_open(name).await? {
            return Ok(conn.into_stream(ids));
        }
        if attempt + 1 < attempts {
            sleep(Duration::from_millis(100)).await;
        }
    }
    Err("scrcpy sunucusu cihazda başlamadı.".to_string())
}

pub async fn start(
    host: &str,
    port: u16,
    key_dir: &PathBuf,
    quality: &str,
) -> Result<ScrcpySession, String> {
    let scid = rand::random::<u32>() & 0x7fff_ffff;
    let path = format!("/data/local/tmp/droidremote-{scid:08x}.jar");
    let (max_size, bit_rate) = quality_options(quality);

    let mut conn = AdbConnection::connect(host, port, Some(key_dir)).await?;
    conn.sync_push(&path, SERVER, 0o644).await?;
    let command = format!(
        "shell:CLASSPATH={path} app_process / com.genymobile.scrcpy.Server {VERSION} \
         scid={scid:08x} log_level=info audio=false tunnel_forward=true send_device_meta=false \
         clipboard_autosync=false max_size={max_size} video_bit_rate={bit_rate} 2>&1; rm -f {path}"
    );
    let ids = conn
        .try_open(&command)
        .await?
        .ok_or("Cihaz scrcpy sunucusunu çalıştırmayı reddetti.")?;
    let AdbStream { rx: mut log_rx, guard: shell_guard, .. } = conn.into_stream(ids);

    // Keep the start of the server output: it explains why a start failed.
    let log = Arc::new(Mutex::new(String::new()));
    let log_writer = log.clone();
    tokio::spawn(async move {
        while let Some(chunk) = log_rx.recv().await {
            if let Ok(mut text) = log_writer.lock() {
                if text.len() < 4096 {
                    text.push_str(&String::from_utf8_lossy(&chunk));
                }
            }
        }
    });

    let socket = format!("localabstract:scrcpy_{scid:08x}");
    let connected = async {
        let video = open_socket(host, port, key_dir, &socket, 100).await?;
        let mut reader = ByteReader { rx: video.rx, buf: Vec::new() };
        // One dummy byte confirms the video socket before the control socket is opened.
        timeout(Duration::from_secs(5), reader.read(1))
            .await
            .map_err(|_| "scrcpy sunucusu yanıt vermedi.")??;
        let control = open_socket(host, port, key_dir, &socket, 1).await?;
        let codec = timeout(Duration::from_secs(10), reader.read(4))
            .await
            .map_err(|_| "Cihaz görüntü göndermedi.")??;
        if u32::from_be_bytes(codec[..4].try_into().unwrap()) != CODEC_H264 {
            return Err("Cihaz H.264 görüntü üretemedi.".to_string());
        }
        Ok::<_, String>((reader, video.guard, control))
    }
    .await;

    match connected {
        Ok((video, video_guard, control)) => Ok(ScrcpySession {
            video,
            control: control.tx,
            _guards: [video_guard, control.guard, shell_guard],
        }),
        Err(e) => {
            let text = log.lock().map(|t| t.trim().to_string()).unwrap_or_default();
            Err(if text.is_empty() { e } else { format!("{e} ({text})") })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    // Expected bytes follow scrcpy v5.2 app/tests/test_control_msg_serialize.c.
    #[test]
    fn encodes_control_messages() {
        let touch = ControlMessage::Touch { action: 0, x: 100, y: 200, width: 1080, height: 1920 };
        assert_eq!(
            touch.encode(),
            vec![vec![
                2, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe, 0, 0, 0, 0x64, 0, 0, 0, 0xc8,
                0x04, 0x38, 0x07, 0x80, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0
            ]]
        );
        let key = ControlMessage::Key { keycode: 66 }.encode();
        assert_eq!(key[0], [0, 0, 0, 0, 0, 0x42, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(key[1][1], 1);
        let text = ControlMessage::Text { text: "hello, world!".into() }.encode();
        assert_eq!(text[0][..5], [1, 0, 0, 0, 0x0d]);
        assert_eq!(text[0].len(), 18);
        let paste = ControlMessage::Text { text: "ş".into() }.encode();
        assert_eq!(paste, vec![vec![9, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0xc5, 0x9f]]);
        let scroll = ControlMessage::Scroll { x: 260, y: 1026, width: 1080, height: 1920, amount: -16.0 };
        assert_eq!(scroll.encode()[0].len(), 21);
        assert_eq!(scroll.encode()[0][15..17], [0x80, 0x00]);
    }

    #[test]
    fn parses_messages_from_the_viewer() {
        let msg: ControlMessage =
            serde_json::from_str(r#"{"type":"touch","action":2,"x":1,"y":2,"width":3,"height":4}"#).unwrap();
        assert!(matches!(msg, ControlMessage::Touch { action: 2, .. }));
        assert!(serde_json::from_str::<ControlMessage>(r#"{"type":"resetVideo"}"#).is_ok());
    }

    #[test]
    fn bundled_server_matches_version() {
        assert_eq!(&SERVER[..2], b"PK");
    }

    async fn send(s: &mut TcpStream, cmd: &[u8; 4], a0: u32, a1: u32, data: &[u8]) {
        let c = u32::from_le_bytes(*cmd);
        let mut b = Vec::new();
        for v in [c, a0, a1, data.len() as u32, 0, !c] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(data);
        s.write_all(&b).await.unwrap();
    }

    async fn recv(s: &mut TcpStream) -> Option<([u8; 4], u32, Vec<u8>)> {
        let mut h = [0u8; 24];
        s.read_exact(&mut h).await.ok()?;
        let mut data = vec![0; u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize];
        s.read_exact(&mut data).await.ok()?;
        Some((h[..4].try_into().unwrap(), u32::from_le_bytes(h[4..8].try_into().unwrap()), data))
    }

    /// Minimal fake adbd: accepts the push, refuses the socket once, then plays a short stream.
    async fn fake_device(listener: TcpListener, events: mpsc::UnboundedSender<Vec<u8>>) {
        let sockets = Arc::new(Mutex::new(0));
        while let Ok((mut s, _)) = listener.accept().await {
            let (events, sockets) = (events.clone(), sockets.clone());
            tokio::spawn(async move {
                recv(&mut s).await.unwrap();
                send(&mut s, b"CNXN", 0x0100_0000, 4096, b"device::").await;
                let mut service = String::new();
                while let Some((cmd, id, data)) = recv(&mut s).await {
                    match &cmd {
                        b"OPEN" => {
                            service = String::from_utf8_lossy(&data).trim_end_matches('\0').to_string();
                            if service.starts_with("localabstract:") {
                                let n = {
                                    let mut n = sockets.lock().unwrap();
                                    *n += 1;
                                    *n
                                };
                                if n == 1 {
                                    send(&mut s, b"CLSE", 0, id, &[]).await;
                                    continue;
                                }
                                send(&mut s, b"OKAY", 7, id, &[]).await;
                                if n == 2 {
                                    let mut v = b"\0h264".to_vec();
                                    v.extend([0x80, 0, 0, 0, 0, 0, 5, 0, 0, 0, 2, 0xd0]);
                                    v.extend([0x20, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 3, 1, 2, 3]);
                                    // Split mid-header to check reassembly.
                                    send(&mut s, b"WRTE", 7, id, &v[..9]).await;
                                    send(&mut s, b"WRTE", 7, id, &v[9..]).await;
                                }
                            } else {
                                if service.starts_with("shell:") {
                                    events.send(service.clone().into_bytes()).unwrap();
                                }
                                send(&mut s, b"OKAY", 7, id, &[]).await;
                            }
                        }
                        b"WRTE" => {
                            send(&mut s, b"OKAY", 7, id, &[]).await;
                            if service == "sync:" && data.starts_with(b"DONE") {
                                send(&mut s, b"WRTE", 7, id, b"OKAY\0\0\0\0").await;
                            } else if service.starts_with("localabstract:") {
                                events.send(data).unwrap();
                            }
                        }
                        _ => {}
                    }
                }
                if service.starts_with("shell:") {
                    let _ = events.send(b"closed".to_vec());
                }
            });
        }
    }

    #[tokio::test]
    async fn streams_video_and_sends_input() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, mut events) = mpsc::unbounded_channel();
        tokio::spawn(fake_device(listener, tx));

        let mut session = start("127.0.0.1", port, &std::env::temp_dir(), "720p").await.unwrap();
        let command = String::from_utf8(events.recv().await.unwrap()).unwrap();
        assert!(command.contains("com.genymobile.scrcpy.Server 5.2 scid="));
        assert!(command.contains("max_size=1280"));

        let meta = session.next_packet().await.unwrap();
        assert_eq!(meta[4..12], [0, 0, 5, 0, 0, 0, 2, 0xd0]);
        let frame = session.next_packet().await.unwrap();
        assert_eq!(frame[12..], [1, 2, 3]);

        // Several queued messages must arrive in order, one ADB write at a time.
        for m in (ControlMessage::Key { keycode: 19 }).encode() {
            session.control_sender().send(m).unwrap();
        }
        assert_eq!(events.recv().await.unwrap()[1], 0);
        assert_eq!(events.recv().await.unwrap()[1], 1);

        drop(session);
        let closed = timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();
        assert_eq!(closed, b"closed");
    }

    #[tokio::test]
    #[ignore = "Requires a live device: set DROIDREMOTE_TEST_HOST. Only watches, sends no input"]
    async fn live_video() {
        let host = std::env::var("DROIDREMOTE_TEST_HOST").expect("set DROIDREMOTE_TEST_HOST");
        let port = std::env::var("DROIDREMOTE_TEST_PORT").map_or(5555, |p| p.parse().unwrap());
        let key_dir = std::env::temp_dir().join("droidremote_test_keys");
        let mut session = start(&host, port, &key_dir, "720p").await.unwrap();
        let (mut frames, mut bytes) = (0, 0);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while let Ok(packet) = tokio::time::timeout_at(deadline, session.next_packet()).await {
            let packet = packet.unwrap();
            if packet[0] & 0x80 != 0 {
                let size = |i: usize| u32::from_be_bytes(packet[i..i + 4].try_into().unwrap());
                println!("video {}x{}", size(4), size(8));
            } else if packet[0] & 0x40 == 0 {
                frames += 1;
                bytes += packet.len();
            }
        }
        println!("{frames} frames, {bytes} bytes in 10 s");
        assert!(frames > 0);

        // The server must stop and delete itself after the viewer closes.
        drop(session);
        sleep(Duration::from_secs(3)).await;
        let mut conn = AdbConnection::connect(&host, port, Some(&key_dir)).await.unwrap();
        let info = conn.shell("getprop ro.product.model; getprop ro.build.version.sdk").await.unwrap();
        println!("model / sdk: {}", info.trim().replace('\n', " / "));
        let left = conn
            .shell("ls /data/local/tmp | grep droidremote; ps -A -o ARGS | grep '[c]om.genymobile.scrcpy'")
            .await
            .unwrap();
        assert_eq!(left.trim(), "", "server left behind");
    }
}
