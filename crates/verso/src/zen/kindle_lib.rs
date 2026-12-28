//! Kindle Virtual Library (Option A):
//! - Native pure-Rust **read-only** SQLite 3 reader for `/var/local/cc.db`
//!   (plus optional `-wal` overlay) so we browse Kindle titles, authors,
//!   covers, and reading positions with zero C dependencies and without
//!   needing Amazon's custom ICU collation.
//! - On-device preparation pipeline (matching `kaikozlov/kindle.koplugin`)
//!   that caches readable copies in `zenverso/data/kindle-cache/` using
//!   `kindle-helper`, `kfxdedrm`, or the Kindle's Java runtime on first open
//!   of an uncached KFX/DRM book. Never modifies `/var/local/cc.db` or
//!   `/mnt/us/koreader/`.
use crate::library::{Book, Cover, Metadata, Stamp};
use crate::store::Store;
use crate::zen::host;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DEFAULT_CC_DB: &str = "/var/local/cc.db";
/// Prefix for Kindle Virtual Library book IDs. Uses `-` rather than `:` because
/// Kindle FAT32 storage rejects `:` in `books/<id>.json` filenames (`EINVAL`).
pub const BOOK_ID_PREFIX: &str = "cc-";
const CACHE_DIR_NAME: &str = "kindle-cache";
const CONVERTER_VERSION: u32 = 5;

/// True for current (`cc-`) and legacy (`cc:`) Kindle Virtual Library book IDs.
pub fn is_kindle_book_id(id: &str) -> bool {
    id.starts_with(BOOK_ID_PREFIX) || id.starts_with("cc:")
}

/// Normalizes a current (`cc-`) or legacy (`cc:`) Kindle book ID to a
/// FAT32-safe `cc-<sanitized>` ID.
pub fn normalize_book_id(id: &str) -> String {
    if let Some(rest) = id.strip_prefix("cc:").or_else(|| id.strip_prefix(BOOK_ID_PREFIX)) {
        format!("{BOOK_ID_PREFIX}{}", sanitize_uuid(rest))
    } else {
        id.to_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMode {
    /// Already readable directly by Verso (DRM-free EPUB/PDF/MOBI/FB2/etc.).
    Direct,
    /// Needs on-device conversion/decryption to a cached EPUB in `kindle-cache/`.
    Convert,
    /// Cloud-only (no local file) or unsupported format.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KindleEntry {
    pub uuid: String,
    pub title: String,
    pub authors: String,
    pub source_path: Option<PathBuf>,
    pub thumbnail_path: Option<PathBuf>,
    pub cover_key: Option<String>,
    pub cached_imported_path: Option<PathBuf>,
    pub mime_type: String,
    pub cde_key: String,
    pub is_drm: bool,
    /// Reading progress in `0.0..=100.0` from `p_percentFinished`.
    pub percent_finished: f32,
    pub last_access: u64,
    pub size_bytes: u64,
    pub open_mode: OpenMode,
}

impl KindleEntry {
    pub fn book_id(&self) -> String {
        format!("{BOOK_ID_PREFIX}{}", sanitize_uuid(&self.uuid))
    }

    /// Converts this catalog entry into a Verso `Book` for display in the
    /// native Library view (lightweight; no ZIP parsing on the UI thread).
    pub fn to_book(&self, store: &Store) -> Book {
        let path = self
            .cached_imported_path
            .clone()
            .or_else(|| self.source_path.clone())
            .unwrap_or_else(|| cache_epub_path(store, &self.uuid));
        let stamp = Stamp { size: self.size_bytes, modified_secs: self.last_access, modified_nanos: 0 };
        let id = self.book_id();
        Book {
            id: id.clone(),
            annotation_id: id.clone(),
            legacy_id: id,
            path,
            stamp,
            metadata: Metadata { title: self.title.clone(), authors: self.authors.clone(), ..Metadata::default() },
            cover: self.cover_key.clone().map(Cover::Ready).unwrap_or_default(),
            fingerprint: String::new(),
            fingerprint_attempted: false,
            error: None,
            available: self.open_mode != OpenMode::Unavailable,
            metadata_pending: false,
            drm_protected: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CacheMeta {
    version: u32,
    uuid: String,
    source_path: String,
    source_size: u64,
    source_mtime: u64,
    cde_key: String,
}

pub fn cc_db_path() -> PathBuf {
    std::env::var_os("VERSO_CC_DB").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DEFAULT_CC_DB))
}

pub fn cache_dir(store: &Store) -> PathBuf {
    store.root().join(CACHE_DIR_NAME)
}

pub fn is_in_cache(store: &Store, path: &Path) -> bool {
    path.starts_with(cache_dir(store))
}

fn sanitize_uuid(uuid: &str) -> String {
    let clean: String =
        uuid.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    if clean.is_empty() { "unknown".to_owned() } else { clean }
}

pub fn cache_epub_path(store: &Store, uuid: &str) -> PathBuf {
    cache_dir(store).join(format!("{}.epub", sanitize_uuid(uuid)))
}

fn cache_meta_path(store: &Store, uuid: &str) -> PathBuf {
    cache_dir(store).join(format!("{}.json", sanitize_uuid(uuid)))
}

fn cache_positions_path(store: &Store, uuid: &str) -> PathBuf {
    cache_dir(store).join(format!("{}.positions.json", sanitize_uuid(uuid)))
}

/// True when `path` is a real ZIP-packaged EPUB (magic `PK\x03\x04`, valid
/// central directory, and at least one EPUB entry). Rejects raw JSON position
/// maps, error pages, empty files, and truncated archives.
pub fn is_valid_epub(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() || &magic != b"PK\x03\x04" {
        return false;
    }
    if file.seek(SeekFrom::Start(0)).is_err() {
        return false;
    }
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    if archive.is_empty() {
        return false;
    }
    (0..archive.len()).any(|i| {
        archive.by_index_raw(i).ok().and_then(|f| f.name().ok().map(|n| n.to_ascii_lowercase())).is_some_and(|lower| {
            lower == "mimetype"
                || lower == "meta-inf/container.xml"
                || lower.ends_with(".opf")
                || lower.ends_with(".xhtml")
                || lower.ends_with(".html")
                || lower.ends_with(".htm")
        })
    })
}

/// Checks that `path` looks like a real book matching its extension before
/// handing it to the reader.
pub fn validate_book_file(path: &Path) -> Result<()> {
    use std::io::Read;
    ensure!(path.is_file(), "book file not found: {}", path.display());
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "epub" => ensure!(is_valid_epub(path), "file is not a valid EPUB"),
        "cbz" => {
            let mut file = std::fs::File::open(path)?;
            let mut magic = [0u8; 4];
            ensure!(file.read_exact(&mut magic).is_ok() && &magic == b"PK\x03\x04", "file is not a valid CBZ");
            let archive = zip::ZipArchive::new(std::fs::File::open(path)?).context("file is not a valid CBZ")?;
            ensure!(!archive.is_empty(), "CBZ archive is empty");
        }
        "pdf" => {
            let mut file = std::fs::File::open(path)?;
            let mut head = [0u8; 1024];
            let n = file.read(&mut head)?;
            ensure!(head[..n].windows(5).any(|w| w == b"%PDF-"), "file is not a valid PDF");
        }
        "mobi" | "azw" | "azw3" | "prc" => {
            let mut file = std::fs::File::open(path)?;
            let mut head = [0u8; 68];
            let n = file.read(&mut head)?;
            ensure!(
                n >= 68 && (&head[60..68] == b"BOOKMOBI" || &head[60..68] == b"TEXtREAd"),
                "file is not a valid MOBI/AZW book"
            );
        }
        "kfx" => bail!("KFX books must be converted before opening"),
        _ => {
            let len = std::fs::metadata(path)?.len();
            ensure!(len > 0, "book file is empty");
        }
    }
    Ok(())
}

/// Deletes a bad cached copy in `kindle-cache/` and its sibling metadata/position
/// files so it can never be reopened. Never deletes files outside `kindle-cache/`.
pub fn purge_cached_copy(store: &Store, path: &Path) {
    if !is_in_cache(store, path) {
        return;
    }
    let _ = std::fs::remove_file(path);
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        let dir = cache_dir(store);
        let _ = std::fs::remove_file(dir.join(format!("{stem}.json")));
        let _ = std::fs::remove_file(dir.join(format!("{stem}.positions.json")));
    }
}

fn source_sig(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((meta.len(), mtime))
}

/// Returns the cached EPUB path if it exists, is a valid EPUB, and matches the
/// current source file. Invalid cached files are deleted automatically.
pub fn fresh_cached_epub(store: &Store, entry: &KindleEntry) -> Option<PathBuf> {
    let epub = cache_epub_path(store, &entry.uuid);
    if !epub.is_file() {
        return None;
    }
    if !is_valid_epub(&epub) {
        log::warn!("removing invalid cached EPUB {}", epub.display());
        purge_cached_copy(store, &epub);
        return None;
    }
    let meta_raw = std::fs::read(cache_meta_path(store, &entry.uuid)).ok()?;
    let meta: CacheMeta = serde_json::from_slice(&meta_raw).ok()?;
    if meta.version != CONVERTER_VERSION {
        return None;
    }
    let src = entry.source_path.as_deref()?;
    let (size, mtime) = source_sig(src)?;
    (meta.source_size == size && meta.source_mtime == mtime).then_some(epub)
}

/// Clears all prepared books in `zenverso/data/kindle-cache/`.
pub fn clear_cache(store: &Store) -> Result<usize> {
    let dir = cache_dir(store);
    if !dir.exists() {
        return Ok(0);
    }
    let mut removed = 0usize;
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            std::fs::remove_file(&path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Scans `/var/local/cc.db` (or `$VERSO_CC_DB`) strictly read-only.
pub fn scan_default() -> Result<Vec<KindleEntry>> {
    scan_db(&cc_db_path())
}

/// Scans `/var/local/cc.db` strictly read-only on a background thread and
/// caches Kindle cover thumbnails + imported status so the UI thread never
/// parses ZIPs or reads image files synchronously.
pub fn scan_default_for(store: &Store) -> Result<Vec<KindleEntry>> {
    let mut entries = scan_default()?;
    for entry in &mut entries {
        entry.cached_imported_path = existing_imported_path(store, entry);
        entry.cover_key = cache_thumbnail_cover(store, entry);
    }
    Ok(entries)
}

fn cache_thumbnail_cover(store: &Store, entry: &KindleEntry) -> Option<String> {
    let thumb = entry.thumbnail_path.as_deref()?;
    if !thumb.is_file() {
        return None;
    }
    let key = format!("kindle-{}", sanitize_uuid(&entry.uuid));
    let dest = store.cover_path(&key);
    if dest.is_file() {
        return Some(key);
    }
    let img = image::open(thumb).ok()?;
    let mut png_bytes = Vec::new();
    let mut cur = std::io::Cursor::new(&mut png_bytes);
    img.write_to(&mut cur, image::ImageFormat::Png).ok()?;
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    crate::store::atomic_bytes(&dest, &png_bytes).ok()?;
    Some(key)
}

pub fn scan_db(path: &Path) -> Result<Vec<KindleEntry>> {
    ensure!(path.is_file(), "Kindle catalog not found at {}", path.display());
    let db = SqliteReadOnly::open(path).with_context(|| format!("reading {}", path.display()))?;
    let (cols, rows) = db.read_table("Entries").context("reading Entries table from cc.db")?;
    let col_idx = |name: &str| cols.iter().position(|c| c.eq_ignore_ascii_case(name));

    let i_uuid = col_idx("p_uuid");
    let i_loc = col_idx("p_location");
    let i_title = col_idx("p_titles_0_nominal");
    let i_coll = col_idx("p_titles_0_collation");
    let i_credits = col_idx("j_credits");
    let i_mime = col_idx("p_mimeType");
    let i_cde = col_idx("p_cdeKey");
    let i_drm = col_idx("p_isDRMProtected");
    let i_disk = col_idx("p_diskUsage");
    let i_size = col_idx("p_contentSize");
    let i_type = col_idx("p_type");
    let i_visible = col_idx("p_isVisibleInHome");
    let i_archived = col_idx("p_isArchived");
    let i_thumb = col_idx("p_thumbnail");
    let i_pct = col_idx("p_percentFinished");
    let i_access = col_idx("p_lastAccess");

    fn get(row: &[SqlVal], idx: Option<usize>) -> Option<&SqlVal> {
        row.get(idx?)
    }

    let mut entries = Vec::new();
    for row in rows {
        if let Some(v) = get(&row, i_type)
            && v.as_str() != Some("Entry:Item")
        {
            continue;
        }
        if let Some(v) = get(&row, i_visible)
            && v.as_i64() != Some(1)
        {
            continue;
        }
        if let Some(v) = get(&row, i_archived)
            && v.as_i64().unwrap_or(0) != 0
        {
            continue;
        }
        let mime = get(&row, i_mime).and_then(SqlVal::as_str).unwrap_or("").to_owned();
        if !matches!(
            mime.as_str(),
            "application/x-kfx-ebook"
                | "application/x-mobipocket-ebook"
                | "application/vnd.amazon.ebook"
                | "application/epub+zip"
                | "application/pdf"
        ) {
            continue;
        }
        let uuid = get(&row, i_uuid).and_then(SqlVal::as_str).unwrap_or("").trim().to_owned();
        if uuid.is_empty() {
            continue;
        }
        let loc_str = get(&row, i_loc).and_then(SqlVal::as_str).unwrap_or("").trim();
        let source_path = (!loc_str.is_empty()).then(|| PathBuf::from(loc_str));
        let title = get(&row, i_title)
            .and_then(SqlVal::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| get(&row, i_coll).and_then(SqlVal::as_str))
            .unwrap_or("Untitled")
            .trim()
            .to_owned();
        let authors = parse_credits(get(&row, i_credits).and_then(SqlVal::as_str).unwrap_or(""));
        let cde_key = get(&row, i_cde).and_then(SqlVal::as_str).unwrap_or("").to_owned();
        let is_drm = get(&row, i_drm).and_then(SqlVal::as_i64).unwrap_or(0) == 1
            || get(&row, i_drm).and_then(SqlVal::as_str) == Some("1");
        let size_bytes = get(&row, i_disk)
            .and_then(SqlVal::as_i64)
            .or_else(|| get(&row, i_size).and_then(SqlVal::as_i64))
            .unwrap_or(0)
            .max(0) as u64;
        let thumb_str = get(&row, i_thumb).and_then(SqlVal::as_str).unwrap_or("").trim();
        let thumbnail_path = (!thumb_str.is_empty()).then(|| PathBuf::from(thumb_str));
        let percent_finished = get(&row, i_pct).and_then(SqlVal::as_f64).unwrap_or(0.0).clamp(0.0, 100.0) as f32;
        let last_access = get(&row, i_access).and_then(SqlVal::as_i64).unwrap_or(0).max(0) as u64;

        let open_mode = classify_open_mode(&mime, is_drm, source_path.as_deref());
        entries.push(KindleEntry {
            uuid,
            title,
            authors,
            source_path,
            thumbnail_path,
            cover_key: None,
            cached_imported_path: None,
            mime_type: mime,
            cde_key,
            is_drm,
            percent_finished,
            last_access,
            size_bytes,
            open_mode,
        });
    }

    entries.sort_by_key(|a| a.title.to_lowercase());
    Ok(entries)
}

fn classify_open_mode(mime: &str, is_drm: bool, source: Option<&Path>) -> OpenMode {
    let Some(path) = source else { return OpenMode::Unavailable };
    if path.as_os_str().is_empty() {
        return OpenMode::Unavailable;
    }
    match mime {
        "application/x-kfx-ebook" => OpenMode::Convert,
        "application/epub+zip" | "application/pdf" if !is_drm => OpenMode::Direct,
        "application/x-mobipocket-ebook" | "application/vnd.amazon.ebook" => {
            if is_drm {
                OpenMode::Convert
            } else {
                OpenMode::Direct
            }
        }
        _ => OpenMode::Unavailable,
    }
}

fn parse_credits(json_str: &str) -> String {
    if json_str.trim().is_empty() {
        return String::new();
    }
    if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(json_str) {
        let names: Vec<String> = arr
            .iter()
            .filter_map(|item| {
                item.get("name")
                    .and_then(|n| n.get("display"))
                    .and_then(|d| d.as_str())
                    .or_else(|| item.get("display").and_then(|d| d.as_str()))
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
            .collect();
        if !names.is_empty() {
            return names.join(", ");
        }
    }
    String::new()
}

/// Prepares a readable copy of `entry` for Verso's reader:
/// 1. Returns immediately if already cached and up to date, or if DRM-free & directly readable.
/// 2. Otherwise invokes the on-device `kindle-helper` / `kfxdedrm` / Java helper pipeline
///    to convert and cache an EPUB under `zenverso/data/kindle-cache/`.
pub fn prepare_book(store: &Store, entry: &KindleEntry) -> Result<PathBuf> {
    if let Some(cached) = fresh_cached_epub(store, entry) {
        return Ok(cached);
    }
    let src = entry.source_path.as_deref().context("book is cloud-only and not downloaded on this Kindle")?;
    ensure!(src.exists(), "book file not found on device: {}", src.display());

    if entry.open_mode == OpenMode::Direct {
        validate_book_file(src).with_context(|| format!("{} isn't a valid book", entry.title))?;
        return Ok(src.to_path_buf());
    }
    ensure!(entry.open_mode == OpenMode::Convert, "this Kindle format cannot be opened");

    let dir = cache_dir(store);
    std::fs::create_dir_all(&dir)?;
    let stem = sanitize_uuid(&entry.uuid);
    let out = cache_epub_path(store, &entry.uuid);
    // Temp file MUST end in `.epub` because `kindle-helper` derives its
    // position-map path via `re.sub(r"\.epub$", ".positions.json", output_path)`;
    // any other suffix (like `.epub.part`) makes `map_path == output_path` and
    // overwrites the converted EPUB with raw JSON!
    let tmp = dir.join(format!(".part_{stem}.epub"));
    let tmp_positions = dir.join(format!(".part_{stem}.positions.json"));
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&tmp_positions);

    let converted = run_conversion_pipeline(store, src, &tmp, &dir);
    if let Err(err) = converted {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&tmp_positions);
        return Err(err);
    }
    if !tmp.is_file() || !is_valid_epub(&tmp) {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&tmp_positions);
        purge_cached_copy(store, &out);
        bail!("converted file isn't a valid EPUB; removed bad copy");
    }
    std::fs::rename(&tmp, &out)?;
    if tmp_positions.is_file() {
        let _ = std::fs::rename(&tmp_positions, cache_positions_path(store, &entry.uuid));
    }

    if let Some((size, mtime)) = source_sig(src) {
        let meta = CacheMeta {
            version: CONVERTER_VERSION,
            uuid: entry.uuid.clone(),
            source_path: src.to_string_lossy().into_owned(),
            source_size: size,
            source_mtime: mtime,
            cde_key: entry.cde_key.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&meta) {
            let _ = crate::store::atomic_bytes(&cache_meta_path(store, &entry.uuid), &bytes);
        }
    }
    Ok(out)
}

/// Target path inside the user's `Books/` folder for an imported Kindle book.
pub fn imported_book_path(store: &Store, entry: &KindleEntry) -> PathBuf {
    let dir = crate::zen::sources::folder(store);
    let ext = match entry.open_mode {
        OpenMode::Direct => entry
            .source_path
            .as_deref()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty())
            .unwrap_or("epub"),
        _ => "epub",
    };
    let clean_title = entry.title.trim();
    let title = if clean_title.is_empty() || clean_title.eq_ignore_ascii_case("untitled") {
        let short_id: String = sanitize_uuid(&entry.uuid).chars().take(8).collect();
        format!("Untitled ({short_id})")
    } else {
        clean_title.to_owned()
    };
    dir.join(crate::zen::sources::safe_file_name(&title, &entry.authors, ext))
}

/// Returns the imported book's path in `Books/` if it is already there and valid.
pub fn existing_imported_path(store: &Store, entry: &KindleEntry) -> Option<PathBuf> {
    let dest = imported_book_path(store, entry);
    if dest.is_file() && validate_book_file(&dest).is_ok() { Some(dest) } else { None }
}

/// Moves/imports a Kindle Library book into the user's `Books/` library folder
/// (converting KFX/DRM to a verified EPUB if needed, or copying a DRM-free
/// file). Amazon's original file in `/mnt/us/documents/` is never modified or
/// deleted; any temporary cache copy in `kindle-cache/` is cleaned up once the
/// book is safely in `Books/`.
pub fn import_to_books(store: &Store, entry: &KindleEntry) -> Result<(PathBuf, Option<Book>)> {
    if let Some(existing) = existing_imported_path(store, entry) {
        let book = crate::zen::sources::find_in_library(store, &existing, &entry.title, &entry.authors);
        return Ok((existing, book));
    }
    let ready = prepare_book(store, entry)?;
    validate_book_file(&ready).with_context(|| format!("{} isn't a valid book", entry.title))?;
    let dest = imported_book_path(store, entry);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = std::fs::read(&ready).with_context(|| format!("reading prepared book {}", ready.display()))?;
    crate::store::atomic_bytes(&dest, &bytes).with_context(|| format!("saving to {}", dest.display()))?;
    validate_book_file(&dest).with_context(|| format!("verifying {}", dest.display()))?;
    // Remove redundant copy from kindle-cache/ now that it lives in Books/.
    if is_in_cache(store, &ready) {
        purge_cached_copy(store, &ready);
    }
    crate::zen::sources::mark_arrived();
    let book = crate::zen::sources::register_in_library(store, &dest, &entry.title, &entry.authors);
    Ok((dest, book))
}

/// Runs the on-device KFX/DRM conversion pipeline matching `kaikozlov/kindle.koplugin`:
/// 1. `kindle-helper convert --input <src> --output <out> --cache-dir <dir>`
///    (looked up read-only in `zenverso/data/koreader/plugins/kindle.koplugin/` or
///    `/mnt/us/koreader/plugins/kindle.koplugin/` or `$ZEN_KINDLE_HELPER`).
/// 2. Fallback to native `kfxdedrm` extractor (`/mnt/us/extensions/kfxdedrm/bin/` or
///    `/mnt/us/extensions/kfxdedrm-scriptlet/bin/`) combined with on-device Java
///    (`/usr/java/bin/java` or `/usr/java/bin/cvm`) when present.
fn run_conversion_pipeline(store: &Store, input: &Path, output: &Path, cache: &Path) -> Result<()> {
    if let Some(helper) = find_kindle_helper(store) {
        let out = Command::new(&helper)
            .args([
                "convert",
                "--input",
                &input.to_string_lossy(),
                "--output",
                &output.to_string_lossy(),
                "--cache-dir",
                &cache.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("starting {}", helper.display()))?;
        if out.status.success() && output.is_file() {
            return Ok(());
        }
        // Check JSON response on stdout from kindle-helper.
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
            if val.get("ok").and_then(|v| v.as_bool()) == Some(true) && output.is_file() {
                return Ok(());
            }
            if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
                bail!("Kindle helper: {msg}");
            }
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("Kindle helper failed: {}", stderr.trim());
    }

    if let Some(kfxdedrm) = find_kfxdedrm_bin() {
        let mut cmd = Command::new(&kfxdedrm);
        cmd.arg(input).arg(output).stdin(Stdio::null());
        if let Some(java) = find_kindle_java() {
            cmd.env("KINDLE_JAVA", java);
        }
        let out = cmd.output().with_context(|| format!("starting {}", kfxdedrm.display()))?;
        if out.status.success() && output.is_file() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("kfxdedrm failed: {}", stderr.trim());
    }

    bail!(
        "no on-device KFX converter found (install kindle.koplugin's kindle-helper or kfxdedrm in /mnt/us/extensions/kfxdedrm/bin/)"
    )
}

fn find_kindle_helper(store: &Store) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(env_path) = std::env::var_os("ZEN_KINDLE_HELPER") {
        candidates.push(PathBuf::from(env_path));
    }
    candidates.push(store.root().join("kindle-helper"));
    candidates.push(host::home(store).join("plugins/kindle.koplugin/kindle-helper"));
    if let Some(ko) = host::koreader() {
        candidates.push(ko.join("plugins/kindle.koplugin/kindle-helper"));
    }
    if let Some(root) = crate::store::storage_root() {
        candidates.push(root.join("koreader/plugins/kindle.koplugin/kindle-helper"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn find_kfxdedrm_bin() -> Option<PathBuf> {
    let root = crate::store::storage_root().unwrap_or_else(|| PathBuf::from("/mnt/us"));
    let candidates =
        [root.join("extensions/kfxdedrm/bin/kfxdedrm"), root.join("extensions/kfxdedrm-scriptlet/bin/kfxdedrm")];
    candidates.into_iter().find(|p| p.is_file())
}

fn find_kindle_java() -> Option<PathBuf> {
    let candidates = [PathBuf::from("/usr/java/bin/java"), PathBuf::from("/usr/java/bin/cvm")];
    candidates.into_iter().find(|p| p.is_file())
}

// ============================================================================
// Pure-Rust read-only SQLite 3 binary file reader (supports B-tree table pages,
// overflow chains, and optional `-wal` write-ahead log frames).
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

#[derive(Clone, Debug, PartialEq)]
enum SqlVal {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SqlVal {
    fn as_str(&self) -> Option<&str> {
        match self {
            SqlVal::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            SqlVal::Int(n) => Some(*n),
            SqlVal::Float(f) => Some(*f as i64),
            SqlVal::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            SqlVal::Float(f) => Some(*f),
            SqlVal::Int(n) => Some(*n as f64),
            SqlVal::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
}

struct SqliteReadOnly {
    data: Vec<u8>,
    page_size: usize,
    usable_size: usize,
    encoding: TextEncoding,
    wal_pages: HashMap<u32, Vec<u8>>,
}

impl SqliteReadOnly {
    fn open(path: &Path) -> Result<Self> {
        let data = std::fs::read(path)?;
        ensure!(data.len() >= 100 && &data[..16] == b"SQLite format 3\0", "not a valid SQLite 3 database");
        let raw_ps = u16::from_be_bytes([data[16], data[17]]);
        let page_size = if raw_ps == 1 { 65536 } else { usize::from(raw_ps) };
        ensure!(page_size >= 512 && page_size.is_power_of_two(), "invalid SQLite page size");
        let reserved = usize::from(data[20]);
        let usable_size = page_size.saturating_sub(reserved);
        ensure!(usable_size >= 480, "invalid SQLite usable page size");
        let enc_raw = u32::from_be_bytes([data[56], data[57], data[58], data[59]]);
        let encoding = match enc_raw {
            2 => TextEncoding::Utf16Le,
            3 => TextEncoding::Utf16Be,
            _ => TextEncoding::Utf8,
        };

        let wal_path = PathBuf::from(format!("{}-wal", path.display()));
        let wal_pages =
            if wal_path.is_file() { read_wal_frames(&wal_path, page_size).unwrap_or_default() } else { HashMap::new() };
        Ok(Self { data, page_size, usable_size, encoding, wal_pages })
    }

    fn page(&self, num: u32) -> Result<&[u8]> {
        ensure!(num >= 1, "SQLite page 0 is invalid");
        if let Some(p) = self.wal_pages.get(&num) {
            return Ok(p.as_slice());
        }
        let start = (num as usize - 1).checked_mul(self.page_size).context("page offset overflow")?;
        let end = start.checked_add(self.page_size).context("page end overflow")?;
        self.data.get(start..end).ok_or_else(|| anyhow!("SQLite page {num} out of bounds"))
    }

    fn read_table(&self, table_name: &str) -> Result<(Vec<String>, Vec<Vec<SqlVal>>)> {
        // Page 1 is always `sqlite_master` (`type, name, tbl_name, rootpage, sql`).
        let master_rows = self.scan_table_btree(1)?;
        let mut root_page: Option<u32> = None;
        let mut create_sql: Option<String> = None;
        for row in master_rows {
            let kind = row.first().and_then(SqlVal::as_str).unwrap_or("");
            let name = row.get(1).and_then(SqlVal::as_str).unwrap_or("");
            if kind.eq_ignore_ascii_case("table") && name.eq_ignore_ascii_case(table_name) {
                root_page = row.get(3).and_then(SqlVal::as_i64).and_then(|n| u32::try_from(n).ok());
                create_sql = row.get(4).and_then(SqlVal::as_str).map(str::to_owned);
                break;
            }
        }
        let root = root_page.with_context(|| format!("table `{table_name}` not found"))?;
        let sql = create_sql.with_context(|| format!("CREATE TABLE SQL missing for `{table_name}`"))?;
        let columns = parse_create_table_columns(&sql);
        let rows = self.scan_table_btree(root)?;
        Ok((columns, rows))
    }

    fn scan_table_btree(&self, page_num: u32) -> Result<Vec<Vec<SqlVal>>> {
        let mut out = Vec::new();
        let mut visited = std::collections::HashSet::new();
        self.visit_table_page(page_num, &mut visited, &mut out)?;
        Ok(out)
    }

    fn visit_table_page(
        &self,
        page_num: u32,
        visited: &mut std::collections::HashSet<u32>,
        out: &mut Vec<Vec<SqlVal>>,
    ) -> Result<()> {
        if !visited.insert(page_num) {
            return Ok(());
        }
        let page = self.page(page_num)?;
        let hdr = if page_num == 1 { 100 } else { 0 };
        ensure!(hdr + 8 <= page.len(), "truncated B-tree page header");
        let page_type = page[hdr];
        let cell_count = u16::from_be_bytes([page[hdr + 3], page[hdr + 4]]) as usize;
        match page_type {
            0x05 => {
                // Table B-tree interior page
                ensure!(hdr + 12 <= page.len(), "truncated B-tree interior header");
                let right_child = u32::from_be_bytes([page[hdr + 8], page[hdr + 9], page[hdr + 10], page[hdr + 11]]);
                let ptr_start = hdr + 12;
                let mut children = Vec::with_capacity(cell_count.saturating_add(1));
                for i in 0..cell_count {
                    let off = ptr_start + i * 2;
                    let Some(cell_bytes) = page.get(off..off + 2) else { break };
                    let cell_off = u16::from_be_bytes([cell_bytes[0], cell_bytes[1]]) as usize;
                    if let Some(left_bytes) = page.get(cell_off..cell_off + 4) {
                        let left = u32::from_be_bytes([left_bytes[0], left_bytes[1], left_bytes[2], left_bytes[3]]);
                        children.push(left);
                    }
                }
                children.push(right_child);
                for child in children {
                    self.visit_table_page(child, visited, out)?;
                }
            }
            0x0d => {
                // Table B-tree leaf page
                let ptr_start = hdr + 8;
                let x = self.usable_size.saturating_sub(35);
                let m = ((self.usable_size.saturating_sub(12)) * 32 / 255).saturating_sub(23);
                let overflow_mod = self.usable_size.saturating_sub(4).max(1);
                for i in 0..cell_count {
                    let off = ptr_start + i * 2;
                    let Some(cell_bytes) = page.get(off..off + 2) else { break };
                    let cell_off = u16::from_be_bytes([cell_bytes[0], cell_bytes[1]]) as usize;
                    if cell_off >= page.len() {
                        continue;
                    }
                    let slice = &page[cell_off..];
                    let Some((payload_len_u64, n1)) = read_varint(slice) else { continue };
                    let Some((_rowid, n2)) = read_varint(&slice[n1..]) else { continue };
                    let p = payload_len_u64 as usize;
                    let Some(body) = slice.get(n1 + n2..) else { continue };
                    let payload = if p <= x {
                        body.get(..p).map(|b| b.to_vec())
                    } else {
                        let k = m + (p.saturating_sub(m) % overflow_mod);
                        let local = if k <= x { k } else { m };
                        self.assemble_overflow(body, local, p).ok()
                    };
                    if let Some(payload) = payload
                        && let Ok(row) = parse_record(&payload, self.encoding)
                    {
                        out.push(row);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn assemble_overflow(&self, body: &[u8], local: usize, total: usize) -> Result<Vec<u8>> {
        ensure!(body.len() >= local + 4, "truncated overflow pointer");
        let mut buf = Vec::with_capacity(total);
        buf.extend_from_slice(&body[..local]);
        let mut next = u32::from_be_bytes([body[local], body[local + 1], body[local + 2], body[local + 3]]);
        let chunk_cap = self.usable_size.saturating_sub(4);
        let mut hops = 0usize;
        while buf.len() < total && next != 0 && hops < 4096 {
            hops += 1;
            let ov = self.page(next)?;
            next = u32::from_be_bytes([ov[0], ov[1], ov[2], ov[3]]);
            let take = (total - buf.len()).min(chunk_cap);
            ensure!(4 + take <= ov.len(), "truncated overflow page");
            buf.extend_from_slice(&ov[4..4 + take]);
        }
        ensure!(buf.len() == total, "incomplete overflow payload");
        Ok(buf)
    }
}

/// Reads committed frames from a SQLite WAL file (if present and matching
/// `page_size`).
fn read_wal_frames(wal_path: &Path, page_size: usize) -> Result<HashMap<u32, Vec<u8>>> {
    let wal = std::fs::read(wal_path)?;
    if wal.len() < 32 {
        return Ok(HashMap::new());
    }
    let magic = u32::from_be_bytes([wal[0], wal[1], wal[2], wal[3]]);
    if magic != 0x377f_0682 && magic != 0x377f_0683 {
        return Ok(HashMap::new());
    }
    let wal_ps = u32::from_be_bytes([wal[8], wal[9], wal[10], wal[11]]) as usize;
    if wal_ps != page_size {
        return Ok(HashMap::new());
    }
    let salt1 = &wal[16..20];
    let salt2 = &wal[20..24];
    let frame_size = 24 + page_size;
    let mut committed = HashMap::new();
    let mut pending: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut pos = 32;
    while pos + frame_size <= wal.len() {
        let hdr = &wal[pos..pos + 24];
        if &hdr[8..12] != salt1 || &hdr[12..16] != salt2 {
            break;
        }
        let pgno = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let db_size = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        let page_bytes = wal[pos + 24..pos + frame_size].to_vec();
        if pgno >= 1 {
            pending.push((pgno, page_bytes));
        }
        if db_size > 0 {
            for (p, bytes) in pending.drain(..) {
                committed.insert(p, bytes);
            }
        }
        pos += frame_size;
    }
    Ok(committed)
}

fn read_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value: u64 = 0;
    for (i, &b) in bytes.iter().take(9).enumerate() {
        if i == 8 {
            value = (value << 8) | u64::from(b);
            return Some((value, 9));
        }
        value = (value << 7) | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

fn decode_sql_text(bytes: &[u8], encoding: TextEncoding) -> String {
    match encoding {
        TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        TextEncoding::Utf16Le => {
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
            String::from_utf16_lossy(&units)
        }
        TextEncoding::Utf16Be => {
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_be_bytes(c)).collect();
            String::from_utf16_lossy(&units)
        }
    }
}

fn parse_record(payload: &[u8], encoding: TextEncoding) -> Result<Vec<SqlVal>> {
    let (hdr_len_u64, mut pos) = read_varint(payload).context("record header varint")?;
    let hdr_len = hdr_len_u64 as usize;
    ensure!(hdr_len <= payload.len() && hdr_len >= pos, "invalid record header length");
    let mut serials = Vec::new();
    while pos < hdr_len {
        let (st, n) = read_varint(&payload[pos..hdr_len]).context("serial type varint")?;
        serials.push(st);
        pos += n;
    }
    let mut data_pos = hdr_len;
    let mut values = Vec::with_capacity(serials.len());
    for st in serials {
        let val = match st {
            0 => SqlVal::Null,
            1 => {
                let b = take_bytes(payload, &mut data_pos, 1)?;
                SqlVal::Int(i64::from(b[0] as i8))
            }
            2 => {
                let b = take_bytes(payload, &mut data_pos, 2)?;
                SqlVal::Int(i64::from(i16::from_be_bytes([b[0], b[1]])))
            }
            3 => {
                let b = take_bytes(payload, &mut data_pos, 3)?;
                let sign = if b[0] & 0x80 != 0 { 0xff } else { 0x00 };
                SqlVal::Int(i64::from(i32::from_be_bytes([sign, b[0], b[1], b[2]])))
            }
            4 => {
                let b = take_bytes(payload, &mut data_pos, 4)?;
                SqlVal::Int(i64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])))
            }
            5 => {
                let b = take_bytes(payload, &mut data_pos, 6)?;
                let sign = if b[0] & 0x80 != 0 { 0xff } else { 0x00 };
                SqlVal::Int(i64::from_be_bytes([sign, sign, b[0], b[1], b[2], b[3], b[4], b[5]]))
            }
            6 => {
                let b = take_bytes(payload, &mut data_pos, 8)?;
                SqlVal::Int(i64::from_be_bytes(b.try_into().unwrap()))
            }
            7 => {
                let b = take_bytes(payload, &mut data_pos, 8)?;
                SqlVal::Float(f64::from_be_bytes(b.try_into().unwrap()))
            }
            8 => SqlVal::Int(0),
            9 => SqlVal::Int(1),
            10 | 11 => SqlVal::Null,
            n if n >= 12 && n % 2 == 0 => {
                let len = ((n - 12) / 2) as usize;
                let b = take_bytes(payload, &mut data_pos, len)?;
                SqlVal::Blob(b.to_vec())
            }
            n if n >= 13 && n % 2 == 1 => {
                let len = ((n - 13) / 2) as usize;
                let b = take_bytes(payload, &mut data_pos, len)?;
                SqlVal::Text(decode_sql_text(b, encoding))
            }
            _ => SqlVal::Null,
        };
        values.push(val);
    }
    Ok(values)
}

fn take_bytes<'a>(buf: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8]> {
    let end = pos.checked_add(len).context("record overflow")?;
    let slice = buf.get(*pos..end).context("truncated record field")?;
    *pos = end;
    Ok(slice)
}

fn strip_sql_comments(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut chars = sql.chars().peekable();
    let mut in_quote: Option<char> = None;
    while let Some(ch) = chars.next() {
        if let Some(q) = in_quote {
            out.push(ch);
            if ch == q {
                in_quote = None;
            }
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            in_quote = Some(ch);
            out.push(ch);
        } else if ch == '-' && chars.peek() == Some(&'-') {
            chars.next();
            for c in chars.by_ref() {
                if c == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Extracts ordered column names from a `CREATE TABLE ... (col1 TYPE, col2 TYPE, ...)` DDL.
fn parse_create_table_columns(sql: &str) -> Vec<String> {
    let clean = strip_sql_comments(sql);
    let Some(open) = clean.find('(') else { return Vec::new() };
    let Some(close) = clean.rfind(')') else { return Vec::new() };
    if close <= open {
        return Vec::new();
    }
    let body = &clean[open + 1..close];
    let mut cols = Vec::new();
    let mut depth = 0i32;
    let mut in_quote: Option<char> = None;
    let mut start = 0usize;
    for (i, ch) in body.char_indices() {
        if let Some(q) = in_quote {
            if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => in_quote = Some(ch),
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                push_col(&mut cols, &body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    push_col(&mut cols, &body[start..]);
    cols
}

fn push_col(cols: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let upper = trimmed.to_ascii_uppercase();
    for kw in ["PRIMARY ", "UNIQUE ", "FOREIGN ", "CHECK ", "CONSTRAINT "] {
        if upper.starts_with(kw) {
            return;
        }
    }
    let name = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else if let Some(rest) = trimmed.strip_prefix('`') {
        rest.split('`').next().unwrap_or("")
    } else if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    if !name.is_empty() {
        cols.push(name.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_create_table_columns_and_credits() {
        let ddl = "CREATE TABLE Entries (\n-- id\np_uuid TEXT PRIMARY KEY, \"p_titles_0_nominal\" TEXT, j_credits TEXT, p_percentFinished REAL, CHECK (p_uuid != ''))";
        let cols = parse_create_table_columns(ddl);
        assert_eq!(cols, vec!["p_uuid", "p_titles_0_nominal", "j_credits", "p_percentFinished"]);

        let authors = parse_credits(
            r#"[{"name":{"display":"Frank Herbert"},"kind":"Author"},{"name":{"display":"Brian Herbert"}}]"#,
        );
        assert_eq!(authors, "Frank Herbert, Brian Herbert");
    }

    #[test]
    fn reads_real_sqlite_cc_db_read_only() {
        let dir = tempfile::tempdir().unwrap();
        // Verify both UTF-8 and UTF-16le (Kindle /var/local/cc.db uses UTF-16le).
        for (name, encoding) in [("cc-utf8.db", "UTF-8"), ("cc-utf16le.db", "UTF-16le")] {
            let db_path = dir.path().join(name);
            let script = format!(
                r#"
import sqlite3, sys
con = sqlite3.connect(sys.argv[1])
con.execute("PRAGMA encoding = '{encoding}'")
con.execute("""
CREATE TABLE Entries (
    p_uuid TEXT PRIMARY KEY,
    p_type TEXT,
    p_isVisibleInHome INTEGER,
    p_isArchived INTEGER,
    p_location TEXT,
    p_titles_0_nominal TEXT,
    p_titles_0_collation TEXT,
    j_credits TEXT,
    p_mimeType TEXT,
    p_cdeKey TEXT,
    p_isDRMProtected INTEGER,
    p_diskUsage INTEGER,
    p_contentSize INTEGER,
    p_thumbnail TEXT,
    p_percentFinished REAL,
    p_lastAccess INTEGER
)
""")
con.execute("""
INSERT INTO Entries VALUES (
    'u-1', 'Entry:Item', 1, 0, '/mnt/us/documents/Dune.kfx', 'Dune', 'dune',
    '[{{"name":{{"display":"Frank Herbert"}},"kind":"Author"}}]',
    'application/x-kfx-ebook', 'B000DUNE', 1, 123456, 123456,
    '/mnt/us/system/thumbnails/dune.jpg', 42.5, 1700000000
)
""")
con.execute("""
INSERT INTO Entries VALUES (
    'u-2', 'Entry:Item', 1, 1, '/mnt/us/documents/Archived.kfx', 'Archived', 'archived',
    '[]', 'application/x-kfx-ebook', 'B000ARCH', 1, 100, 100, '', 0.0, 0
)
""")
con.commit()
con.close()
"#
            );
            let status = Command::new("python3").args(["-c", &script, &db_path.to_string_lossy()]).status();
            if !status.is_ok_and(|s| s.success()) {
                return;
            }
            let entries = scan_db(&db_path).unwrap();
            assert_eq!(entries.len(), 1, "encoding {encoding}");
            assert_eq!(entries[0].uuid, "u-1");
            assert_eq!(entries[0].title, "Dune");
            assert_eq!(entries[0].authors, "Frank Herbert");
            assert_eq!(entries[0].open_mode, OpenMode::Convert);
            assert!((entries[0].percent_finished - 42.5).abs() < 0.01);
            assert_eq!(entries[0].thumbnail_path.as_deref(), Some(Path::new("/mnt/us/system/thumbnails/dune.jpg")));
        }
    }

    fn write_minimal_epub(path: &Path) {
        use std::io::Write;
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("mimetype", opts).unwrap();
        zip.write_all(b"application/epub+zip").unwrap();
        zip.start_file("META-INF/container.xml", opts).unwrap();
        zip.write_all(b"<container/>").unwrap();
        zip.finish().unwrap();
    }

    fn sample_entry(uuid: &str, src: PathBuf) -> KindleEntry {
        KindleEntry {
            uuid: uuid.to_owned(),
            title: "Sample Book".to_owned(),
            authors: "Author".to_owned(),
            source_path: Some(src),
            thumbnail_path: None,
            cover_key: None,
            cached_imported_path: None,
            mime_type: "application/x-kfx-ebook".to_owned(),
            cde_key: "B000SAMPLE".to_owned(),
            is_drm: true,
            percent_finished: 0.0,
            last_access: 0,
            size_bytes: 10,
            open_mode: OpenMode::Convert,
        }
    }

    #[test]
    fn book_id_uses_cc_dash_and_normalizes_legacy_cc_colon() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let entry = sample_entry("3253359f:f2a3/4078-84ef", dir.path().join("book.kfx"));
        let id = entry.book_id();
        assert!(id.starts_with("cc-"), "expected cc- prefix, got {id}");
        assert!(!id.contains(':'), "FAT32 forbids ':' in filename: {id}");
        assert!(!id.contains('/'), "path separator forbidden in id: {id}");
        assert!(is_kindle_book_id(&id));
        assert!(is_kindle_book_id("cc:3253359f-f2a3-4078"));
        assert_eq!(normalize_book_id("cc:3253359f-f2a3-4078"), "cc-3253359f-f2a3-4078");

        // Writing reading state under this ID creates `books/cc-*.json` cleanly.
        let path = store.root().join("books").join(format!("{id}.json"));
        crate::store::atomic_bytes(&path, br#"{"progress":100}"#).unwrap();
        assert!(path.is_file());
    }

    #[test]
    fn prepare_book_temp_path_ends_in_epub_so_positions_json_never_overwrites_book() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("data"));
        std::fs::create_dir_all(store.root()).unwrap();

        let src = dir.path().join("book.kfx");
        std::fs::write(&src, b"dummy-kfx").unwrap();

        // Mock kindle-helper that reproduces kindle_helper.py's exact behavior:
        // writes a valid ZIP EPUB to `--output`, then writes position JSON to
        // `re.sub(r"\.epub$", ".positions.json", output_path)`.
        let helper = store.root().join("kindle-helper");
        let script = r#"#!/usr/bin/env python3
import re, sys, zipfile
out = sys.argv[sys.argv.index("--output") + 1]
with zipfile.ZipFile(out, "w") as zf:
    zf.writestr("mimetype", "application/epub+zip")
    zf.writestr("META-INF/container.xml", "<container/>")
map_path = re.sub(r"\.epub$", ".positions.json", out)
with open(map_path, "w") as f:
    f.write('{"version":1,"max_pid":838887,"fragments":[]}')
"#;
        std::fs::write(&helper, script).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();

        let entry = sample_entry("3253359f-f2a3-4078-84ef", src);
        let epub = prepare_book(&store, &entry).unwrap();
        assert!(is_valid_epub(&epub), "EPUB must remain a valid ZIP archive, not JSON");
        assert_eq!(fresh_cached_epub(&store, &entry).as_deref(), Some(epub.as_path()));
        assert!(cache_positions_path(&store, &entry.uuid).is_file());
    }

    #[test]
    fn invalid_book_copy_is_rejected_and_deleted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("data"));
        std::fs::create_dir_all(cache_dir(&store)).unwrap();

        let src = dir.path().join("book.kfx");
        std::fs::write(&src, b"dummy-kfx").unwrap();
        let entry = sample_entry("bad-copy-uuid", src.clone());

        // 1. Pre-existing corrupted cached EPUB (raw JSON from v1.1.1) is purged.
        let cached = cache_epub_path(&store, &entry.uuid);
        let meta = cache_meta_path(&store, &entry.uuid);
        std::fs::write(&cached, br#"{"version":1,"max_pid":838887,"fragments":[]}"#).unwrap();
        std::fs::write(&meta, br#"{"version":5,"uuid":"bad-copy-uuid"}"#).unwrap();
        assert!(!is_valid_epub(&cached));
        assert!(validate_book_file(&cached).is_err());
        assert!(fresh_cached_epub(&store, &entry).is_none());
        assert!(!cached.exists(), "bad cached EPUB must be deleted");
        assert!(!meta.exists(), "bad cached EPUB's metadata must be deleted");

        // 2. A converter that outputs non-EPUB data fails and deletes the bad copy.
        let helper = store.root().join("kindle-helper");
        let script = r#"#!/usr/bin/env python3
import sys
out = sys.argv[sys.argv.index("--output") + 1]
with open(out, "w") as f:
    f.write('{"version":1,"max_pid":838887}')
"#;
        std::fs::write(&helper, script).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = prepare_book(&store, &entry).unwrap_err();
        assert!(err.to_string().contains("not a valid EPUB") || err.to_string().contains("isn't a valid EPUB"));
        assert!(!cached.exists());
        assert!(
            std::fs::read_dir(cache_dir(&store)).unwrap().count() == 0,
            "no bad temporary or cached files left behind"
        );

        // 3. Valid EPUB passes validate_book_file.
        let good = dir.path().join("good.epub");
        write_minimal_epub(&good);
        assert!(validate_book_file(&good).is_ok());
    }

    #[test]
    fn import_to_books_copies_into_books_purges_cache_and_keeps_original() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("data"));
        let books_dir = dir.path().join("Books");
        std::fs::create_dir_all(store.root()).unwrap();
        std::fs::create_dir_all(&books_dir).unwrap();
        store
            .update_settings(|s| {
                s.library_folders = Some(vec![books_dir.clone()]);
            })
            .unwrap();

        let src = dir.path().join("documents/original.kfx");
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(&src, b"amazon-original-kfx").unwrap();

        // Pre-populate a cached copy in kindle-cache/ to ensure Move to Books cleans it up.
        std::fs::create_dir_all(cache_dir(&store)).unwrap();
        let cached = cache_epub_path(&store, "move-uuid-1");
        let cached_meta = cache_meta_path(&store, "move-uuid-1");
        write_minimal_epub(&cached);
        std::fs::write(&cached_meta, br#"{"version":5}"#).unwrap();

        let helper = store.root().join("kindle-helper");
        let script = r#"#!/usr/bin/env python3
import sys, zipfile
out = sys.argv[sys.argv.index("--output") + 1]
with zipfile.ZipFile(out, "w") as zf:
    zf.writestr("mimetype", "application/epub+zip")
    zf.writestr("META-INF/container.xml", "<container/>")
"#;
        std::fs::write(&helper, script).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();

        let entry = sample_entry("move-uuid-1", src.clone());
        let (dest, registered) = import_to_books(&store, &entry).unwrap();

        assert!(dest.starts_with(&books_dir), "expected destination inside Books/, got {}", dest.display());
        assert!(is_valid_epub(&dest), "moved book must be a valid EPUB");
        assert_eq!(existing_imported_path(&store, &entry).as_deref(), Some(dest.as_path()));
        assert_eq!(std::fs::read(&src).unwrap(), b"amazon-original-kfx", "Amazon original must stay untouched");
        assert!(!cached.exists(), "redundant kindle-cache EPUB should be purged after Move to Books");
        assert!(!cached_meta.exists(), "redundant kindle-cache metadata should be purged");
        let book = registered.expect("moved book should produce a library Book record");
        assert_eq!(book.path, dest);

        // Calling import_to_books again reuses the existing Books/ file cleanly.
        let (dest2, _) = import_to_books(&store, &entry).unwrap();
        assert_eq!(dest2, dest);
    }
}
