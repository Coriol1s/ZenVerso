//! FileSync: embedded Rust HTTP/1.1 wireless file manager for browsing and
//! uploading files to `/mnt/us` (or `VERSO_STORAGE` in the simulator) from an
//! iPad or computer browser.
//!
//! Strictly refuses any write, upload, rename, or delete touching protected
//! system/jailbreak/KOReader paths (`kmc/`, `libkh/`, `privesc_marker`,
//! `JAILBROKEN`, `koreader/`, `ZenReader.sh`, `KOReader.sh`,
//! `documents/Downloads/`). Inhibits idle sleep while active.
use crate::lock::MutexExt;
use crate::platform::{Waker, awake, wifi};
use crate::store::Store;
use crate::transfer::http::{self, Method, Request};
use crate::zen::sources;
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 8080;
const MAX_UPLOAD: u64 = 512 * 1024 * 1024;
const KEEP_AWAKE_INTERVAL: Duration = Duration::from_secs(30);

/// Top-level or nested paths inside `/mnt/us` that FileSync must NEVER modify,
/// overwrite, rename, or delete.
pub const PROTECTED_PREFIXES: [&str; 8] =
    ["kmc", "libkh", "privesc_marker", "JAILBROKEN", "koreader", "ZenReader.sh", "KOReader.sh", "documents/Downloads"];

/// Returns true if `rel` (slash-separated path relative to `/mnt/us`) falls
/// inside any protected path.
pub fn is_protected(rel: &str) -> bool {
    let norm = rel.trim_matches('/');
    if norm.is_empty() {
        return false;
    }
    PROTECTED_PREFIXES.iter().any(|p| {
        norm.eq_ignore_ascii_case(p)
            || norm
                .get(..p.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(p) && norm.as_bytes().get(p.len()) == Some(&b'/'))
    })
}

/// Validates and resolves a client-provided relative path under `root`, rejecting
/// `..` traversal, absolute paths, and NUL bytes.
pub fn resolve_path(root: &Path, raw_rel: &str) -> Result<(PathBuf, String)> {
    ensure!(!raw_rel.contains('\0'), "invalid path");
    let mut clean_parts = Vec::new();
    for comp in Path::new(raw_rel.trim_start_matches('/')).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                ensure!(!s.is_empty() && s != "." && s != "..", "invalid path segment");
                clean_parts.push(s.into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("path traversal is not allowed");
            }
        }
    }
    let rel = clean_parts.join("/");
    let full = if rel.is_empty() { root.to_path_buf() } else { root.join(&rel) };
    Ok((full, rel))
}

#[derive(Clone, Debug, Default)]
pub struct FileSyncStatus {
    pub running: bool,
    pub url: Option<String>,
    pub port: u16,
    pub error: Option<String>,
    pub log: Vec<String>,
}

pub struct FileSyncServer {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<FileSyncStatus>>,
    #[allow(dead_code)] // read on kindle/kobo to close the firewall port
    port: u16,
    _wifi_hold: wifi::Hold,
    join: Option<JoinHandle<()>>,
}

impl FileSyncServer {
    pub fn start(store: &Store, waker: Waker) -> Self {
        let root = crate::store::storage_root().unwrap_or_else(|| store.root());
        let wifi_keeper = store.wifi();
        let wifi_hold = wifi_keeper.hold("filesync");
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(FileSyncStatus::default()));

        let listener = TcpListener::bind(("0.0.0.0", DEFAULT_PORT)).or_else(|_| TcpListener::bind(("0.0.0.0", 0)));

        let (listener, port) = match listener {
            Ok(l) => {
                let port = l.local_addr().map(|a| a.port()).unwrap_or(DEFAULT_PORT);
                let _ = l.set_nonblocking(true);
                (Some(l), port)
            }
            Err(e) => {
                status.lock_unpoisoned().error = Some(format!("Couldn't start server: {e}"));
                (None, 0)
            }
        };

        #[cfg(any(feature = "kindle", feature = "kobo"))]
        if port > 0 {
            crate::platform::firewall::set(port, true);
        }

        let stop_bg = stop.clone();
        let status_bg = status.clone();
        let waker_bg = waker.clone();
        let join = listener.and_then(|listener| {
            std::thread::Builder::new()
                .name("zen-filesync".into())
                .spawn(move || {
                    // Wait briefly for a real LAN Wi-Fi IP (never show bogus 127.0.0.1 QR!).
                    let Some(ip) = wait_for_ip(&stop_bg, Duration::from_secs(12)) else {
                        let mut st = status_bg.lock_unpoisoned();
                        st.running = false;
                        st.error = Some("No Wi-Fi IP found — connect to Wi-Fi and reopen FileSync".to_owned());
                        drop(st);
                        waker_bg.wake();
                        return;
                    };
                    let url = format!("http://{ip}:{port}");
                    {
                        let mut st = status_bg.lock_unpoisoned();
                        st.running = true;
                        st.port = port;
                        st.url = Some(url.clone());
                        st.log.insert(0, format!("Listening on {url}"));
                    }
                    waker_bg.wake();

                    let _ = awake::postpone_sleep();
                    let mut last_awake = Instant::now();

                    while !stop_bg.load(Ordering::Relaxed) {
                        if last_awake.elapsed() >= KEEP_AWAKE_INTERVAL {
                            let _ = awake::postpone_sleep();
                            last_awake = Instant::now();
                        }
                        match listener.accept() {
                            Ok((stream, addr)) => {
                                let root = root.clone();
                                let stop_conn = stop_bg.clone();
                                let status_conn = status_bg.clone();
                                let waker_conn = waker_bg.clone();
                                let _ = std::thread::Builder::new().name("zen-fs-req".into()).spawn(move || {
                                    handle_connection(stream, addr, &root, &stop_conn, &status_conn, &waker_conn);
                                });
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(80));
                            }
                            Err(_) => {
                                std::thread::sleep(Duration::from_millis(120));
                            }
                        }
                    }
                    status_bg.lock_unpoisoned().running = false;
                    waker_bg.wake();
                })
                .ok()
        });

        Self { stop, status, port, _wifi_hold: wifi_hold, join }
    }

    pub fn snapshot(&self) -> FileSyncStatus {
        self.status.lock_unpoisoned().clone()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        #[cfg(any(feature = "kindle", feature = "kobo"))]
        if self.port > 0 {
            crate::platform::firewall::set(self.port, false);
            self.port = 0;
        }
    }
}

impl Drop for FileSyncServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn wait_for_ip(stop: &AtomicBool, wait: Duration) -> Option<Ipv4Addr> {
    let deadline = Instant::now() + wait;
    while !stop.load(Ordering::Relaxed) {
        if let Some(ip) = detect_local_ip() {
            return Some(ip);
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    None
}

fn detect_local_ip() -> Option<Ipv4Addr> {
    #[cfg(any(feature = "kindle", feature = "kobo"))]
    if let Some(ip) = wifi::address() {
        return Some(ip);
    }
    // Works cross-platform without opening real outbound traffic.
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
        _ => None,
    }
}

fn push_log(status: &Arc<Mutex<FileSyncStatus>>, waker: &Waker, line: String) {
    let mut st = status.lock_unpoisoned();
    st.log.insert(0, line);
    st.log.truncate(40);
    drop(st);
    waker.wake();
}

fn handle_connection(
    mut stream: TcpStream,
    addr: SocketAddr,
    root: &Path,
    stop: &AtomicBool,
    status: &Arc<Mutex<FileSyncStatus>>,
    waker: &Waker,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let (mut req, leftover) = match read_request_head(&mut stream) {
        Ok(Some(pair)) => pair,
        Ok(None) => return,
        Err((code, msg)) => {
            let _ = send_error(&mut stream, code, msg);
            return;
        }
    };
    req.client = addr.ip();

    match (req.method, req.path.as_str()) {
        (Method::Get, "/") => {
            let _ = send_response(&mut stream, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes());
        }
        (Method::Get, "/api/list") => {
            let raw = req.param("path").unwrap_or_default();
            match list_dir_json(root, &raw) {
                Ok(body) => {
                    let _ = send_response(&mut stream, 200, "application/json", body.as_bytes());
                }
                Err(e) => {
                    let _ = send_error(&mut stream, 400, &e.to_string());
                }
            }
        }
        (Method::Get, "/api/download") => {
            let raw = req.param("path").unwrap_or_default();
            match resolve_path(root, &raw) {
                Ok((full, _)) if full.is_file() => {
                    let raw_name = full.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let ascii_name: String = raw_name
                        .chars()
                        .map(|c| if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | ';') { c } else { '_' })
                        .collect();
                    let utf8_name =
                        percent_encoding::utf8_percent_encode(&raw_name, percent_encoding::NON_ALPHANUMERIC)
                            .to_string();
                    match std::fs::File::open(&full).and_then(|f| f.metadata().map(|m| (f, m.len()))) {
                        Ok((mut file, len)) => {
                            let head = format!(
                                "HTTP/1.1 200 OK\r\n\
                                 Content-Type: application/octet-stream\r\n\
                                 Content-Length: {len}\r\n\
                                 Connection: close\r\n\
                                 Content-Disposition: attachment; filename=\"{ascii_name}\"; filename*=UTF-8''{utf8_name}\r\n\r\n"
                            );
                            if stream.write_all(head.as_bytes()).is_ok()
                                && std::io::copy(&mut file, &mut stream).is_ok()
                                && stream.flush().is_ok()
                            {
                                push_log(status, waker, format!("Downloaded {raw_name}"));
                            }
                        }
                        Err(_) => {
                            let _ = send_error(&mut stream, 500, "Couldn't read file");
                        }
                    }
                }
                _ => {
                    let _ = send_error(&mut stream, 404, "File not found");
                }
            }
        }
        (Method::Post | Method::Put, "/api/upload") => {
            let dir_param = req.param("dir").unwrap_or_default();
            let name_param = req.param("name").unwrap_or_default();
            match handle_upload(&mut stream, &req, &leftover, root, &dir_param, &name_param, stop) {
                Ok(rel) => {
                    if is_book_ext(&rel) {
                        sources::mark_arrived();
                    }
                    push_log(status, waker, format!("Uploaded {rel}"));
                    let body = serde_json::json!({ "ok": true, "path": rel }).to_string();
                    let _ = send_response(&mut stream, 200, "application/json", body.as_bytes());
                }
                Err(e) => {
                    let _ = send_error(&mut stream, 400, &e.to_string());
                }
            }
        }
        (Method::Post, "/api/mkdir") => {
            let raw = req.param("path").unwrap_or_default();
            match create_dir(root, &raw) {
                Ok(rel) => {
                    push_log(status, waker, format!("Created folder {rel}"));
                    let _ = send_response(&mut stream, 200, "application/json", br#"{"ok":true}"#);
                }
                Err(e) => {
                    let _ = send_error(&mut stream, 400, &e.to_string());
                }
            }
        }
        (Method::Delete | Method::Post, "/api/delete") => {
            let raw = req.param("path").unwrap_or_default();
            match delete_entry(root, &raw) {
                Ok(rel) => {
                    push_log(status, waker, format!("Deleted {rel}"));
                    let _ = send_response(&mut stream, 200, "application/json", br#"{"ok":true}"#);
                }
                Err(e) => {
                    let _ = send_error(&mut stream, 403, &e.to_string());
                }
            }
        }
        (Method::Post, "/api/rename") => {
            let from = req.param("from").unwrap_or_default();
            let to = req.param("to").unwrap_or_default();
            match rename_entry(root, &from, &to) {
                Ok((f, t)) => {
                    push_log(status, waker, format!("Renamed {f} → {t}"));
                    let _ = send_response(&mut stream, 200, "application/json", br#"{"ok":true}"#);
                }
                Err(e) => {
                    let _ = send_error(&mut stream, 403, &e.to_string());
                }
            }
        }
        _ => {
            let _ = send_error(&mut stream, 404, "Not found");
        }
    }
}

type HeadResult = std::result::Result<Option<(Request, Vec<u8>)>, (u16, &'static str)>;

fn read_request_head(stream: &mut TcpStream) -> HeadResult {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        let Ok(n) = stream.read(&mut chunk) else { return Ok(None) };
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = &buf[..pos + 4];
            let leftover = buf[pos + 4..].to_vec();
            return match http::parse_head(head) {
                Ok(req) => Ok(Some((req, leftover))),
                Err(_) => Err((400, "Bad HTTP request")),
            };
        }
        if buf.len() > http::MAX_HEAD {
            return Err((400, "HTTP header too large"));
        }
    }
}

fn list_dir_json(root: &Path, raw_rel: &str) -> Result<String> {
    let (dir, rel) = resolve_path(root, raw_rel)?;
    ensure!(dir.is_dir(), "not a directory");
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&dir)? {
        let Ok(entry) = item else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let size = meta.as_ref().map_or(0, |m| if m.is_file() { m.len() } else { 0 });
        entries.push(serde_json::json!({
            "name": name,
            "path": child_rel,
            "is_dir": is_dir,
            "size": size,
            "protected": touches_protected_tree(&child_rel),
        }));
    }
    entries.sort_by(|a, b| {
        let ad = a["is_dir"].as_bool().unwrap_or(false);
        let bd = b["is_dir"].as_bool().unwrap_or(false);
        let an = a["name"].as_str().unwrap_or("").to_lowercase();
        let bn = b["name"].as_str().unwrap_or("").to_lowercase();
        bd.cmp(&ad).then(an.cmp(&bn))
    });
    Ok(serde_json::json!({ "path": rel, "protected": is_protected(&rel), "entries": entries }).to_string())
}

fn create_dir(root: &Path, raw_rel: &str) -> Result<String> {
    let (full, rel) = resolve_path(root, raw_rel)?;
    ensure!(!rel.is_empty(), "folder name required");
    ensure!(!is_protected(&rel), "cannot modify protected Kindle path");
    std::fs::create_dir_all(&full)?;
    Ok(rel)
}

fn touches_protected_tree(rel: &str) -> bool {
    if is_protected(rel) {
        return true;
    }
    let norm = rel.trim_matches('/');
    !norm.is_empty()
        && PROTECTED_PREFIXES.iter().any(|p| {
            p.get(..norm.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(norm) && p.as_bytes().get(norm.len()) == Some(&b'/'))
        })
}

fn delete_entry(root: &Path, raw_rel: &str) -> Result<String> {
    let (full, rel) = resolve_path(root, raw_rel)?;
    ensure!(!rel.is_empty(), "cannot delete storage root");
    ensure!(!touches_protected_tree(&rel), "cannot delete protected Kindle path");
    ensure!(full.exists(), "not found");
    if full.is_dir() {
        std::fs::remove_dir_all(&full)?;
    } else {
        std::fs::remove_file(&full)?;
    }
    Ok(rel)
}

fn rename_entry(root: &Path, raw_from: &str, raw_to: &str) -> Result<(String, String)> {
    let (from_full, from_rel) = resolve_path(root, raw_from)?;
    let (to_full, to_rel) = resolve_path(root, raw_to)?;
    ensure!(!from_rel.is_empty() && !to_rel.is_empty(), "paths required");
    ensure!(!touches_protected_tree(&from_rel) && !is_protected(&to_rel), "cannot modify protected Kindle path");
    ensure!(from_full.exists(), "source not found");
    std::fs::rename(&from_full, &to_full)?;
    Ok((from_rel, to_rel))
}

struct TempCleanup(Option<PathBuf>);
impl Drop for TempCleanup {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn handle_upload(
    stream: &mut TcpStream,
    req: &Request,
    leftover: &[u8],
    root: &Path,
    dir_param: &str,
    name_param: &str,
    stop: &AtomicBool,
) -> Result<String> {
    ensure!(req.content_length <= MAX_UPLOAD, "upload exceeds 512 MB limit");
    let clean_name = Path::new(name_param)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty() && s != "." && s != "..")
        .context("upload filename required")?;
    let rel = if dir_param.trim_matches('/').is_empty() {
        clean_name
    } else {
        format!("{}/{clean_name}", dir_param.trim_matches('/'))
    };
    let (dest, rel) = resolve_path(root, &rel)?;
    ensure!(!is_protected(&rel), "cannot upload into protected Kindle path");
    let parent = dest.parent().context("invalid upload destination")?;
    std::fs::create_dir_all(parent)?;

    if req.expect_continue {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        stream.flush()?;
    }

    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let tmp = parent.join(format!(".filesync.{nanos}.part"));
    let mut guard = TempCleanup(Some(tmp.clone()));
    let mut file = std::fs::File::create(&tmp)?;
    let mut remaining = req.content_length;
    let take_left = (leftover.len() as u64).min(remaining) as usize;
    if take_left > 0 {
        file.write_all(&leftover[..take_left])?;
        remaining -= take_left as u64;
    }
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        ensure!(!stop.load(Ordering::Relaxed), "server stopped");
        let want = (buf.len() as u64).min(remaining) as usize;
        let n = stream.read(&mut buf[..want])?;
        ensure!(n > 0, "upload truncated");
        file.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, &dest)?;
    guard.0 = None;
    Ok(rel)
}

fn is_book_ext(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    [".epub", ".pdf", ".mobi", ".azw", ".fb2", ".cbz", ".cbr", ".txt", ".md"].iter().any(|e| low.ends_with(e))
}

fn send_response(stream: &mut TcpStream, code: u16, ctype: &str, body: &[u8]) -> std::io::Result<()> {
    send_response_extra(stream, code, ctype, "", body)
}

fn send_response_extra(
    stream: &mut TcpStream,
    code: u16,
    ctype: &str,
    extra: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn send_error(stream: &mut TcpStream, code: u16, msg: &str) -> std::io::Result<()> {
    let body = serde_json::json!({ "ok": false, "error": msg }).to_string();
    send_response(stream, code, "application/json", body.as_bytes())
}

const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>ZenVerso FileSync</title>
<style>
  body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; margin: 0; padding: 16px; background: #f6f6f4; color: #111; }
  h1 { font-size: 20px; margin: 0 0 12px; }
  .bar { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 12px; align-items: center; }
  button, label.btn { background: #111; color: #fff; border: 0; border-radius: 8px; padding: 10px 14px; font-size: 15px; cursor: pointer; }
  button.sec { background: #e2e2dd; color: #111; }
  input[type=file] { display: none; }
  .path { font-family: monospace; background: #fff; padding: 8px 10px; border-radius: 8px; border: 1px solid #ddd; margin-bottom: 12px; word-break: break-all; }
  ul { list-style: none; padding: 0; margin: 0; background: #fff; border-radius: 10px; border: 1px solid #ddd; }
  li { display: flex; align-items: center; justify-content: space-between; padding: 12px; border-bottom: 1px solid #eee; gap: 10px; }
  li:last-child { border-bottom: 0; }
  .name { flex: 1; font-size: 16px; cursor: pointer; word-break: break-word; color: inherit; text-decoration: none; }
  .meta { color: #666; font-size: 13px; white-space: nowrap; }
  .acts { display: flex; gap: 6px; }
  .msg { margin: 8px 0; font-size: 14px; color: #333; }
</style>
</head>
<body>
  <h1>ZenVerso FileSync</h1>
  <div class="path" id="cwd">/mnt/us</div>
  <div class="bar">
    <button class="sec" onclick="goUp()">Up</button>
    <label class="btn">Upload files<input type="file" id="picker" multiple onchange="uploadFiles(this.files)"></label>
    <button class="sec" onclick="makeDir()">New folder</button>
    <button class="sec" onclick="load(cwd)">Refresh</button>
  </div>
  <div class="msg" id="msg"></div>
  <ul id="list"></ul>
<script>
let cwd = '';
async function apiJson(url, opts) {
  const r = await fetch(url, opts);
  let data = {};
  try { data = await r.json(); } catch (_) {}
  if (!r.ok) throw new Error(data.error || ('HTTP ' + r.status));
  return data;
}
async function load(path) {
  cwd = path || '';
  document.getElementById('cwd').textContent = '/mnt/us' + (cwd ? '/' + cwd : '');
  try {
    const data = await apiJson('/api/list?path=' + encodeURIComponent(cwd));
    const ul = document.getElementById('list');
    ul.innerHTML = '';
    for (const e of data.entries) {
      const li = document.createElement('li');
      let name;
      if (e.is_dir) {
        name = document.createElement('span');
        name.className = 'name';
        name.textContent = '📁 ' + e.name + (e.protected ? ' (protected)' : '');
        name.onclick = () => load(e.path);
      } else {
        name = document.createElement('a');
        name.className = 'name';
        name.href = '/api/download?path=' + encodeURIComponent(e.path);
        name.download = e.name;
        name.textContent = '📄 ' + e.name + (e.protected ? ' (protected)' : '');
      }
      const meta = document.createElement('span');
      meta.className = 'meta';
      meta.textContent = e.is_dir ? '' : fmtSize(e.size);
      const acts = document.createElement('span');
      acts.className = 'acts';
      if (!e.protected) {
        const del = document.createElement('button');
        del.className = 'sec';
        del.textContent = 'Delete';
        del.onclick = () => removeItem(e.path);
        acts.appendChild(del);
      }
      li.append(name, meta, acts);
      ul.appendChild(li);
    }
  } catch (err) {
    setMsg('Error: ' + err.message);
  }
}
function goUp() {
  if (!cwd) return;
  const parts = cwd.split('/'); parts.pop(); load(parts.join('/'));
}
async function uploadFiles(files) {
  const picker = document.getElementById('picker');
  try {
    for (const f of files) {
      setMsg('Uploading ' + f.name + '…');
      await apiJson('/api/upload?dir=' + encodeURIComponent(cwd) + '&name=' + encodeURIComponent(f.name), { method: 'POST', body: f });
    }
    setMsg('Upload complete.');
    await load(cwd);
  } catch (err) {
    setMsg('Error: ' + err.message);
  } finally {
    if (picker) picker.value = '';
  }
}
async function makeDir() {
  const n = prompt('Folder name:');
  if (!n) return;
  const p = cwd ? cwd + '/' + n : n;
  try {
    await apiJson('/api/mkdir?path=' + encodeURIComponent(p), { method: 'POST' });
    await load(cwd);
  } catch (err) {
    setMsg('Error: ' + err.message);
  }
}
async function removeItem(p) {
  if (!confirm('Delete ' + p + '?')) return;
  try {
    await apiJson('/api/delete?path=' + encodeURIComponent(p), { method: 'DELETE' });
    await load(cwd);
  } catch (err) {
    setMsg('Error: ' + err.message);
  }
}
function fmtSize(n) { return n > 1048576 ? (n/1048576).toFixed(1)+' MB' : n > 1024 ? (n/1024).toFixed(0)+' KB' : n+' B'; }
function setMsg(t) { document.getElementById('msg').textContent = t; }
load('');
</script>
</body>
</html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_jailbreak_koreader_and_downloads_paths() {
        for p in [
            "kmc",
            "kmc/bin",
            "libkh/test",
            "privesc_marker",
            "JAILBROKEN",
            "koreader/settings.reader.lua",
            "ZenReader.sh",
            "KOReader.sh",
            "documents/Downloads",
            "documents/Downloads/file.epub",
        ] {
            assert!(is_protected(p), "expected protected: {p}");
        }
        assert!(!is_protected("Books/Dune.epub"));
        assert!(!is_protected("documents/MyBook.epub"));
    }

    #[test]
    fn blocks_path_traversal_and_protected_deletes() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_path(dir.path(), "../etc/passwd").is_err());
        assert!(delete_entry(dir.path(), "koreader/main.lua").is_err());
        assert!(delete_entry(dir.path(), "documents").is_err());
        assert!(rename_entry(dir.path(), "documents", "docs_bak").is_err());
        assert!(create_dir(dir.path(), "documents/Downloads/sub").is_err());

        let created = create_dir(dir.path(), "Books/NewFolder").unwrap();
        assert_eq!(created, "Books/NewFolder");
        assert!(dir.path().join("Books/NewFolder").is_dir());
    }
}
