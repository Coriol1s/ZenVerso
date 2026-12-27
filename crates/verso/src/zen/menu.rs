//! Where KOReader's menu puts each plugin. KOReader works it out from the
//! plugins and the reader's own menu order file, and `host.lua` writes it to
//! `menu.tsv`, so each plugin is under the tab it has in ZenOS.
use super::host::{self, Host, Request};
use crate::platform::Waker;
use crate::store::Store;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// KOReader's tab: `setting`, `tools`, `search`, `main` and others.
    pub tab: String,
    /// The menu it is in inside the tab (`more_tools`); empty for the tab's own list.
    pub inside: String,
    pub id: String,
    pub title: String,
    /// The plugin's folder name; empty for KOReader's own entries.
    pub plugin: String,
}

fn file(store: &Store) -> PathBuf {
    host::home(store).join("menu.tsv")
}
pub fn load(store: &Store) -> Vec<Entry> {
    parse(&std::fs::read_to_string(file(store)).unwrap_or_default())
}
/// KOReader's actions, id and title.
pub fn actions(store: &Store) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(host::home(store).join("actions.tsv")).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('\t')).map(|(id, title)| (id.to_owned(), title.to_owned())).collect()
}
fn parse(text: &str) -> Vec<Entry> {
    let entry = |line: &str| {
        let mut parts = line.split('\t').map(str::to_owned);
        Some(Entry { tab: parts.next()?, inside: parts.next()?, id: parts.next()?, title: parts.next()?, plugin: parts.next()? })
    };
    text.lines().filter_map(entry).collect()
}

/// Plugins or their order changed since the menu was read.
fn stale(store: &Store) -> bool {
    let time = |path: PathBuf| std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let Some(koreader) = host::koreader() else { return false };
    let home = host::home(store);
    let read = time(file(store));
    if !home.join("actions.tsv").is_file() {
        return true;
    }
    [koreader.join("plugins"), home.join("plugins"), home.join("settings/filemanager_menu_order.lua")]
        .into_iter()
        .any(|p| time(p) >= read)
}

fn read_menu(store: &Store, waker: Waker) {
    let request = Request { layout: true, ..Request::default() };
    let panels = host::panels();
    match Host::start(store, &request, (600, 800), 167, waker) {
        Ok(mut host) => {
            let end = Instant::now() + Duration::from_secs(90);
            while Instant::now() < end && host::panels() == panels && !host.take_events().contains(&host::Event::Gone) {
                std::thread::sleep(Duration::from_millis(200));
            }
            log::info!("KOReader's menu: {} entries", load(store).len());
        }
        Err(e) => log::warn!("reading KOReader's menu: {e:#}"),
    }
}

/// Asks KOReader for its menu when that is out of date, in the background
/// after `wait`.
pub fn learn(store: &Store, waker: Waker, wait: Duration) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || !stale(store) || RUNNING.swap(true, Ordering::Relaxed) {
        return;
    }
    let store = store.clone();
    let run = move || {
        std::thread::sleep(wait);
        read_menu(&store, waker);
        RUNNING.store(false, Ordering::Relaxed);
    };
    if let Err(e) = std::thread::Builder::new().name("zen-menu".into()).spawn(run) {
        log::warn!("reading KOReader's menu: {e}");
    }
}

#[cfg(test)]
mod tests {
    /// With a KOReader in `ZEN_KOREADER`.
    #[test]
    #[ignore]
    fn asks_koreader_for_its_menu() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::at(dir.path().to_owned());
        assert!(super::stale(&store));
        super::read_menu(&store, crate::platform::Waker::new(|| ()));
        let menu = super::load(&store);
        assert!(menu.iter().any(|e| e.tab == "search") && menu.iter().any(|e| e.tab == "tools"));
        assert!(!super::stale(&store));
    }
    #[test]
    fn reads_the_menu_file() {
        let list = super::parse("search\t\tzlibrary\tZ library\tzlibrary\nbroken\ntools\tmore_tools\tterminal\tTerminal\tterminal\n");
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].tab.as_str(), list[0].plugin.as_str(), list[1].inside.as_str()), ("search", "zlibrary", "more_tools"));
    }
}
