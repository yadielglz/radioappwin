use base64::Engine as _;
use mp3lame_encoder::{Bitrate, Builder, FlushNoGap, InterleavedPcm, Quality};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::models::{AppVersionInfo, StreamConfig, StreamServerType};
use crate::services::log::{log_error, log_info, log_warn};

pub type StreamFailedCallback = Arc<dyn Fn(String) + Send + Sync>;

/// Live Icecast2 & SHOUTcast v1/v2 MP3 broadcast encoder and publisher using bundled libmp3lame.
pub struct StreamingService {
    connected: Arc<AtomicBool>,
    bytes_sent: Arc<AtomicU64>,
    last_write_epoch_ms: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    config: Mutex<Option<StreamConfig>>,
    tx: Mutex<Option<SyncSender<Vec<u8>>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    on_failed: Mutex<Option<StreamFailedCallback>>,
}

impl Default for StreamingService {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamingService {
    pub fn new() -> Self {
        Self {
            connected: Arc::new(AtomicBool::new(false)),
            bytes_sent: Arc::new(AtomicU64::new(0)),
            last_write_epoch_ms: Arc::new(AtomicU64::new(0)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            config: Mutex::new(None),
            tx: Mutex::new(None),
            worker: Mutex::new(None),
            on_failed: Mutex::new(None),
        }
    }

    pub fn set_on_failed(&self, cb: StreamFailedCallback) {
        *self.on_failed.lock().unwrap() = Some(cb);
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn bytes_sent(&self) -> u64 {
        self.bytes_sent.load(Ordering::Relaxed)
    }

    pub fn test_connection(config: &StreamConfig) -> (bool, String) {
        let addr_str = format!("{}:{}", config.host.trim(), config.port);
        match connect_tcp_with_timeout(&addr_str, Duration::from_secs(8)) {
            Ok(_) => (
                true,
                format!(
                    "TCP reachable on {}:{} ({:?}). Ready to broadcast.",
                    config.host, config.port, config.server_type
                ),
            ),
            Err(e) => (false, format!("Connection test failed: {e}")),
        }
    }

    pub fn connect(&self, config: StreamConfig) -> Result<(), String> {
        self.disconnect();
        let addr_str = format!("{}:{}", config.host.trim(), config.port);
        let mut stream = connect_tcp_with_timeout(&addr_str, Duration::from_secs(15))?;
        configure_tcp(&stream);

        match config.server_type {
            StreamServerType::Icecast => connect_icecast(&config, &mut stream)?,
            StreamServerType::Shoutcast => {
                stream = connect_shoutcast(&config, stream)?;
            }
        }

        self.bytes_sent.store(0, Ordering::SeqCst);
        self.last_write_epoch_ms.store(0, Ordering::SeqCst);
        self.stop_flag.store(false, Ordering::SeqCst);
        self.connected.store(true, Ordering::SeqCst);
        *self.config.lock().unwrap() = Some(config.clone());

        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(64);
        *self.tx.lock().unwrap() = Some(tx);

        let connected_ref = Arc::clone(&self.connected);
        let bytes_ref = Arc::clone(&self.bytes_sent);
        let write_ts_ref = Arc::clone(&self.last_write_epoch_ms);
        let stop_ref = Arc::clone(&self.stop_flag);
        let on_failed = self.on_failed.lock().unwrap().clone();
        let bitrate = config.bitrate;

        let handle = thread::Builder::new()
            .name("RadioApp.Mp3BroadcastEncoder".to_string())
            .spawn(move || {
                if let Err(err) = run_mp3_publish_loop(
                    stream,
                    bitrate,
                    rx,
                    &stop_ref,
                    &bytes_ref,
                    &write_ts_ref,
                ) {
                    if !stop_ref.load(Ordering::SeqCst) {
                        log_error("Stream", &format!("Encoder/publish loop terminated: {err}"));
                        connected_ref.store(false, Ordering::SeqCst);
                        if let Some(cb) = on_failed {
                            cb(err);
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed spawning MP3 encoder thread: {e}"))?;

        *self.worker.lock().unwrap() = Some(handle);
        log_info(
            "Stream",
            &format!(
                "Connected to {:?} {}:{}{} @ {} kbps",
                config.server_type,
                config.host,
                config.port,
                config.full_path(),
                config.bitrate
            ),
        );
        Ok(())
    }

    pub fn enqueue_program_output(&self, pcm_bytes: &[u8]) {
        if !self.is_connected() || pcm_bytes.is_empty() {
            return;
        }
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.try_send(pcm_bytes.to_vec());
        }
    }

    pub fn update_metadata(&self, config: &StreamConfig, song_text: &str) {
        if !self.is_connected() || !config.push_track_metadata || song_text.trim().is_empty() {
            return;
        }
        let cfg = config.clone();
        let song = song_text.trim().to_string();
        thread::spawn(move || {
            let client = match reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(5))
                .user_agent(format!("RadioApp/{} (Mozilla)", AppVersionInfo::VERSION))
                .build()
            {
                Ok(c) => c,
                Err(_) => return,
            };

            let encoded_song = percent_encode(&song);
            let req = match cfg.server_type {
                StreamServerType::Icecast => {
                    let mount = percent_encode(&cfg.full_path());
                    let url = format!(
                        "http://{}:{}/admin/metadata?mode=updinfo&mount={mount}&song={encoded_song}",
                        cfg.host, cfg.port
                    );
                    let auth = base64::engine::general_purpose::STANDARD
                        .encode(format!("{}:{}", cfg.username, cfg.password));
                    client.get(url).header("Authorization", format!("Basic {auth}"))
                }
                StreamServerType::Shoutcast => {
                    let pass = percent_encode(&cfg.password);
                    let sid_part = if cfg.shoutcast_stream_id > 0 {
                        format!("&sid={}", cfg.shoutcast_stream_id)
                    } else {
                        String::new()
                    };
                    let url = format!(
                        "http://{}:{}/admin.cgi?mode=updinfo&pass={pass}{sid_part}&song={encoded_song}",
                        cfg.host, cfg.port
                    );
                    client.get(url)
                }
            };

            match req.send() {
                Ok(resp) if !resp.status().is_success() => {
                    log_warn(
                        "StreamMeta",
                        &format!("Metadata update returned HTTP {}", resp.status().as_u16()),
                    );
                }
                Err(e) => {
                    log_warn("StreamMeta", &format!("Metadata update skipped: {e}"));
                }
                _ => {}
            }
        });
    }

    pub fn connection_summary(&self) -> String {
        if !self.is_connected() {
            return "Disconnected".to_string();
        }
        let last_ms = self.last_write_epoch_ms.load(Ordering::Relaxed);
        if last_ms == 0 {
            return "Connected; starting encoder...".to_string();
        }
        let now_ms = current_epoch_ms();
        let secs_since = now_ms.saturating_sub(last_ms) as f64 / 1000.0;
        let mb = self.bytes_sent() as f64 / 1_048_576.0;
        let br = self
            .config
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| c.bitrate)
            .unwrap_or(128);
        if secs_since >= 15.0 {
            format!("Stalled — no write for {secs_since:.0}s ({mb:.1} MB)")
        } else {
            format!("LIVE • {mb:.1} MB sent ({br} kbps)")
        }
    }

    pub fn disconnect(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.connected.store(false, Ordering::SeqCst);
        let _ = self.tx.lock().unwrap().take();
        if let Some(handle) = self.worker.lock().unwrap().take() {
            if handle.thread().id() != thread::current().id() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for StreamingService {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn map_lame_bitrate(kbps: u16) -> Bitrate {
    match kbps {
        0..=48 => Bitrate::Kbps48,
        49..=64 => Bitrate::Kbps64,
        65..=96 => Bitrate::Kbps96,
        97..=112 => Bitrate::Kbps112,
        113..=128 => Bitrate::Kbps128,
        129..=160 => Bitrate::Kbps160,
        161..=192 => Bitrate::Kbps192,
        193..=256 => Bitrate::Kbps256,
        _ => Bitrate::Kbps320,
    }
}

fn run_mp3_publish_loop(
    mut stream: TcpStream,
    bitrate_kbps: u16,
    rx: mpsc::Receiver<Vec<u8>>,
    stop_flag: &AtomicBool,
    bytes_sent: &AtomicU64,
    last_write_epoch_ms: &AtomicU64,
) -> Result<(), String> {
    let mut mp3_builder =
        Builder::new().ok_or_else(|| "Failed to allocate LAME MP3 encoder".to_string())?;
    mp3_builder
        .set_num_channels(2)
        .map_err(|e| format!("LAME channels error: {e:?}"))?;
    mp3_builder
        .set_sample_rate(44_100)
        .map_err(|e| format!("LAME sample rate error: {e:?}"))?;
    mp3_builder
        .set_brate(map_lame_bitrate(bitrate_kbps))
        .map_err(|e| format!("LAME bitrate error: {e:?}"))?;
    mp3_builder
        .set_quality(Quality::Good)
        .map_err(|e| format!("LAME quality error: {e:?}"))?;

    let mut encoder = mp3_builder
        .build()
        .map_err(|e| format!("LAME build error: {e:?}"))?;

    // 100ms silence fallback chunk: 4410 frames * 2 ch * 2 bytes = 17640 bytes
    let silence_pcm = vec![0u8; 4410 * 2 * 2];
    let mut mp3_out = Vec::<u8>::with_capacity(32768);
    let mut pcm_i16 = Vec::<i16>::with_capacity(16384);

    while !stop_flag.load(Ordering::SeqCst) {
        let pcm_bytes = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(data) => data,
            Err(mpsc::RecvTimeoutError::Timeout) => silence_pcm.clone(),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        pcm_i16.clear();
        for chunk in pcm_bytes.chunks_exact(2) {
            pcm_i16.push(i16::from_le_bytes([chunk[0], chunk[1]]));
        }
        if pcm_i16.is_empty() {
            continue;
        }

        let input = InterleavedPcm(&pcm_i16);
        let needed = mp3lame_encoder::max_required_buffer_size(pcm_i16.len() / 2);
        mp3_out.clear();
        mp3_out.reserve(needed);

        let encoded_len = encoder
            .encode(input, mp3_out.spare_capacity_mut())
            .map_err(|e| format!("LAME encode error: {e:?}"))?;
        // SAFETY: `encoder.encode` initialized `encoded_len` bytes in spare_capacity_mut.
        unsafe { mp3_out.set_len(encoded_len) };

        if encoded_len > 0 {
            stream
                .write_all(&mp3_out[..encoded_len])
                .map_err(|e| format!("Stream socket write failed: {e}"))?;
            bytes_sent.fetch_add(encoded_len as u64, Ordering::Relaxed);
            last_write_epoch_ms.store(current_epoch_ms(), Ordering::Relaxed);
        }
    }

    mp3_out.clear();
    mp3_out.reserve(8192);
    if let Ok(flushed) = encoder.flush::<FlushNoGap>(mp3_out.spare_capacity_mut()) {
        unsafe { mp3_out.set_len(flushed) };
        if flushed > 0 {
            let _ = stream.write_all(&mp3_out[..flushed]);
        }
    }
    Ok(())
}

fn connect_tcp_with_timeout(addr: &str, timeout: Duration) -> Result<TcpStream, String> {
    let sock_addr = addr
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for '{addr}': {e}"))?
        .next()
        .ok_or_else(|| format!("No IP address resolved for '{addr}'"))?;
    TcpStream::connect_timeout(&sock_addr, timeout)
        .map_err(|e| format!("Could not connect to {addr}: {e}"))
}

fn configure_tcp(stream: &TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
}

fn connect_icecast(config: &StreamConfig, stream: &mut TcpStream) -> Result<(), String> {
    let mount = config.full_path();
    if mount == "/" {
        return Err("Icecast mount cannot be blank. Use a mount such as /radio.".to_string());
    }
    let auth = base64::engine::general_purpose::STANDARD
        .encode(format!("{}:{}", config.username, config.password));
    let name = sanitize_header(&config.station_name, "RadioApp Studio");
    let genre = sanitize_header(&config.station_genre, "Radio");
    let url = sanitize_header(&config.station_url, "https://radioapp.local");
    let desc = sanitize_header(&config.station_description, "Live Broadcast");

    let req = format!(
        "SOURCE {mount} ICE/1.0\r\n\
         Authorization: Basic {auth}\r\n\
         Content-Type: audio/mpeg\r\n\
         Ice-Public: 1\r\n\
         Ice-Name: {name}\r\n\
         Ice-Genre: {genre}\r\n\
         Ice-URL: {url}\r\n\
         Ice-Description: {desc}\r\n\
         Ice-Bitrate: {}\r\n\
         User-Agent: RadioApp/{}\r\n\r\n",
        config.bitrate,
        AppVersionInfo::VERSION
    );

    stream
        .write_all(req.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("Failed sending Icecast login: {e}"))?;

    let resp = read_http_response(stream)?;
    if !is_accepted_response(&resp) {
        return Err(format!(
            "Icecast rejected the source connection: {}",
            first_line(&resp)
        ));
    }
    Ok(())
}

fn connect_shoutcast(
    config: &StreamConfig,
    mut stream: TcpStream,
) -> Result<TcpStream, String> {
    if config.shoutcast_stream_id <= 0 {
        let (ok, resp) = try_shoutcast_login(&mut stream, &config.password, config)?;
        if ok {
            return Ok(stream);
        }
        return Err(format!(
            "SHOUTcast rejected source login (plain password): {}",
            first_line(&resp)
        ));
    }

    let v2_pass = format!("{}#{}", config.password, config.shoutcast_stream_id);
    let (ok, _) = try_shoutcast_login(&mut stream, &v2_pass, config)?;
    if ok {
        return Ok(stream);
    }

    drop(stream);
    let addr = format!("{}:{}", config.host.trim(), config.port);
    let mut retry = connect_tcp_with_timeout(&addr, Duration::from_secs(15))?;
    configure_tcp(&retry);
    let (ok2, resp2) = try_shoutcast_login(&mut retry, &config.password, config)?;
    if ok2 {
        return Ok(retry);
    }
    Err(format!(
        "SHOUTcast rejected source login (tried stream ID #{} and plain password): {}",
        config.shoutcast_stream_id,
        first_line(&resp2)
    ))
}

fn try_shoutcast_login(
    stream: &mut TcpStream,
    login_pass: &str,
    config: &StreamConfig,
) -> Result<(bool, String), String> {
    stream
        .write_all(format!("{login_pass}\r\n").as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("SHOUTcast write failed: {e}"))?;

    let mut buf = [0u8; 1];
    let mut resp = String::new();
    while resp.len() < 1024 {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {
                resp.push(buf[0] as char);
                let low = resp.to_ascii_lowercase();
                if resp.contains('\n')
                    || low.contains("ok")
                    || low.contains("invalid")
                    || low.contains("bad")
                {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    if !resp.to_ascii_lowercase().contains("ok") {
        return Ok((false, resp));
    }

    let name = sanitize_header(&config.station_name, "RadioApp Studio");
    let genre = sanitize_header(&config.station_genre, "Radio");
    let url = sanitize_header(&config.station_url, "https://radioapp.local");
    let headers = format!(
        "icy-name:{name}\r\n\
         icy-genre:{genre}\r\n\
         icy-pub:1\r\n\
         icy-br:{}\r\n\
         icy-url:{url}\r\n\
         content-type:audio/mpeg\r\n\r\n",
        config.bitrate
    );
    stream
        .write_all(headers.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("SHOUTcast headers write failed: {e}"))?;
    Ok((true, resp))
}

fn read_http_response(stream: &mut TcpStream) -> Result<String, String> {
    let mut buf = [0u8; 1024];
    let mut out = String::new();
    while out.len() < 4096 {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.push_str(&String::from_utf8_lossy(&buf[..n]));
                if out.contains("\r\n\r\n") || out.contains("\n\n") {
                    break;
                }
            }
            Err(e) => {
                if out.is_empty() {
                    return Err(format!("Server did not respond to source login: {e}"));
                }
                break;
            }
        }
    }
    Ok(out)
}

fn is_accepted_response(resp: &str) -> bool {
    let line = first_line(resp);
    line.contains(" 200 ") || line.ends_with(" 200") || line.to_ascii_lowercase().contains("ok")
}

fn first_line(resp: &str) -> &str {
    resp.lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim())
        .unwrap_or("no response from server")
}

fn sanitize_header(val: &str, fallback: &str) -> String {
    let cleaned = val.replace(['\r', '\n'], " ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
