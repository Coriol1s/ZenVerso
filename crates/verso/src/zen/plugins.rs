//! KOReader plugins: what is installed (KOReader's own folder, read only, and
//! ZenVerso's), and browsing, installing, updating and removing them. The
//! catalogue is GitHub's `koreader-plugin` topic; a plugin installs from its
//! latest release's `.koplugin` zip, or from its source when it has none.
use super::host;
use crate::net::Client;
use crate::store::Store;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

const LIST_LIMIT: u64 = 8 * 1024 * 1024;
const ZIP_LIMIT: u64 = 64 * 1024 * 1024;
/// Unpacked, against a zip that expands without end.
const UNPACKED_LIMIT: u64 = 256 * 1024 * 1024;
/// Which repository and version a plugin came from, in its own folder.
const RECEIPT: &str = ".zenverso.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The folder name without `.koplugin`, KOReader's name for it.
    pub name: String,
    pub title: String,
    pub description: String,
    pub path: PathBuf,
    /// In ZenVerso's folder, so it can be removed here.
    pub ours: bool,
    /// Not switched off in KOReader's plugin list.
    pub enabled: bool,
    pub receipt: Option<Receipt>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub repo: String,
    pub version: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Listed {
    pub full_name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "stargazers_count")]
    pub stars: u32,
    #[serde(default = "main_branch")]
    pub default_branch: String,
}
fn main_branch() -> String {
    "main".into()
}
impl Listed {
    pub fn name(&self) -> &str {
        let repo = self.full_name.rsplit('/').next().unwrap_or_default();
        repo.strip_suffix(".koplugin").unwrap_or(repo)
    }
}

/// A quoted Lua string after `key =`, translated (`_("…")`) or not.
fn meta(source: &str, key: &str) -> Option<String> {
    let rest = source.split(key).nth(1)?.trim_start().strip_prefix('=')?;
    // Only a plain or translated string; anything computed falls back to the name.
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("_(").unwrap_or(rest).trim_start();
    let start = rest.find(['"', '\'', '['])?;
    if start != 0 {
        return None;
    }
    let (rest, quote) = (&rest[start..], rest.as_bytes()[start]);
    let text = if quote == b'[' {
        rest.strip_prefix("[[")?.split("]]").next()?
    } else {
        rest[1..].split(quote as char).next()?
    };
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The plugins switched off, and further plugin folders, in KOReader's
/// settings.
fn switched(home: &Path) -> (Vec<String>, Vec<PathBuf>) {
    use crate::annotations::lua::{self, Value};
    let settings = std::fs::read(home.join("settings.reader.lua")).ok().and_then(|b| lua::parse(&b).ok());
    let Some(Value::Table(settings)) = settings else { return Default::default() };
    let off = match settings.get("plugins_disabled") {
        Some(Value::Table(t)) => {
            t.iter().filter(|(_, v)| matches!(v, Value::Scalar(s) if s == "true")).map(|(k, _)| k.clone()).collect()
        }
        _ => Vec::new(),
    };
    let extra = match settings.get("extra_plugin_paths") {
        Some(Value::Table(t)) => t.values().filter_map(|v| v.string()).map(PathBuf::from).collect(),
        Some(v) => v.string().map(PathBuf::from).into_iter().collect(),
        None => Vec::new(),
    };
    (off, extra)
}

/// Native Rust replacements for KOReader plugins so ZenVerso never shows two
/// instances of any ported plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativePort {
    ZLibrary,
    AnnasArchive,
    KindleLibrary,
    Bookends,
    SleepScreen,
    XRay,
    FileSync,
    Rakuyomi,
    FloatDict,
    BookBasket,
}

/// Maps a KOReader plugin folder name, repo name, or menu ID to its native
/// Rust replacement inside ZenVerso.
pub fn native_route(raw: &str) -> Option<NativePort> {
    let key = raw.trim().to_ascii_lowercase();
    let key = key.strip_suffix(".koplugin").unwrap_or(&key);
    let compact: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if compact.is_empty() {
        return None;
    }
    if compact == "zlib" || compact.contains("zlibrary") {
        return Some(NativePort::ZLibrary);
    }
    if compact == "annas" || compact.contains("annasarchive") || compact.contains("annaarchive") {
        return Some(NativePort::AnnasArchive);
    }
    if compact == "kindle" || compact.starts_with("kindlelib") || compact.starts_with("kindlevirtual") {
        return Some(NativePort::KindleLibrary);
    }
    if compact.contains("bookends") {
        return Some(NativePort::Bookends);
    }
    if compact.contains("sleepscreen") {
        return Some(NativePort::SleepScreen);
    }
    if compact.contains("xray") {
        return Some(NativePort::XRay);
    }
    if compact.contains("filesync") || compact.contains("wirelessfilemanager") {
        return Some(NativePort::FileSync);
    }
    if compact.contains("rakuyomi") {
        return Some(NativePort::Rakuyomi);
    }
    if compact.contains("floatdict") || compact.contains("floatingdict") {
        return Some(NativePort::FloatDict);
    }
    if compact.contains("bookbasket") || compact.contains("irchighway") {
        return Some(NativePort::BookBasket);
    }
    None
}

/// True if a KOReader plugin folder/entry is natively replaced in ZenVerso and
/// must be hidden from KOReader plugin lists and menus.
pub fn is_native_port(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    low == "zenos" || low == "zen_ui" || native_route(&low).is_some()
}

pub fn installed(store: &Store) -> Vec<Installed> {
    let home = host::home(store);
    let (off, extra) = switched(&home);
    let koreader = host::koreader();
    // Every folder KOReader itself loads plugins from.
    let extra = extra.into_iter().map(|dir| koreader.as_ref().map_or_else(|| dir.clone(), |k| k.join(&dir)));
    let folders = std::iter::once((home.join("plugins"), true))
        .chain(koreader.as_ref().map(|dir| (dir.join("plugins"), false)))
        .chain(extra.map(|dir| (dir, false)));
    let mut found: Vec<Installed> = Vec::new();
    for (dir, ours) in folders {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(name) = file.strip_suffix(".koplugin") else { continue };
            // ZenVerso replaces these natively; never list duplicate Lua plugins.
            if is_native_port(name) || found.iter().any(|p| p.name == name) {
                continue;
            }
            let path = entry.path();
            if !path.join("main.lua").is_file() {
                continue;
            }
            let source = std::fs::read_to_string(path.join("_meta.lua")).unwrap_or_default();
            let title = meta(&source, "fullname").unwrap_or_else(|| name.to_owned());
            if is_native_port(&title) {
                continue;
            }
            found.push(Installed {
                title,
                description: meta(&source, "description").unwrap_or_default(),
                receipt: std::fs::read(path.join(RECEIPT)).ok().and_then(|b| serde_json::from_slice(&b).ok()),
                enabled: !off.iter().any(|o| o == name),
                name: name.to_owned(),
                path,
                ours,
            });
        }
    }
    found.sort_by_key(|p| (!p.ours, p.title.to_lowercase()));
    found
}

fn client() -> Client {
    Client::new(Duration::from_secs(15), Duration::from_secs(120), true)
}
fn get(url: &str, query: &[(&str, &str)], limit: u64) -> Result<Vec<u8>> {
    client().get_query(url, query, limit).map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(Deserialize)]
struct Found {
    items: Vec<Listed>,
}
/// The catalogue, most starred first; `words` narrows it.
pub fn browse(words: &str) -> Result<Vec<Listed>> {
    let query = format!("{} topic:koreader-plugin", words.trim());
    let bytes = get(
        "https://api.github.com/search/repositories",
        &[("q", query.trim()), ("sort", "stars"), ("per_page", "100")],
        LIST_LIMIT,
    )?;
    let items = serde_json::from_slice::<Found>(&bytes).context("GitHub's plugin list")?.items;
    Ok(items.into_iter().filter(|p| !is_native_port(p.name())).collect())
}

#[derive(Default, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}
/// The asset to install: a zip naming the plugin, or the only zip there is.
/// Zips for other processors are passed over.
fn pick(assets: &[Asset]) -> Option<&Asset> {
    let other = ["x86", "aarch64", "arm64", "android", "macos", "windows"];
    let zips: Vec<&Asset> = assets
        .iter()
        .filter(|a| a.name.ends_with(".zip") && !other.iter().any(|o| a.name.to_lowercase().contains(o)))
        .collect();
    zips.iter().find(|a| a.name.contains("koplugin")).copied().or_else(|| (zips.len() == 1).then(|| zips[0]))
}
fn latest(repo: &str) -> Release {
    get(&format!("https://api.github.com/repos/{repo}/releases/latest"), &[], LIST_LIMIT)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// A newer release than the installed one, by tag.
pub fn update_for(plugin: &Installed) -> Option<String> {
    let receipt = plugin.receipt.as_ref()?;
    let tag = latest(&receipt.repo).tag_name;
    (!tag.is_empty() && tag != receipt.version).then_some(tag)
}

/// Downloads and installs `repo`, replacing an earlier copy of the plugin
/// only once the new one is unpacked whole. Returns the plugin's name.
pub fn install(store: &Store, repo: &str, branch: &str) -> Result<String> {
    ensure!(
        repo.split('/').count() == 2 && repo.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)),
        "not a GitHub repository"
    );
    let release = latest(repo);
    let (url, version) = match pick(&release.assets) {
        Some(asset) => (asset.browser_download_url.clone(), release.tag_name.clone()),
        None if !release.tag_name.is_empty() => {
            (format!("https://codeload.github.com/{repo}/zip/refs/tags/{}", release.tag_name), release.tag_name.clone())
        }
        None => (format!("https://codeload.github.com/{repo}/zip/refs/heads/{branch}"), branch.to_owned()),
    };
    let zip = get(&url, &[], ZIP_LIMIT).context("downloading the plugin")?;
    let fallback = repo.rsplit('/').next().unwrap_or_default();
    let plugins = host::home(store).join("plugins");
    unpack(&zip, &plugins, fallback, &Receipt { repo: repo.to_owned(), version })
}

/// The plugin's folder in the zip: the one holding `main.lua` and `_meta.lua`
/// (or `main.lua` alone) nearest the top.
fn plugin_root(names: &[String]) -> Option<PathBuf> {
    let with = |file: &str| -> Vec<PathBuf> {
        names
            .iter()
            .map(Path::new)
            .filter(|p| p.ends_with(file))
            .filter_map(|p| p.parent().map(Path::to_owned))
            .collect()
    };
    let (main, meta) = (with("main.lua"), with("_meta.lua"));
    let depth = |p: &&PathBuf| p.components().count();
    main.iter().filter(|p| meta.contains(p)).min_by_key(depth).or_else(|| main.iter().min_by_key(depth)).cloned()
}

fn unpack(bytes: &[u8], plugins: &Path, fallback: &str, receipt: &Receipt) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("not a zip file")?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
    let root = plugin_root(&names).context("no KOReader plugin in this download")?;
    let folder = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // A source zip's folder is `repo-branch`; the repository's name is right.
    let folder = if folder.ends_with(".koplugin") { folder } else { fallback.to_owned() };
    let name = folder.strip_suffix(".koplugin").unwrap_or(&folder).to_owned();
    ensure!(!name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\']), "bad plugin name");
    let staging = plugins.join(format!(".{name}.new"));
    let _ = std::fs::remove_dir_all(&staging);
    let result = (|| {
        let mut left = UNPACKED_LIMIT;
        for i in 0..zip.len() {
            let file = zip.by_index(i)?;
            let Some(path) = file.enclosed_name() else { bail!("unsafe path in the zip") };
            let Ok(inside) = path.strip_prefix(&root) else { continue };
            if file.is_dir() || inside.components().any(|c| !matches!(c, Component::Normal(_))) {
                continue;
            }
            let to = staging.join(inside);
            std::fs::create_dir_all(to.parent().unwrap_or(&staging))?;
            let mode = file.unix_mode();
            let written = std::io::copy(&mut file.take(left + 1), &mut std::fs::File::create(&to)?)?;
            left = left.checked_sub(written).context("the plugin is too large")?;
            if let Some(mode) = mode {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode & 0o755 | 0o600));
            }
        }
        std::fs::write(staging.join(RECEIPT), serde_json::to_vec(receipt)?)?;
        let target = plugins.join(format!("{name}.koplugin"));
        let old = plugins.join(format!(".{name}.old"));
        let _ = std::fs::remove_dir_all(&old);
        if target.exists() {
            std::fs::rename(&target, &old)?;
        }
        if let Err(e) = std::fs::rename(&staging, &target) {
            let _ = std::fs::rename(&old, &target);
            return Err(e.into());
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result.map(|()| name)
}

/// Removes a plugin ZenVerso installed; KOReader's own are never touched.
pub fn remove(store: &Store, plugin: &Installed) -> Result<()> {
    ensure!(plugin.ours && plugin.path.starts_with(host::home(store)), "this plugin belongs to KOReader");
    Ok(std::fs::remove_dir_all(&plugin.path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
    fn receipt() -> Receipt {
        Receipt { repo: "a/b".into(), version: "v1".into() }
    }

    #[test]
    fn meta_reads_plain_translated_and_long_strings() {
        let source = "return { name = 'x', fullname = _(\"My plugin\"), description = _([[Two\n  lines]]) }";
        assert_eq!(meta(source, "fullname").as_deref(), Some("My plugin"));
        assert_eq!(meta(source, "description").as_deref(), Some("Two lines"));
        assert_eq!(meta(source, "version"), None);
    }
    #[test]
    fn installs_release_and_source_zips_and_replaces_the_old_copy() {
        let dir = tempfile::tempdir().unwrap();
        let release =
            zip_of(&[("nice.koplugin/main.lua", "1"), ("nice.koplugin/_meta.lua", ""), ("nice.koplugin/old.lua", "")]);
        assert_eq!(unpack(&release, dir.path(), "other", &receipt()).unwrap(), "nice");
        let source = zip_of(&[
            ("nice.koplugin-main/main.lua", "2"),
            ("nice.koplugin-main/_meta.lua", ""),
            ("nice.koplugin-main/spec/main.lua", ""),
        ]);
        assert_eq!(unpack(&source, dir.path(), "nice.koplugin", &receipt()).unwrap(), "nice");
        let to = dir.path().join("nice.koplugin");
        assert_eq!(std::fs::read_to_string(to.join("main.lua")).unwrap(), "2");
        assert!(!to.join("old.lua").exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    #[test]
    fn refuses_zips_without_a_plugin_or_with_paths_outside() {
        let dir = tempfile::tempdir().unwrap();
        assert!(unpack(&zip_of(&[("readme.md", "")]), dir.path(), "x", &receipt()).is_err());
        let evil = zip_of(&[("x.koplugin/main.lua", ""), ("../evil.lua", "")]);
        assert!(unpack(&evil, dir.path(), "x", &receipt()).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
    #[test]
    fn hides_and_routes_all_eight_native_ports() {
        let cases = [
            ("zlibrary", NativePort::ZLibrary),
            ("Z-Library Search", NativePort::ZLibrary),
            ("annasarchive.koplugin", NativePort::AnnasArchive),
            ("koplugin-annas-archive", NativePort::AnnasArchive),
            ("kindle", NativePort::KindleLibrary),
            ("bookends", NativePort::Bookends),
            ("custom_sleep_screen", NativePort::SleepScreen),
            ("xray", NativePort::XRay),
            ("koreader-xray-plugin", NativePort::XRay),
            ("filesync", NativePort::FileSync),
            ("rakuyomi", NativePort::Rakuyomi),
            ("FloatDict.koplugin", NativePort::FloatDict),
            ("Floating-Dictionary.koplugin", NativePort::FloatDict),
            ("bookbasket.koplugin", NativePort::BookBasket),
            ("bookbasket_open", NativePort::BookBasket),
        ];
        for (name, expected) in cases {
            assert!(is_native_port(name), "should hide {name}");
            assert_eq!(native_route(name), Some(expected));
        }
        assert!(!is_native_port("wallabag"));
        assert!(!is_native_port("kindle-ssh"));
        assert_eq!(native_route("wallabag"), None);
    }
}
