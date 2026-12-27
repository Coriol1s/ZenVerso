//! KOReader running inside the app. `Host` starts KOReader's own LuaJIT on
//! `host/host.lua`, which draws into a shared memory file instead of the
//! panel and takes touches from a socket. The process lives as long as its
//! screen; KOReader's settings are kept in ZenVerso's data folder
//! (`KO_HOME`), so an existing KOReader is read but never changed.
use crate::geom::Rect;
use crate::lock::MutexExt;
use crate::platform::{RefreshMode, Waker};
use crate::store::Store;
use anyhow::{Context, Result, ensure};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long KOReader gets to save and leave before it is killed.
const LEAVE: Duration = Duration::from_secs(5);

/// The book under the panel, noted when the Top Drawer opens over a reader:
/// its file, id and place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenBook {
    pub path: PathBuf,
    pub id: String,
    pub place: String,
}
static OPEN: Mutex<Option<OpenBook>> = Mutex::new(None);
/// A book picked in KOReader's own lists, for the app to open.
static PICKED: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Where KOReader left that book, for the reader to follow.
static RETURNED: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn set_open(book: Option<OpenBook>) {
    *OPEN.lock_unpoisoned() = book;
}
pub fn open_book() -> Option<OpenBook> {
    OPEN.lock_unpoisoned().clone()
}
pub fn take_picked() -> Option<PathBuf> {
    PICKED.lock_unpoisoned().take()
}
/// KOReader's last place in book `id`, once.
pub fn take_returned(id: &str) -> Option<String> {
    RETURNED.lock_unpoisoned().take().filter(|(book, _)| book == id).map(|(_, place)| place)
}

/// What to open.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub title: String,
    pub book: Option<OpenBook>,
    /// The plugin whose menu opens at once (`calibre` for `calibre.koplugin`).
    pub plugin: Option<String>,
    /// The entry of KOReader's menu that opens at once, by its id.
    pub menu: Option<String>,
    /// One of KOReader's actions to run, by its id.
    pub action: Option<String>,
    /// Only writes where KOReader's menu puts things (`super::menu`).
    pub layout: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Paint(Rect, RefreshMode),
    Ready,
    Gone,
}

pub fn koreader() -> Option<PathBuf> {
    let dir = std::env::var_os("ZEN_KOREADER")
        .map(PathBuf::from)
        .or_else(|| crate::platform::storage::paths().koreader.clone())?;
    dir.join("reader.lua").is_file().then_some(dir)
}
/// KOReader's settings and added plugins, inside ZenVerso.
pub fn home(store: &Store) -> PathBuf {
    store.root().join("koreader")
}
pub(super) fn script() -> PathBuf {
    match &crate::platform::storage::paths().install_root {
        Some(root) => root.join("zenverso/host/host.lua"),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/kindle/host/host.lua"),
    }
}

/// The screen both processes see.
struct Shared {
    path: PathBuf,
    at: *mut u8,
    len: usize,
}
impl Shared {
    fn new(dir: &Path, len: usize) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = {
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            dir.join(format!("zenverso-screen-{}-{n}", std::process::id()))
        };
        let file = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.set_len(len as u64)?;
        // SAFETY: a fresh mapping of a file of exactly `len` bytes.
        let at = unsafe {
            libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), 0)
        };
        ensure!(at != libc::MAP_FAILED, "mapping the plugin screen: {}", std::io::Error::last_os_error());
        Ok(Self { path, at: at.cast(), len })
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`.
        unsafe { libc::munmap(self.at.cast(), self.len) };
        let _ = std::fs::remove_file(&self.path);
    }
}

pub struct Host {
    child: Option<Child>,
    socket: Arc<UnixDatagram>,
    shared: Shared,
    events: Receiver<Event>,
    pub width: i32,
    pub height: i32,
    leaving: Option<Instant>,
}

/// Panels opened since the start. Reading the menu gives way to one: both
/// would write KOReader's settings.
static PANELS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(super) fn panels() -> u32 {
    PANELS.load(std::sync::atomic::Ordering::Relaxed)
}

impl Host {
    pub fn start(store: &Store, request: &Request, size: (i32, i32), dpi: u32, waker: Waker) -> Result<Self> {
        let koreader = koreader().context("KOReader isn't on this device")?;
        if !request.layout {
            PANELS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let (width, height) = size;
        let color = store.color_mode() != crate::gfx::ColorMode::Gray8;
        let shared =
            Shared::new(&crate::platform::storage::paths().temp, (width * height) as usize * if color { 4 } else { 1 })?;
        let (socket, theirs) = UnixDatagram::pair()?;
        // SAFETY: clears close-on-exec on a socket this function owns.
        unsafe { libc::fcntl(theirs.as_raw_fd(), libc::F_SETFD, 0) };
        let home = home(store);
        std::fs::create_dir_all(home.join("plugins"))?;
        let log = std::fs::File::create(home.join(if request.layout { "menu.log" } else { "host.log" }))?;
        let mut command = Command::new(koreader.join("luajit"));
        command
            .arg(script())
            .current_dir(&koreader)
            .env("ZEN_W", width.to_string())
            .env("ZEN_H", height.to_string())
            .env("ZEN_DPI", dpi.to_string())
            .env("ZEN_COLOR", if color { "1" } else { "0" })
            .env("ZEN_FB", &shared.path)
            .env("ZEN_FD", theirs.as_raw_fd().to_string())
            .env("ZEN_KINDLE", if cfg!(feature = "kindle") { "1" } else { "0" })
            .env("KO_HOME", &home)
            .env("LC_ALL", "en_US.UTF-8")
            .env("STARDICT_DATA_DIR", "data/dict")
            .env("EXT_FONT_DIR", "/usr/java/lib/fonts;/mnt/us/fonts")
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        let folder = store.library_folders().into_iter().find(|f| f.is_dir());
        command.env("ZEN_HOME", folder.unwrap_or_else(|| koreader.clone()));
        if let Some(plugin) = &request.plugin {
            command.env("ZEN_PLUGIN", plugin);
        }
        if let Some(id) = &request.menu {
            command.env("ZEN_MENU", id);
        }
        if let Some(id) = &request.action {
            command.env("ZEN_ACTION", id);
        }
        if request.layout {
            command.env("ZEN_LAYOUT", "1");
        }
        if let Some(book) = &request.book {
            // Verso writes a PDF's or comic's place as `pdf:<page>`.
            command.env("ZEN_BOOK", &book.path).env("ZEN_PLACE", book.place.trim_start_matches("pdf:"));
        }
        let child = command.spawn().context("starting KOReader")?;
        drop(theirs);
        let (tx, events) = channel();
        let socket = Arc::new(socket);
        let (reader, id) = (socket.clone(), request.book.as_ref().map(|b| b.id.clone()));
        let wifi = store.wifi();
        std::thread::Builder::new().name("zen-host".into()).spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                let n = reader.recv(&mut buffer).unwrap_or(0);
                let message = String::from_utf8_lossy(&buffer[..n]);
                let event = match parse(&message) {
                    Message::Event(event) => event,
                    Message::Place(place) => {
                        if let Some(id) = &id {
                            *RETURNED.lock_unpoisoned() = Some((id.clone(), place));
                        }
                        continue;
                    }
                    Message::Picked(path) => {
                        *PICKED.lock_unpoisoned() = Some(path);
                        continue;
                    }
                    Message::Wifi => {
                        wifi.set_manual(true);
                        continue;
                    }
                    Message::Unknown => continue,
                };
                let gone = event == Event::Gone;
                if tx.send(event).is_err() || gone {
                    waker.wake();
                    return;
                }
                waker.wake();
            }
        })?;
        Ok(Self { child: Some(child), socket, shared, events, width, height, leaving: None })
    }

    /// What KOReader painted since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        let mut events: Vec<_> = self.events.try_iter().collect();
        let exited = self.child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)));
        if exited && !events.contains(&Event::Gone) {
            events.push(Event::Gone);
        }
        events
    }
    /// The screen as it is now; KOReader may be drawing the next one into it.
    pub fn copy(&self, into: &mut Vec<u8>) {
        into.resize(self.shared.len, 0);
        // SAFETY: both are `len` bytes; the source is a live mapping.
        unsafe { std::ptr::copy_nonoverlapping(self.shared.at, into.as_mut_ptr(), self.shared.len) };
    }
    pub fn touch(&self, kind: char, x: i32, y: i32) {
        let (x, y) = (x.clamp(0, self.width - 1), y.clamp(0, self.height - 1));
        self.send(&format!("{kind} {x} {y}"));
    }
    fn send(&self, message: &str) {
        if let Err(e) = self.socket.send(message.as_bytes()) {
            log::debug!("plugin host: {e}");
        }
    }
    /// Asks KOReader to save and leave; `take_events` then ends in `Gone`.
    pub fn leave(&mut self) {
        if self.leaving.is_none() {
            self.send("Q");
            self.leaving = Some(Instant::now() + LEAVE);
        }
    }
    /// When a KOReader that didn't leave is killed.
    pub fn deadline(&self) -> Option<Instant> {
        self.leaving
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.leave();
        // Reads end here, so the socket thread stops with the process.
        let (mut child, deadline) = (self.child.take(), self.leaving);
        let socket = self.socket.clone();
        let _ = std::thread::Builder::new().name("zen-host-end".into()).spawn(move || {
            let Some(child) = &mut child else { return };
            while deadline.is_some_and(|d| Instant::now() < d) && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
            let _ = socket.shutdown(std::net::Shutdown::Both);
        });
    }
}

enum Message {
    Event(Event),
    Place(String),
    Picked(PathBuf),
    Wifi,
    Unknown,
}
fn parse(message: &str) -> Message {
    let mut parts = message.split(' ');
    let kind = parts.next().unwrap_or_default();
    match kind {
        "" | "X" => Message::Event(Event::Gone),
        "R" => Message::Event(Event::Ready),
        "G" => match message.get(2..) {
            Some(place) if place.starts_with('/') => Message::Place(place.to_owned()),
            _ => Message::Unknown,
        },
        "B" => match message.get(2..) {
            Some(path) if path.starts_with('/') => Message::Picked(path.into()),
            _ => Message::Unknown,
        },
        "W" => Message::Wifi,
        "N" => match parts.next().and_then(|n| n.parse::<u32>().ok()) {
            Some(page) => Message::Place(format!("pdf:{page}")),
            None => Message::Unknown,
        },
        "U" => {
            let n: Vec<i32> = parts.clone().take(4).filter_map(|p| p.parse().ok()).collect();
            let [x, y, w, h] = n[..] else { return Message::Unknown };
            let mode = match parts.nth(4) {
                Some("full") => RefreshMode::Full,
                Some("page") => RefreshMode::Page,
                Some("fast") => RefreshMode::Fast,
                _ => RefreshMode::Ui,
            };
            Message::Event(Event::Paint(Rect::new(x, y, w, h), mode))
        }
        _ => Message::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_from_koreader() {
        let paint = |m| matches!(parse(m), Message::Event(Event::Paint(r, RefreshMode::Page)) if r == Rect::new(1, 2, 3, 4));
        assert!(paint("U 1 2 3 4 page"));
        assert!(matches!(parse("U 1 2"), Message::Unknown));
        assert!(matches!(parse("X"), Message::Event(Event::Gone)));
        assert!(matches!(parse(""), Message::Event(Event::Gone)));
        assert!(matches!(parse("G /body/p[1]/text().0"), Message::Place(p) if p == "/body/p[1]/text().0"));
        assert!(matches!(parse("N 12"), Message::Place(p) if p == "pdf:12"));
        assert!(matches!(parse("G "), Message::Unknown));
        assert!(matches!(parse("B /mnt/us/A b.epub"), Message::Picked(p) if p == Path::new("/mnt/us/A b.epub")));
    }
}
