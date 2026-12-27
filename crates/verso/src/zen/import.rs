//! Bringing over the Verso and ZenOS already on the device: Verso's settings,
//! reading states, highlights, statistics and catalogues are copied as they
//! are; ZenOS's tab bar, Home widgets and Controls buttons are mapped to
//! ours, and KOReader's settings seed the plugin host so plugins keep theirs.
//! The originals are only read.
use super::{Active, Config, Custom, Do, Placed, Stat, Tab, Target, Widget, backup, host};
use crate::annotations::lua::{self, Value};
use crate::screens::top_drawer::Tile;
use crate::store::Store;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// KOReader files larger than this (caches, mostly) stay behind.
const FILE_LIMIT: u64 = 40 * 1024 * 1024;
/// Verso state that belongs to its own install.
const VERSO_ONLY: [&str; 3] = ["update", "updates", "koreader"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// Another Verso's `data` folder.
    pub verso: Option<PathBuf>,
    /// KOReader's folder, once it has been used.
    pub koreader: Option<PathBuf>,
    /// That folder holds a ZenOS setup.
    pub zenos: bool,
}
pub fn find() -> Sources {
    let storage = crate::store::storage_root();
    Sources {
        verso: storage.map(|s| s.join("verso/data")).filter(|d| d.join("settings.json").is_file()),
        zenos: host::koreader().is_some_and(|k| zen_folder(&k).is_some()),
        koreader: host::koreader().filter(|k| k.join("settings.reader.lua").is_file()),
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
    if let Some(koreader) = &sources.koreader {
        let mut config = Config::load(store);
        let tiles = map_zenos(koreader, &mut config);
        config.import_offered = true;
        std::fs::write(staging.join("zen.json"), serde_json::to_vec_pretty(&config)?)?;
        if !tiles.is_empty() {
            set_tiles(store, &staging, &tiles)?;
        }
        if let Some(shelves) = super::collections::Shelves::from_koreader(&koreader.join("settings/collection.lua")) {
            shelves.save(&staging);
        }
        seed_host(koreader, &staging.join("koreader"))?;
        if sources.zenos {
            done.push("ZenOS's tabs, Home and Controls".into());
        }
        let plugins = super::plugins::installed(store).iter().filter(|p| !p.ours).count();
        done.push(format!("{plugins} plugins with their settings and logins"));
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
        "history" => Tab::History,
        "favorites" => Tab::Favorites,
        "collections" => Tab::Collections,
        "languages" => Tab::Languages,
        "to_be_read" => Tab::ToRead,
        "continue" => Tab::Continue,
        "page_left" => Tab::Previous,
        "page_right" => Tab::Next,
        _ => return None,
    })
}
/// ZenOS's own buttons that aren't tiles here.
fn button(id: &str) -> Option<Do> {
    Some(match id {
        "lockdown" => Do::Lockdown,
        "incognito" => Do::Incognito,
        "battery" | "battery_stats" => Do::Battery,
        "launcher" => Do::View(Tab::Launcher),
        "search" => Do::View(Tab::Search),
        "home" => Do::View(Tab::Home),
        "stats" => Do::View(Tab::Stats),
        _ => return tile(id).filter(|t| *t != Tile::Settings).map(Do::Tile),
    })
}
/// The tabs and buttons the reader made in ZenOS, by id, as shortcuts.
fn customs(list: Option<&Value>, config: &mut Config) -> BTreeMap<String, Do> {
    let mut made = BTreeMap::new();
    let Some(Value::Table(entries)) = list else { return made };
    for entry in entries.values() {
        let text = |path: &[&str]| at(entry, path).and_then(Value::string).filter(|s| !s.is_empty()).map(str::to_owned);
        let Some(id) = text(&["id"]) else { continue };
        let target = match text(&["type"]).as_deref() {
            Some("status") => {
                let tab = match text(&["status"]).as_deref() {
                    Some("new") => Tab::Unread,
                    Some("reading") => Tab::Reading,
                    Some("complete") => Tab::Finished,
                    Some("abandoned") => Tab::OnHold,
                    _ => Tab::ToRead,
                };
                made.insert(id, Do::View(tab));
                continue;
            }
            Some("quick_setting") => {
                if let Some(d) = text(&["quick_setting_id"]).and_then(|b| button(&b)) {
                    made.insert(id, d);
                }
                continue;
            }
            Some("folder" | "folder_shortcut") => text(&["folder"]).map(|f| Target::Folder(super::collections::device_path(&f))),
            Some("tag") => text(&["tag"]).map(|t| Target::Genre(crate::library::search::fold(&t))),
            Some("koreader_menu") => text(&["koreader_menu", "id"]).map(Target::Menu),
            Some("plugin") => text(&["plugin", "key"]).map(Target::Plugin),
            _ => at(entry, &["action"]).and_then(|a| a.table().ok()?.keys().find(|k| *k != "settings").cloned()).map(Target::Action),
        };
        let (Some(target), Ok(n)) = (target, u8::try_from(config.customs.len())) else { continue };
        let named = match &target {
            Target::Genre(t) | Target::Menu(t) | Target::Plugin(t) | Target::Action(t) | Target::Collection(t) => t.clone(),
            Target::Folder(p) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        };
        let title = text(&["label"]).unwrap_or(named);
        // Importing again finds the one made before.
        let same = config.customs.iter().position(|c| c.target == target);
        let at = same.map_or(n, |i| i as u8);
        if same.is_none() {
            config.customs.push(Custom { title, target, icon: 0 });
        }
        made.insert(id, Do::View(Tab::Custom(at)));
    }
    made
}
fn stat(id: &str) -> Option<Stat> {
    Some(match id {
        "today_pages" => Stat::TodayPages,
        "today_duration" => Stat::TodayDuration,
        "streak" => Stat::Streak,
        "week_pages" => Stat::WeekPages,
        "week_duration" => Stat::WeekDuration,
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
        "restart" => Tile::Restart,
        "zenpm" => Tile::Plugins,
        _ => return None,
    })
}

/// Reads ZenOS's setup into `config`; returns the Controls buttons.
fn map_zenos(koreader: &Path, config: &mut Config) -> Vec<Tile> {
    let Some(dir) = zen_folder(koreader) else { return Vec::new() };
    let mut tiles = Vec::new();
    if let Some(zen) = load(&dir.join("config.lua")) {
        let nav = at(&zen, &["navbar"]);
        let own = customs(at(&zen, &["navbar", "custom_tabs"]), config);
        let shown = at(&zen, &["navbar", "show_tabs"]);
        let tabs: Vec<Tab> = list(at(&zen, &["navbar", "tab_order"]))
            .into_iter()
            .filter(|id| on(shown, id) != Some(false))
            .filter_map(|id| match own.get(id) {
                Some(Do::View(tab)) => Some(*tab),
                Some(_) => None,
                None => tab(id),
            })
            .collect();
        if !tabs.is_empty() {
            config.tabs = tabs;
        }
        config.tab_labels = on(nav, "show_labels").unwrap_or(config.tab_labels);
        let look = &mut config.look;
        look.bar_icons = on(nav, "show_icons").unwrap_or(look.bar_icons);
        look.bar_border = on(nav, "show_top_border").unwrap_or(look.bar_border);
        look.active = match (on(nav, "active_tab_filled"), on(nav, "active_tab_outlined")) {
            (Some(true), _) => Active::Filled,
            (_, Some(true)) => Active::Outlined,
            _ => Active::Underline,
        };
        let quick = at(&zen, &["quick_settings"]);
        look.hatch = on(quick, "background_hatching").unwrap_or(look.hatch);
        look.button_labels = on(quick, "show_labels").unwrap_or(look.button_labels);
        look.mirrored = on(quick, "flip_lh_rh_icon").unwrap_or(look.mirrored);
        let features = at(&zen, &["features"]);
        config.comic_flash = on(features, "reader_flash_cbz").unwrap_or(config.comic_flash);
        let touch = at(&zen, &["developer"]);
        config.double_tap = on(touch, "double_tap").unwrap_or(config.double_tap);
        config.tap_menu = at(&zen, &["developer", "single_tap_action"]).and_then(Value::string) == Some("menu");
        if let Some(start) = at(&zen, &["navbar", "default_tab"]).and_then(Value::string).and_then(tab) {
            config.start = start;
        }
        // Home's clock follows KOReader's own setting, the status bar ZenOS's.
        let reader = load(&koreader.join("settings.reader.lua"));
        let twelve = on(reader.as_ref(), "twelve_hour_clock").or_else(|| on(at(&zen, &["status_bar"]), "time_12h"));
        config.clock_24h = twelve.map_or(config.clock_24h, |twelve| !twelve);
        let own = customs(at(&zen, &["quick_settings", "custom_buttons"]), config);
        let shown = at(&zen, &["quick_settings", "show_buttons"]);
        let buttons: Vec<Do> = list(at(&zen, &["quick_settings", "button_order"]))
            .into_iter()
            .filter(|id| on(shown, id) != Some(false))
            .filter_map(|id| own.get(id).copied().or_else(|| button(id)))
            .collect();
        if !buttons.is_empty() {
            config.controls = Some(buttons);
        }
        tiles = list(at(&zen, &["quick_settings", "button_order"]))
            .into_iter()
            .filter(|id| on(shown, id) != Some(false))
            .filter_map(tile)
            .collect();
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
        let stats: Vec<Stat> = list(at(&home, &["settings", "middle_stats_triplet"])).into_iter().filter_map(stat).collect();
        if !stats.is_empty() {
            config.stats = stats;
        }
        if let Some(quotes) = at(&home, &["settings", "quotes"]) {
            let sources = at(quotes, &["sources"]);
            let uses = |key| on(sources, key).unwrap_or(false);
            (config.quote_bundled, config.quote_own) = (uses("default"), uses("custom"));
            config.quote_highlights = uses("annotations");
            let fits = on(Some(quotes), "automatic_font_size") != Some(false);
            let size = at(quotes, &[if fits { "max_font_size" } else { "font_size" }]);
            if let Some(Value::Scalar(size)) = size {
                config.quote_size = size.parse().unwrap_or(config.quote_size);
            }
        }
    }
    tiles
}

/// What KOReader ships or can make again. Everything else in its folder is
/// the reader's: settings, plugins' own files and logins.
const KOREADER_OWN: [&str; 27] = [
    "cache", "common", "data", "ffi", "fonts", "frontend", "jit", "l10n", "libs", "ota", "plugins", "resources",
    "screenshots", "history", "docsettings", "hashdocsettings", "tools", "scripts", "dropbear", "luajit", "tar", "sdcv",
    "fbink", "scp", "sftp-server", "zsync2", "dbclient",
];

/// Copies KOReader's settings, each plugin's settings, logins and files, and
/// its patches into the plugin host's own folder. Plugins themselves run
/// from where they are.
fn seed_host(koreader: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to.join("settings"))?;
    for entry in std::fs::read_dir(koreader)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        let program = [".lua.old", ".sh", ".md", ".txt", ".log", ".so"].iter().any(|e| name.ends_with(e))
            || matches!(name.as_str(), "reader.lua" | "datastorage.lua" | "setupkoenv.lua" | "defaults.lua");
        if KOREADER_OWN.contains(&name.as_str()) || (kind.is_file() && (program || !name.contains('.'))) {
            continue;
        }
        copy_tree(&entry.path(), &to.join(name), 0)?;
    }
    // Plugins that keep lasting data among the caches (calibre's libraries,
    // feeds already read) expect it there.
    for name in ["calibre", "newsdownloader.sqlite"] {
        let from = koreader.join("cache").join(name);
        if from.exists() {
            copy_tree(&from, &to.join("cache").join(name), 0)?;
        }
    }
    Ok(std::fs::create_dir_all(to.join("plugins"))?)
}
fn copy_tree(from: &Path, to: &Path, depth: usize) -> Result<()> {
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let info = std::fs::symlink_metadata(from)?;
    if info.is_dir() && depth < 8 {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)?.flatten() {
            copy_tree(&entry.path(), &to.join(entry.file_name()), depth + 1)?;
        }
    } else if info.is_file() && info.len() <= FILE_LIMIT && !name.starts_with("bookinfo_cache") && !name.ends_with(".old")
    {
        std::fs::create_dir_all(to.parent().unwrap_or(to))?;
        std::fs::copy(from, to).with_context(|| format!("copying {name}"))?;
    }
    Ok(())
}

/// The quotes in ZenOS's `quotes.lua` and its `quotes` folder: text, and who
/// said it. The files are written by hand, so only `text`, `author` and
/// `title` strings are looked for.
pub fn own_quotes(store: &Store) -> Vec<(String, String)> {
    let Some(dir) = zen_folder(&host::home(store)) else { return Vec::new() };
    let more = std::fs::read_dir(dir.join("quotes")).into_iter().flatten().flatten().map(|e| e.path());
    std::iter::once(dir.join("quotes.lua"))
        .chain(more)
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .flat_map(|source| quotes_in(&source))
        .collect()
}
fn quotes_in(source: &str) -> Vec<(String, String)> {
    let field = |entry: &str, key: &str| -> Option<String> {
        let rest = entry.split_once(&format!("{key} "))?.1.trim_start().strip_prefix('=')?.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (mut text, mut escaped) = (String::new(), false);
        for c in rest[1..].chars() {
            match c {
                _ if std::mem::take(&mut escaped) => text.push(if c == 'n' { ' ' } else { c }),
                '\\' => escaped = true,
                c if c == quote => return Some(text),
                c => text.push(c),
            }
        }
        None
    };
    let code: String =
        source.lines().filter(|l| !l.trim_start().starts_with("--")).flat_map(|l| [l, "\n"]).collect();
    code.split("text ")
        .skip(1)
        .filter_map(|entry| {
            let entry = format!("text {entry}");
            let text = field(&entry, "text")?;
            let from = [field(&entry, "author"), field(&entry, "title")].into_iter().flatten();
            Some((text, from.filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")))
        })
        .collect()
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
                ["custom_tabs"] = { [1] = { ["id"] = "ct_1", ["type"] = "plugin", ["label"] = "Manga", ["plugin"] = { ["key"] = "rakuyomi" } } },
                ["tab_order"] = { [1] = "books", [2] = "authors", [3] = "series", [4] = "home", [5] = "news", [6] = "ct_1" } },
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
        assert_eq!(config.tabs, [Tab::Library, Tab::Series, Tab::Home, Tab::Custom(0)]);
        assert_eq!(config.customs[0].target, Target::Plugin("rakuyomi".into()));
        assert_eq!(config.controls, Some(vec![Do::Tile(Tile::Wifi), Do::Tile(Tile::DarkMode)]));
        assert!(!config.tab_labels && config.clock_24h);
        assert_eq!(config.home.iter().map(|p| p.widget).collect::<Vec<_>>(), [Widget::Quote, Widget::Strip]);
        assert_eq!(tiles, [Tile::Wifi, Tile::DarkMode]);
    }

    #[test]
    fn plugin_logins_come_along_and_koreader_itself_stays() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let write = |name: &str| {
            let path = from.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        };
        let kept = ["settings/a.lua", "settings/some/login.json", "settings/notes_cache.lua", "rakuyomi/db.sqlite", "tokens.json", "patches/2-x.lua", "settings.reader.lua", "cache/calibre/books.dat"];
        let left = ["reader.lua", "frontend/x.lua", "plugins/a.koplugin/main.lua", "luajit", "cache/page.bin", "settings/bookinfo_cache.sqlite3", "koreader.sh"];
        kept.iter().chain(&left).for_each(|f| write(f));
        seed_host(from.path(), to.path()).unwrap();
        assert!(kept.iter().all(|f| to.path().join(f).is_file()));
        assert!(left.iter().all(|f| !to.path().join(f).exists()));
    }

    #[test]
    fn reads_hand_written_quotes() {
        let source = "return {\n -- { text = \"no\" },\n { text = \"Say \\\"hi\\\"\", author = 'Me', title = \"T\" },\n { text = \"Alone\" } }";
        assert_eq!(quotes_in(source), [("Say \"hi\"".into(), "Me, T".into()), ("Alone".into(), String::new())]);
    }
}
