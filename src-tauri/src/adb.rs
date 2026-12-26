use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::rngs::OsRng;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, Pkcs1v15Sign, RsaPrivateKey};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::models::{AppEntry, DeviceInfo};

const CMD_CNXN: u32 = 0x4E584E43;
const CMD_AUTH: u32 = 0x48545541;
const CMD_OPEN: u32 = 0x4E45504F;
const CMD_OKAY: u32 = 0x59414B4F;
const CMD_CLSE: u32 = 0x45534C43;
const CMD_WRTE: u32 = 0x45545257;

const ADB_VERSION: u32 = 0x01000000;
const ADB_MAXDATA: u32 = 1024 * 1024;
const AUTH_TOKEN: u32 = 1;
const AUTH_SIGNATURE: u32 = 2;
const AUTH_RSAPUBLICKEY: u32 = 3;

const CONNECT_TIMEOUT_MS: u64 = 4000;
const IO_TIMEOUT_MS: u64 = 15000;
// A static screen sends no video packets, so open streams must tolerate long silences.
const STREAM_IDLE_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone)]
pub struct AdbBanner {
    pub model: Option<String>,
    pub name: Option<String>,
    pub device: Option<String>,
}

#[derive(Debug)]
struct AdbPacket {
    command: u32,
    arg0: u32,
    arg1: u32,
    data: Vec<u8>,
}

fn format_target(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') && !trimmed.ends_with(']') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |acc, &b| acc.wrapping_add(b as u32))
}

async fn send_packet<S: AsyncWrite + Unpin>(
    stream: &mut S,
    command: u32,
    arg0: u32,
    arg1: u32,
    data: &[u8],
) -> Result<(), String> {
    let mut header = [0u8; 24];
    header[0..4].copy_from_slice(&command.to_le_bytes());
    header[4..8].copy_from_slice(&arg0.to_le_bytes());
    header[8..12].copy_from_slice(&arg1.to_le_bytes());
    header[12..16].copy_from_slice(&(data.len() as u32).to_le_bytes());
    header[16..20].copy_from_slice(&checksum(data).to_le_bytes());
    header[20..24].copy_from_slice(&(command ^ 0xFFFF_FFFF).to_le_bytes());

    stream
        .write_all(&header)
        .await
        .map_err(|e| format!("ADB başlık gönderilemedi: {e}"))?;
    if !data.is_empty() {
        stream
            .write_all(data)
            .await
            .map_err(|e| format!("ADB veri gönderilemedi: {e}"))?;
    }
    stream
        .flush()
        .await
        .map_err(|e| format!("ADB flush hatası: {e}"))?;
    Ok(())
}

async fn recv_packet<S: AsyncRead + Unpin>(
    stream: &mut S,
    read_timeout_ms: u64,
) -> Result<AdbPacket, String> {
    let mut header = [0u8; 24];
    timeout(Duration::from_millis(read_timeout_ms), stream.read_exact(&mut header))
        .await
        .map_err(|_| "ADB yanıt zaman aşımı".to_string())?
        .map_err(|e| format!("ADB okuma hatası: {e}"))?;

    let command = u32::from_le_bytes(header[0..4].try_into().unwrap());
    let arg0 = u32::from_le_bytes(header[4..8].try_into().unwrap());
    let arg1 = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let len = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;

    if len > 4 * 1024 * 1024 {
        return Err(format!("ADB paket boyutu çok büyük: {len}"));
    }

    let mut data = vec![0u8; len];
    if len > 0 {
        timeout(Duration::from_millis(read_timeout_ms), stream.read_exact(&mut data))
            .await
            .map_err(|_| "ADB veri okuma zaman aşımı".to_string())?
            .map_err(|e| format!("ADB veri okuma hatası: {e}"))?;
    }

    Ok(AdbPacket {
        command,
        arg0,
        arg1,
        data,
    })
}

fn parse_banner(raw: &[u8]) -> AdbBanner {
    let text = String::from_utf8_lossy(raw);
    let mut props: HashMap<String, String> = HashMap::new();
    for segment in text.split([';', ':']) {
        if let Some((k, v)) = segment.split_once('=') {
            props.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    AdbBanner {
        model: props.get("ro.product.model").cloned(),
        name: props.get("ro.product.name").cloned(),
        device: props.get("ro.product.device").cloned(),
    }
}

/// Loads or generates a persistent RSA-2048 ADB keypair in `key_dir`.
fn load_or_create_adb_key(key_dir: &Path) -> Result<RsaPrivateKey, String> {
    fs::create_dir_all(key_dir)
        .map_err(|e| format!("ADB anahtar klasörü oluşturulamadı: {e}"))?;
    let key_path = key_dir.join("adbkey");
    if key_path.exists() {
        let pem = fs::read_to_string(&key_path)
            .map_err(|e| format!("adbkey okunamadı: {e}"))?;
        if let Ok(key) = RsaPrivateKey::from_pkcs8_pem(&pem) {
            return Ok(key);
        }
    }

    let mut rng = OsRng;
    let key = RsaPrivateKey::new(&mut rng, 2048)
        .map_err(|e| format!("RSA-2048 anahtarı üretilemedi: {e}"))?;
    let pem = key
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|e| format!("RSA anahtar PEM kodlanamadı: {e}"))?;
    fs::write(&key_path, pem.as_bytes())
        .map_err(|e| format!("adbkey yazılamadı: {e}"))?;
    Ok(key)
}

/// Encodes an RSA-2048 public key into Android's `RSAPublicKey` wire struct + label.
fn encode_android_pubkey(key: &RsaPrivateKey) -> Vec<u8> {
    const WORDS: usize = 64; // 2048 / 32
    let n = key.n();
    let e_bytes = key.e().to_bytes_le();
    let e = {
        let mut buf = [0u8; 4];
        for (i, &b) in e_bytes.iter().take(4).enumerate() {
            buf[i] = b;
        }
        u32::from_le_bytes(buf)
    };

    let n_bytes = n.to_bytes_le();
    let n_mod_r32 = {
        let mut buf = [0u8; 4];
        for (i, &b) in n_bytes.iter().take(4).enumerate() {
            buf[i] = b;
        }
        u32::from_le_bytes(buf) as u64
    };
    // Compute -n^(-1) mod 2^32 using Hensel lifting
    let mut inv = 1u64;
    for _ in 0..32 {
        inv = (inv.wrapping_mul(2u64.wrapping_sub(n_mod_r32.wrapping_mul(inv)))) & 0xFFFF_FFFF;
    }
    let n0inv = 0u32.wrapping_sub(inv as u32);

    let r = BigUint::from(1u8) << 2048;
    let rr = (&r * &r) % n;

    let to_le_words = |val: &BigUint| -> [u32; WORDS] {
        let mut out = [0u32; WORDS];
        let bytes = val.to_bytes_le();
        for (i, chunk) in bytes.chunks(4).take(WORDS).enumerate() {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            out[i] = u32::from_le_bytes(b);
        }
        out
    };

    let n_words = to_le_words(n);
    let rr_words = to_le_words(&rr);

    let mut raw = Vec::with_capacity(4 + 4 + WORDS * 4 * 2 + 4);
    raw.extend_from_slice(&(WORDS as u32).to_le_bytes());
    raw.extend_from_slice(&n0inv.to_le_bytes());
    for w in n_words {
        raw.extend_from_slice(&w.to_le_bytes());
    }
    for w in rr_words {
        raw.extend_from_slice(&w.to_le_bytes());
    }
    raw.extend_from_slice(&e.to_le_bytes());

    let mut encoded = B64.encode(&raw).into_bytes();
    encoded.extend_from_slice(b" droidremote@desktop\0");
    encoded
}

/// Aborts the background tasks (and so closes the ADB connection) when dropped.
pub struct TaskGuard(Vec<tokio::task::JoinHandle<()>>);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

/// A long-lived, bidirectional ADB service stream. `rx` ends when the device closes it.
pub struct AdbStream {
    pub rx: mpsc::Receiver<Vec<u8>>,
    pub tx: mpsc::UnboundedSender<Vec<u8>>,
    pub guard: TaskGuard,
}

pub struct AdbConnection {
    stream: TcpStream,
    #[allow(dead_code)]
    pub banner: AdbBanner,
    next_local_id: u32,
}

impl AdbConnection {
    pub async fn connect(
        host: &str,
        port: u16,
        key_dir: Option<&PathBuf>,
    ) -> Result<Self, String> {
        let target = format_target(host, port);
        let mut stream = timeout(
            Duration::from_millis(CONNECT_TIMEOUT_MS),
            TcpStream::connect(&target),
        )
        .await
        .map_err(|_| format!("{target} bağlantı zaman aşımı"))?
        .map_err(|e| format!("{target} bağlanılamadı: {e}"))?;

        let _ = stream.set_nodelay(true);

        send_packet(
            &mut stream,
            CMD_CNXN,
            ADB_VERSION,
            ADB_MAXDATA,
            b"host::droidremote\0",
        )
        .await?;

        let mut sent_signature = false;

        loop {
            let pkt = recv_packet(&mut stream, IO_TIMEOUT_MS).await?;
            match pkt.command {
                CMD_CNXN => {
                    return Ok(Self {
                        stream,
                        banner: parse_banner(&pkt.data),
                        next_local_id: 1,
                    });
                }
                CMD_AUTH if pkt.arg0 == AUTH_TOKEN => {
                    let dir = key_dir.ok_or_else(|| {
                        "Cihaz ADB RSA kimlik doğrulaması istiyor ancak anahtar dizini yok."
                            .to_string()
                    })?;
                    let key = load_or_create_adb_key(dir)?;
                    if !sent_signature {
                        sent_signature = true;
                        // ADB signs the 20-byte token with PKCS#1 v1.5 SHA-1 DigestInfo prefix
                        const SHA1_DIGEST_INFO: [u8; 15] = [
                            0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05,
                            0x00, 0x04, 0x14,
                        ];
                        let mut digest_info = Vec::with_capacity(15 + pkt.data.len());
                        digest_info.extend_from_slice(&SHA1_DIGEST_INFO);
                        digest_info.extend_from_slice(&pkt.data);
                        let sig = key
                            .sign(Pkcs1v15Sign::new_unprefixed(), &digest_info)
                            .map_err(|e| format!("ADB token imzalanamadı: {e}"))?;
                        send_packet(&mut stream, CMD_AUTH, AUTH_SIGNATURE, 0, &sig).await?;
                    } else {
                        let pub_blob = encode_android_pubkey(&key);
                        send_packet(&mut stream, CMD_AUTH, AUTH_RSAPUBLICKEY, 0, &pub_blob).await?;
                        // Wait longer for user to accept the RSA prompt on the TV screen
                        let auth_pkt = recv_packet(&mut stream, 30000).await?;
                        if auth_pkt.command == CMD_CNXN {
                            return Ok(Self {
                                stream,
                                banner: parse_banner(&auth_pkt.data),
                                next_local_id: 1,
                            });
                        }
                        return Err(
                            "TV ekranında USB Hata Ayıklama onayı bekleniyor veya reddedildi."
                                .to_string(),
                        );
                    }
                }
                other => {
                    return Err(format!("Beklenmeyen ADB yanıtı: 0x{other:08x}"));
                }
            }
        }
    }

    pub async fn open_service(&mut self, service: &str) -> Result<Vec<u8>, String> {
        let local_id = self.next_local_id;
        self.next_local_id = self.next_local_id.wrapping_add(1).max(1);

        let mut svc = service.as_bytes().to_vec();
        if !svc.ends_with(&[0]) {
            svc.push(0);
        }

        send_packet(&mut self.stream, CMD_OPEN, local_id, 0, &svc).await?;

        let mut output = Vec::new();
        let mut remote_id = 0u32;

        loop {
            let pkt = recv_packet(&mut self.stream, IO_TIMEOUT_MS).await?;
            match pkt.command {
                CMD_OKAY => {
                    if pkt.arg1 == local_id {
                        remote_id = pkt.arg0;
                    }
                }
                CMD_WRTE => {
                    if pkt.arg1 == local_id {
                        remote_id = pkt.arg0;
                        output.extend_from_slice(&pkt.data);
                        send_packet(&mut self.stream, CMD_OKAY, local_id, remote_id, &[]).await?;
                    }
                }
                CMD_CLSE => {
                    if pkt.arg1 == local_id {
                        let rid = if remote_id != 0 { remote_id } else { pkt.arg0 };
                        let _ = send_packet(&mut self.stream, CMD_CLSE, local_id, rid, &[]).await;
                        break;
                    }
                }
                _ => {}
            }
        }

        Ok(output)
    }

    /// Streams a long-running ADB service (such as `exec:screenrecord --output-format=h264 ...`)
    /// into a channel until cancelled or the remote stream closes.
    pub async fn stream_service(
        mut self,
        service: &str,
        tx: mpsc::Sender<Vec<u8>>,
        mut stop_rx: tokio::sync::watch::Receiver<bool>,
    ) -> Result<(), String> {
        let local_id = self.next_local_id;
        self.next_local_id = self.next_local_id.wrapping_add(1).max(1);

        let mut svc = service.as_bytes().to_vec();
        if !svc.ends_with(&[0]) {
            svc.push(0);
        }

        send_packet(&mut self.stream, CMD_OPEN, local_id, 0, &svc).await?;
        let mut remote_id = 0u32;

        loop {
            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        if remote_id != 0 {
                            let _ = send_packet(&mut self.stream, CMD_CLSE, local_id, remote_id, &[]).await;
                        }
                        break;
                    }
                }
                res = recv_packet(&mut self.stream, 10000) => {
                    let pkt = match res {
                        Ok(p) => p,
                        Err(e) => return Err(e),
                    };
                    match pkt.command {
                        CMD_OKAY => {
                            if pkt.arg1 == local_id {
                                remote_id = pkt.arg0;
                            }
                        }
                        CMD_WRTE => {
                            if pkt.arg1 == local_id {
                                remote_id = pkt.arg0;
                                send_packet(&mut self.stream, CMD_OKAY, local_id, remote_id, &[]).await?;
                                if !pkt.data.is_empty() && tx.send(pkt.data).await.is_err() {
                                    let _ = send_packet(&mut self.stream, CMD_CLSE, local_id, remote_id, &[]).await;
                                    break;
                                }
                            }
                        }
                        CMD_CLSE => {
                            if pkt.arg1 == local_id {
                                let rid = if remote_id != 0 { remote_id } else { pkt.arg0 };
                                let _ = send_packet(&mut self.stream, CMD_CLSE, local_id, rid, &[]).await;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Tries to open a service. Returns `None` when the device refuses it.
    pub async fn try_open(&mut self, service: &str) -> Result<Option<(u32, u32)>, String> {
        let local_id = self.next_local_id;
        self.next_local_id = self.next_local_id.wrapping_add(1).max(1);
        let svc = format!("{service}\0");
        send_packet(&mut self.stream, CMD_OPEN, local_id, 0, svc.as_bytes()).await?;
        loop {
            let pkt = recv_packet(&mut self.stream, IO_TIMEOUT_MS).await?;
            if pkt.arg1 != local_id {
                continue;
            }
            match pkt.command {
                CMD_OKAY => return Ok(Some((local_id, pkt.arg0))),
                CMD_CLSE => return Ok(None),
                _ => {}
            }
        }
    }

    /// Turns the connection into a bidirectional stream for a service opened by `try_open`.
    pub fn into_stream(self, (local_id, remote_id): (u32, u32)) -> AdbStream {
        let (mut reader, mut writer) = self.stream.into_split();
        let (packet_tx, mut packet_rx) = mpsc::channel::<AdbPacket>(4);
        let (in_tx, rx) = mpsc::channel::<Vec<u8>>(16);
        let (tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();

        // Reading lives in its own task because a partial packet read cannot be cancelled safely.
        let read_task = tokio::spawn(async move {
            while let Ok(pkt) = recv_packet(&mut reader, STREAM_IDLE_MS).await {
                if packet_tx.send(pkt).await.is_err() {
                    break;
                }
            }
        });
        let pump_task = tokio::spawn(async move {
            // ADB allows one unacknowledged write at a time.
            let mut can_write = true;
            let mut out_open = true;
            loop {
                tokio::select! {
                    pkt = packet_rx.recv() => {
                        let Some(pkt) = pkt else { break };
                        if pkt.arg1 != local_id {
                            continue;
                        }
                        match pkt.command {
                            CMD_OKAY => can_write = true,
                            CMD_WRTE => {
                                // The receiver may be gone for write-only streams: still acknowledge.
                                let _ = in_tx.send(pkt.data).await;
                                if send_packet(&mut writer, CMD_OKAY, local_id, remote_id, &[]).await.is_err() {
                                    break;
                                }
                            }
                            CMD_CLSE => break,
                            _ => {}
                        }
                    }
                    msg = out_rx.recv(), if can_write && out_open => {
                        match msg {
                            Some(data) => {
                                can_write = false;
                                if send_packet(&mut writer, CMD_WRTE, local_id, remote_id, &data).await.is_err() {
                                    break;
                                }
                            }
                            None => out_open = false,
                        }
                    }
                }
            }
        });

        AdbStream {
            rx,
            tx,
            guard: TaskGuard(vec![read_task, pump_task]),
        }
    }

    pub async fn shell(&mut self, cmd: &str) -> Result<String, String> {
        let raw = self.open_service(&format!("shell:{cmd}")).await?;
        Ok(String::from_utf8_lossy(&raw).to_string())
    }

    pub async fn screencap_png(&mut self) -> Result<Vec<u8>, String> {
        let raw = self.open_service("exec:screencap -p").await?;
        if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Ok(raw);
        }
        // Fallback for older devices without `exec:` service
        let shell_raw = self.open_service("shell:screencap -p").await?;
        if shell_raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Ok(shell_raw);
        }
        // Normalize CRLF -> LF after the 8-byte PNG signature if shell mangled newlines
        if shell_raw.len() > 8 && shell_raw.starts_with(b"\x89PNG") {
            let mut fixed = Vec::with_capacity(shell_raw.len());
            let mut i = 0;
            while i < shell_raw.len() {
                if i + 1 < shell_raw.len() && shell_raw[i] == b'\r' && shell_raw[i + 1] == b'\n' {
                    fixed.push(b'\n');
                    i += 2;
                } else {
                    fixed.push(shell_raw[i]);
                    i += 1;
                }
            }
            if fixed.starts_with(b"\x89PNG\r\n\x1a\n") || fixed.starts_with(b"\x89PNG\n") {
                return Ok(fixed);
            }
        }
        Err("Cihazdan geçerli PNG ekran görüntüsü alınamadı.".to_string())
    }

    /// Pushes bytes to a remote path using ADB `sync:` protocol.
    pub async fn sync_push(&mut self, remote_path: &str, data: &[u8], mode: u32) -> Result<(), String> {
        let local_id = self.next_local_id;
        self.next_local_id = self.next_local_id.wrapping_add(1).max(1);

        send_packet(&mut self.stream, CMD_OPEN, local_id, 0, b"sync:\0").await?;
        let pkt = recv_packet(&mut self.stream, IO_TIMEOUT_MS).await?;
        if pkt.command != CMD_OKAY || pkt.arg1 != local_id {
            return Err("ADB sync servisi açılamadı.".to_string());
        }
        let remote_id = pkt.arg0;

        // SEND <len><path,mode>
        let spec = format!("{remote_path},{mode}");
        let mut header = Vec::with_capacity(8 + spec.len());
        header.extend_from_slice(b"SEND");
        header.extend_from_slice(&(spec.len() as u32).to_le_bytes());
        header.extend_from_slice(spec.as_bytes());
        send_packet(&mut self.stream, CMD_WRTE, local_id, remote_id, &header).await?;
        let ack = recv_packet(&mut self.stream, IO_TIMEOUT_MS).await?;
        if ack.command != CMD_OKAY {
            return Err("ADB sync SEND onayı alınamadı.".to_string());
        }

        // DATA chunks (max 64KB each)
        for chunk in data.chunks(60 * 1024) {
            let mut frame = Vec::with_capacity(8 + chunk.len());
            frame.extend_from_slice(b"DATA");
            frame.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            frame.extend_from_slice(chunk);
            send_packet(&mut self.stream, CMD_WRTE, local_id, remote_id, &frame).await?;
            let ack = recv_packet(&mut self.stream, IO_TIMEOUT_MS).await?;
            if ack.command != CMD_OKAY {
                return Err("ADB sync DATA akışı kesildi.".to_string());
            }
        }

        // DONE <mtime>
        let mtime = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as u32)
            .unwrap_or(0);
        let mut done = Vec::with_capacity(8);
        done.extend_from_slice(b"DONE");
        done.extend_from_slice(&mtime.to_le_bytes());
        send_packet(&mut self.stream, CMD_WRTE, local_id, remote_id, &done).await?;

        // Wait for OKAY/FAIL from sync service
        let mut resp_buf = Vec::new();
        loop {
            let pkt = recv_packet(&mut self.stream, IO_TIMEOUT_MS).await?;
            match pkt.command {
                CMD_OKAY => {}
                CMD_WRTE => {
                    resp_buf.extend_from_slice(&pkt.data);
                    send_packet(&mut self.stream, CMD_OKAY, local_id, remote_id, &[]).await?;
                    if resp_buf.len() >= 8 {
                        break;
                    }
                }
                CMD_CLSE => break,
                _ => {}
            }
        }
        let _ = send_packet(&mut self.stream, CMD_CLSE, local_id, remote_id, &[]).await;

        if resp_buf.starts_with(b"OKAY") {
            Ok(())
        } else if resp_buf.starts_with(b"FAIL") {
            let msg = String::from_utf8_lossy(resp_buf.get(8..).unwrap_or(&[])).to_string();
            Err(format!("Dosya yükleme hatası: {msg}"))
        } else {
            Err("ADB sync beklenmeyen yanıt döndü.".to_string())
        }
    }
}

pub async fn probe_adb_banner(
    host: &str,
    port: u16,
    timeout_ms: u64,
) -> Result<(u64, AdbBanner), String> {
    let target = format_target(host, port);
    let started = std::time::Instant::now();
    let mut stream = timeout(Duration::from_millis(timeout_ms), TcpStream::connect(&target))
        .await
        .map_err(|_| "Zaman aşımı".to_string())?
        .map_err(|e| e.to_string())?;
    let latency = started.elapsed().as_millis() as u64;

    send_packet(
        &mut stream,
        CMD_CNXN,
        ADB_VERSION,
        ADB_MAXDATA,
        b"host::droidremote-probe\0",
    )
    .await?;

    let pkt = recv_packet(&mut stream, timeout_ms).await?;
    let banner = match pkt.command {
        CMD_CNXN => parse_banner(&pkt.data),
        CMD_AUTH => AdbBanner {
            model: Some("Android (Auth Required)".to_string()),
            name: None,
            device: None,
        },
        _ => return Err("ADB değil".to_string()),
    };

    Ok((latency, banner))
}

pub async fn fetch_device_info(
    host: &str,
    port: u16,
    key_dir: Option<&PathBuf>,
) -> Result<DeviceInfo, String> {
    let mut conn = AdbConnection::connect(host, port, key_dir).await?;
    let script = concat!(
        "echo MODEL=$(getprop ro.product.model);",
        "echo MFR=$(getprop ro.product.manufacturer);",
        "echo DEV=$(getprop ro.product.device);",
        "echo VER=$(getprop ro.build.version.release);",
        "echo SDK=$(getprop ro.build.version.sdk);",
        "echo BLD=$(getprop ro.build.display.id);",
        "echo WMSIZE=$(wm size | head -n 1);",
        "echo DF=$(df -h /data 2>/dev/null | tail -n 1);",
        "echo MEM=$(grep -E 'MemTotal|MemAvailable' /proc/meminfo | tr '\\n' ';');",
        "echo FG=$(dumpsys activity activities 2>/dev/null | grep -E 'mResumedActivity|topResumedActivity' | head -n 1);",
        "echo UP=$(uptime -p 2>/dev/null || uptime);"
    );
    let raw = conn.shell(script).await?;
    let mut map: HashMap<&str, String> = HashMap::new();
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.trim(), v.trim().to_string());
        }
    }

    let (width, height) = parse_wm_size(map.get("WMSIZE").map(String::as_str).unwrap_or(""));
    let df_clean = format_df(map.get("DF").map(String::as_str).unwrap_or(""));
    let mem_clean = format_mem(map.get("MEM").map(String::as_str).unwrap_or(""));
    let fg_clean = format_fg(map.get("FG").map(String::as_str).unwrap_or(""));

    Ok(DeviceInfo {
        model: map.get("MODEL").cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| "Android".into()),
        manufacturer: map.get("MFR").cloned().unwrap_or_default(),
        device: map.get("DEV").cloned().unwrap_or_default(),
        android_version: map.get("VER").cloned().unwrap_or_else(|| "?".into()),
        sdk_version: map.get("SDK").cloned().unwrap_or_default(),
        build_id: map.get("BLD").cloned().unwrap_or_default(),
        width,
        height,
        ip_address: host.to_string(),
        storage_summary: df_clean,
        memory_summary: mem_clean,
        foreground_app: fg_clean,
        uptime: map.get("UP").cloned().unwrap_or_default(),
    })
}

fn parse_wm_size(raw: &str) -> (u32, u32) {
    if let Some(dims) = raw.split(':').nth(1) {
        if let Some((w, h)) = dims.trim().split_once('x') {
            if let (Ok(wi), Ok(hi)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>()) {
                return (wi, hi);
            }
        }
    }
    (1920, 1080)
}

fn format_df(raw: &str) -> String {
    let cols: Vec<&str> = raw.split_whitespace().collect();
    if cols.len() >= 5 {
        format!("{} / {} ({})", cols[2], cols[1], cols[4])
    } else {
        raw.to_string()
    }
}

fn format_mem(raw: &str) -> String {
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for part in raw.split(';') {
        if part.contains("MemTotal") {
            total_kb = part
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if part.contains("MemAvailable") {
            avail_kb = part
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    if total_kb > 0 {
        let used_mb = total_kb.saturating_sub(avail_kb) / 1024;
        let total_mb = total_kb / 1024;
        format!("{used_mb} MB / {total_mb} MB")
    } else {
        "-".to_string()
    }
}

fn format_fg(raw: &str) -> String {
    for token in raw.split_whitespace() {
        if token.contains('/') && token.contains('.') {
            return token.trim_end_matches('}').to_string();
        }
    }
    "-".to_string()
}

pub async fn list_apps(
    host: &str,
    port: u16,
    include_system: bool,
    key_dir: Option<&PathBuf>,
) -> Result<Vec<AppEntry>, String> {
    let mut conn = AdbConnection::connect(host, port, key_dir).await?;
    let user_raw = conn.shell("pm list packages -3").await?;
    let mut user_set = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for line in user_raw.lines() {
        if let Some(pkg) = line.strip_prefix("package:") {
            let pkg = pkg.trim().to_string();
            if !pkg.is_empty() && user_set.insert(pkg.clone()) {
                apps.push(AppEntry {
                    package_name: pkg,
                    is_system: false,
                });
            }
        }
    }

    if include_system {
        let sys_raw = conn.shell("pm list packages -s").await?;
        for line in sys_raw.lines() {
            if let Some(pkg) = line.strip_prefix("package:") {
                let pkg = pkg.trim().to_string();
                if !pkg.is_empty() && !user_set.contains(&pkg) {
                    apps.push(AppEntry {
                        package_name: pkg,
                        is_system: true,
                    });
                }
            }
        }
    }

    apps.sort_by(|a, b| a.package_name.cmp(&b.package_name));
    Ok(apps)
}

pub fn escape_android_input_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for ch in input.chars() {
        match ch {
            ' ' => out.push_str("%s"),
            '\\' | '"' | '\'' | '&' | ';' | '|' | '(' | ')' | '<' | '>' | '$' | '`' | '*'
            | '?' | '[' | ']' | '{' | '}' | '#' | '~' | '!' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_escape_android_input_text() {
        assert_eq!(escape_android_input_text("hello world"), "hello%sworld");
        assert_eq!(escape_android_input_text("a&b;c"), "a\\&b\\;c");
    }

    #[test]
    fn test_parse_wm_size() {
        assert_eq!(parse_wm_size("Physical size: 3840x2160"), (3840, 2160));
        assert_eq!(parse_wm_size("bad"), (1920, 1080));
    }

    #[test]
    fn test_encode_android_pubkey() {
        let mut rng = OsRng;
        let key = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let encoded = encode_android_pubkey(&key);
        let text = String::from_utf8(encoded).unwrap();
        assert!(text.ends_with(" droidremote@desktop\0"));
        let b64_part = text.split(' ').next().unwrap();
        let raw = B64.decode(b64_part).unwrap();
        assert_eq!(raw.len(), 524);
    }
}
