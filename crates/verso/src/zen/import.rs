//! Bringing over the Verso and ZenOS already on the device: Verso's settings,
//! reading states, highlights, statistics and catalogues are copied as they
//! are; ZenOS's tab bar, Home widgets and Controls buttons are mapped to
//! ours, and KOReader's settings seed the plugin host so plugins keep theirs.
//! The originals are only read.
use super::{Config, Placed, Tab, Widget, backup, host};
use crate::annotations::lua::{self, Value};
use crate::screens::top_drawer::Tile;
use crate::store::Store;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// KOReader settings files larger than this (caches, mostly) stay behind.
const SETTINGS_FILE_LIMIT: u64 = 40 * 1024 * 1024;
/// Verso state that belongs to its own install.
const VERSO_ONLY: [&str; 3] = ["update", "updates", "koreader"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// Another Verso's `data` folder.
    pub verso: Option<PathBuf>,
    /// KOReader's folder, when it holds a ZenOS setup.
    pub zenos: Option<PathBuf>,
}
pub fn find() -> Sources {
    let storage = crate::store::storage_root();
    Sources {
        verso: storage.map(|s| s.join("verso/data")).filter(|d| d.join("settings.json").is_file()),
        zenos: host::koreader().filter(|k| zen_folder(k).is_some()),
    }
}
fn zen_folder(koreader: &Path) -> Option<PathBuf> {
    ["ZenOS", "Zen UI"].iter().map(|n| koreader.join("settings").join(n)).find(|d| d.join("config.lua").is_file())
}

/// Copies and maps what `sources` has; it takes effect at the next start.
/// Returns what came over, in words.
pub fn run(store: &Store, sources: &Sources) -> Result<Vec<String>> {
    let staging = backup::staging(store)?;
    let mut done = Vec::new();
    if let Some(verso) = &sources.verso {
        let files = backup::files(verso);
        let books = files.iter().filter(|f| f.starts_with("books")).count();
        for file in files.iter().filter(|f| !VERSO_ONLY.iter().any(|v| f.starts_with(v))) {
            let to = staging.join(file);
            std::fs::create_dir_all(to.parent().unwrap_or(&staging))?;
            std::fs::copy(verso.join(file), to)?;
        }
        scan_everything(&staging.join("settings.json"))?;
        done.push(format!("Verso's settings, highlights and {books} books' progress"));
    }
    if let Some(koreader) = &sources.zenos {
        let mut config = Config::load(store);
        let tiles = map_zenos(koreader, &mut config);
        config.import_offered = true;
        std::fs::write(staging.join("zen.json"), serde_json::to_vec_pretty(&config)?)?;
        if !tiles.is_empty() {
            set_tiles(store, &staging, &tiles)?;
        }
        seed_host(koreader, &staging.join("koreader"))?;
        done.push("ZenOS's tabs, Home layout and Controls".into());
        done.push("KOReader's plugin settings".into());
    }
    backup::commit(store, &staging)?;
    Ok(done)
}

/// Verso's folder list would narrow the library to those folders again.
fn scan_everything(settings: &Path) -> Result<()> {
    let Ok(bytes) = std::fs::read(settings) else { return Ok(()) };
    let mut value: serde_json::Value = serde_json::from_slice(&bytes)?;
    if let Some(fields) = value.as_object_mut() {
        fields.remove("library_folders");
        fields.remove("library_folder");
    }
    Ok(std::fs::write(settings, serde_json::to_vec_pretty(&value)?)?)
}

/// Puts the drawer's tiles into the settings that will be loaded: the ones
/// just copied from Verso, or this app's own.
fn set_tiles(store: &Store, staging: &Path, tiles: &[Tile]) -> Result<()> {
    let to = staging.join("settings.json");
    let bytes = std::fs::read(&to).or_else(|_| std::fs::read(store.root().join("settings.json")));
    let mut settings: serde_json::Value =
        bytes.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({}));
    settings["drawer_tiles"] = serde_json::to_value(tiles)?;
    Ok(std::fs::write(to, serde_json::to_vec_pretty(&settings)?)?)
}

type Table = BTreeMap<String, Value>;
fn load(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    lua::parse(&bytes).inspect_err(|e| log::warn!("reading {}: {e:#}", path.display())).ok()
}
fn at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(value, |v, key| v.table().ok()?.get(*key))
}
/// A Lua list's strings, in order.
fn list(value: Option<&Value>) -> Vec<&str> {
    let Some(Value::Table(t)) = value else { return Vec::new() };
    let mut items: Vec<(u32, &str)> = t.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.string()?))).collect();
    items.sort_unstable();
    items.into_iter().map(|(_, s)| s).collect()
}
fn on(table: Option<&Value>, key: &str) -> Option<bool> {
    let table: &Table = table?.table().ok()?;
    match table.get(key)? {
        Value::Scalar(s) if s == "true" => Some(true),
        Value::Scalar(s) if s == "false" => Some(false),
        _ => None,
    }
}

fn tab(id: &str) -> Option<Tab> {
    Some(match id {
        "home" => Tab::Home,
        "books" | "folder" => Tab::Library,
        "authors" => Tab::Authors,
        "series" => Tab::Series,
        "tags" => Tab::Genres,
        "search" => Tab::Search,
        "stats" => Tab::Stats,
        "menu" => Tab::Launcher,
        _ => return None,
    })
}
fn widget(id: &str) -> Option<Widget> {
    Some(match id {
        "datetime" => Widget::Clock,
        "featured" => Widget::Featured,
        "stats_triplet" => Widget::Stats,
        "reading_goals" => Widget::Goal,
        "strip" | "strip_recent" => Widget::Strip,
        "quotes" => Widget::Quote,
        _ => return None,
    })
}
fn tile(id: &str) -> Option<Tile> {
    Some(match id {
        "wifi" => Tile::Wifi,
        "bluetooth" => Tile::Bluetooth,
        "night" => Tile::DarkMode,
        "rotate" => Tile::Orientation,
        "sleep" => Tile::Sleep,
        "exit" => Tile::Exit,
        "calibre" => Tile::Calibre,
        "zen_settings" => Tile::Settings,
        "launcher" => Tile::Launcher,
        _ => return None,
    })
}

/// Reads ZenOS's setup into `config`; returns the Controls buttons.
fn map_zenos(koreader: &Path, config: &mut Config) -> Vec<Tile> {
    let Some(dir) = zen_folder(koreader) else { return Vec::new() };
    let mut tiles = Vec::new();
    if let Some(zen) = load(&dir.join("config.lua")) {
        let nav = at(&zen, &["navbar"]);
        let shown = at(&zen, &["navbar", "show_tabs"]);
        let mut tabs: Vec<Tab> = list(at(&zen, &["navbar", "tab_order"]))
            .into_iter()
            .filter(|id| on(shown, id) != Some(false))
            .filter_map(tab)
            .collect();
        if !tabs.is_empty() {
            // Ours have no ZenOS counterpart; without them plugins are hidden.
            for ours in [Tab::Plugins, Tab::Launcher] {
                if tabs.len() < super::MAX_TABS && !tabs.contains(&ours) {
                    tabs.push(ours);
                }
            }
            config.tabs = tabs;
        }
        config.tab_labels = on(nav, "show_labels").unwrap_or(config.tab_labels);
        config.clock_24h = on(at(&zen, &["status_bar"]), "time_12h").map_or(config.clock_24h, |twelve| !twelve);
        let shown = at(&zen, &["quick_settings", "show_buttons"]);
        tiles = list(at(&zen, &["quick_settings", "button_order"]))
            .into_iter()
            .filter(|id| on(shown, id) != Some(false))
            .filter_map(tile)
            .collect();
        for ours in [Tile::Plugins, Tile::Settings] {
            if !tiles.is_empty() && !tiles.contains(&ours) {
                tiles.push(ours);
            }
        }
    }
    if let Some(home) = load(&dir.join("home.lua")) {
        let enabled = at(&home, &["settings", "rows", "enabled"]);
        let old = config.home.clone();
        let rows: Vec<Placed> = list(at(&home, &["settings", "rows", "order"]))
            .into_iter()
            .filter(|id| on(enabled, id) != Some(false))
            .filter_map(widget)
            .map(|w| Placed { widget: w, size: old.iter().find(|p| p.widget == w).map_or(1, |p| p.size) })
            .collect();
        if !rows.is_empty() {
            config.home = rows;
        }
    }
    tiles
}

/// KOReader's own settings and each plugin's, without books' caches.
fn seed_host(koreader: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to.join("settings"))?;
    if koreader.join("settings.reader.lua").is_file() {
        std::fs::copy(koreader.join("settings.reader.lua"), to.join("settings.reader.lua"))?;
    }
    for entry in std::fs::read_dir(koreader.join("settings")).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let small = entry.metadata().is_ok_and(|m| m.is_file() && m.len() <= SETTINGS_FILE_LIMIT);
        if small && !name.contains("cache") && !name.ends_with(".old") {
            std::fs::copy(entry.path(), to.join("settings").join(name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_a_zenos_setup() {
        let dir = tempfile::tempdir().unwrap();
        let zen = dir.path().join("settings/ZenOS");
        std::fs::create_dir_all(&zen).unwrap();
        std::fs::write(
            zen.join("config.lua"),
            r#"return { ["navbar"] = { ["show_labels"] = false, ["show_tabs"] = { ["authors"] = false, ["series"] = true },
                ["tab_order"] = { [1] = "books", [2] = "authors", [3] = "series", [4] = "home", [5] = "news" } },
                ["quick_settings"] = { ["button_order"] = { [1] = "wifi", [2] = "night", [3] = "zlibrary" },
                ["show_buttons"] = { ["wifi"] = true, ["night"] = true } }, ["status_bar"] = { ["time_12h"] = false } }"#,
        )
        .unwrap();
        std::fs::write(
            zen.join("home.lua"),
            r#"return { ["settings"] = { ["rows"] = { ["order"] = { [1] = "quotes", [2] = "datetime", [3] = "strip" },
                ["enabled"] = { ["quotes"] = true, ["datetime"] = false, ["strip"] = true } } }, ["presets"] = {}, ["version"] = 1 }"#,
        )
        .unwrap();
        let mut config = Config::default();
        let tiles = map_zenos(dir.path(), &mut config);
        assert_eq!(config.tabs, [Tab::Library, Tab::Series, Tab::Home, Tab::Plugins, Tab::Launcher]);
        assert!(!config.tab_labels && config.clock_24h);
        assert_eq!(config.home.iter().map(|p| p.widget).collect::<Vec<_>>(), [Widget::Quote, Widget::Strip]);
        assert_eq!(tiles, [Tile::Wifi, Tile::DarkMode, Tile::Plugins, Tile::Settings]);
    }
}
