//! Native Rakuyomi manga client: MangaDex API v5 (search, popular, latest,
//! chapter feed, `@home` page image fetcher) + optional Suwayomi catalog
//! support, CBZ chapter packer with `ComicInfo.xml` (`YesAndRightToLeft` so
//! Verso's comic reader automatically sets RTL manga direction), and saved
//! manga library persistence in `zenverso/data/zen-rakuyomi.json`.
use crate::library::{Book, Cover, Metadata, Stamp};
use crate::net::Client;
use crate::store::Store;
use crate::zen::{host, sources};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

const API_BASE: &str = "https://api.mangadex.org";
const REPLY_LIMIT: u64 = 8 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 24 * 1024 * 1024;
const CONFIG_FILE: &str = "zen-rakuyomi.json";

pub const LANGUAGES: [(&str, &str); 7] = [
    ("en", "English"),
    ("ja", "Japanese"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("pt-br", "Portuguese"),
    ("ru", "Russian"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manga {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub description: String,
    /// `"mangadex"` or `"suwayomi"`.
    #[serde(default = "default_source")]
    pub source: String,
}

fn default_source() -> String {
    "mangadex".to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub id: String,
    pub manga_id: String,
    pub number: String,
    pub title: String,
    pub pages: u32,
    pub language: String,
    #[serde(default = "default_source")]
    pub source: String,
}

impl Chapter {
    pub fn display_title(&self) -> String {
        let num = if self.number.is_empty() { "Oneshot".to_owned() } else { format!("Ch. {}", self.number) };
        if self.title.is_empty() { num } else { format!("{num} — {}", self.title) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RakuyomiConfig {
    pub language: String,
    /// Use MangaDex data-saver compressed pages (faster & ideal for e-ink).
    pub data_saver: bool,
    /// Optional self-hosted Suwayomi server URL (e.g. `http://192.168.1.100:4567`).
    pub suwayomi_url: String,
    pub library: Vec<Manga>,
}

impl Default for RakuyomiConfig {
    fn default() -> Self {
        Self { language: "en".to_owned(), data_saver: true, suwayomi_url: String::new(), library: Vec::new() }
    }
}

impl RakuyomiConfig {
    fn path(store: &Store) -> PathBuf {
        store.root().join(CONFIG_FILE)
    }

    pub fn load(store: &Store) -> Self {
        let path = Self::path(store);
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(cfg) = serde_json::from_slice::<Self>(&bytes)
        {
            return cfg;
        }
        let mut cfg = Self::default();
        // Read-only import of language preference from KOReader's rakuyomi/settings.json if present.
        let ko_settings = host::home(store).join("rakuyomi/settings.json");
        if let Ok(bytes) = std::fs::read(&ko_settings)
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes)
            && let Some(lang) =
                val.get("languages").and_then(|v| v.as_array()).and_then(|a| a.first()).and_then(|v| v.as_str())
            && !lang.is_empty()
        {
            cfg.language = lang.to_owned();
        }
        cfg
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::store::atomic_bytes(&Self::path(store), &bytes)
    }

    pub fn toggle_library(&mut self, manga: &Manga) -> bool {
        if let Some(pos) = self.library.iter().position(|m| m.id == manga.id) {
            self.library.remove(pos);
            false
        } else {
            self.library.insert(0, manga.clone());
            true
        }
    }

    pub fn in_library(&self, manga_id: &str) -> bool {
        self.library.iter().any(|m| m.id == manga_id)
    }
}

/// Destination directory for downloaded manga chapters: `<Books>/Manga/<Series>/`.
pub fn series_dir(store: &Store, manga: &Manga) -> PathBuf {
    let base = sources::folder(store).join("Manga");
    let clean: String = manga
        .title
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .take(80)
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches('.').trim();
    base.join(if clean.is_empty() { "Manga" } else { clean })
}

pub fn chapter_cbz_path(store: &Store, manga: &Manga, chapter: &Chapter) -> PathBuf {
    let num = if chapter.number.is_empty() { "0".to_owned() } else { chapter.number.clone() };
    let stem = if chapter.title.trim().is_empty() && chapter.number.trim().is_empty() {
        let short_id: String = chapter.id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
        format!("Ch. 0 - {short_id}")
    } else if chapter.title.trim().is_empty() {
        format!("Ch. {num}")
    } else {
        format!("Ch. {num} - {}", chapter.title)
    };
    let name = sources::safe_file_name(&stem, "", "cbz");
    series_dir(store, manga).join(name)
}

/// Sanitized FAT32-safe ASCII identifier (never contains `:` or path characters
/// so `books/<id>.json` always saves cleanly on Kindle `/mnt/us`).
fn safe_id_part(raw: &str) -> String {
    let s: String =
        raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).take(48).collect();
    if s.is_empty() { "0".to_owned() } else { s }
}

pub fn book_for_cbz(path: PathBuf, manga: &Manga, chapter: &Chapter) -> Book {
    let stamp = std::fs::metadata(&path)
        .map(|m| Stamp {
            size: m.len(),
            modified_secs: m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs()),
            modified_nanos: 0,
        })
        .unwrap_or_default();
    let id = format!("rakuyomi-{}-{}", safe_id_part(&manga.id), safe_id_part(&chapter.id));
    Book {
        id: id.clone(),
        annotation_id: id.clone(),
        legacy_id: id,
        path,
        stamp,
        metadata: Metadata {
            title: format!("{} — {}", manga.title, chapter.display_title()),
            authors: manga.author.clone(),
            series: manga.title.clone(),
            ..Metadata::default()
        },
        cover: Cover::default(),
        fingerprint: String::new(),
        fingerprint_attempted: false,
        error: None,
        available: true,
        metadata_pending: false,
        drm_protected: false,
    }
}

fn api_client() -> Client {
    Client::named("ZenVerso-Rakuyomi/1.1", Duration::from_secs(15), Duration::from_secs(45), true)
}

fn get_json(url: &str, query: &[(&str, &str)]) -> Result<serde_json::Value> {
    let bytes = api_client().get_query(url, query, REPLY_LIMIT).map_err(|e| anyhow!("{e}"))?;
    serde_json::from_slice(&bytes).context("parsing MangaDex response")
}

/// Popular manga catalog from Suwayomi (when configured) or MangaDex.
pub fn popular(cfg: &RakuyomiConfig) -> Result<Vec<Manga>> {
    if !cfg.suwayomi_url.trim().is_empty() {
        return suwayomi_list(cfg.suwayomi_url.trim(), "");
    }
    let val = get_json(
        &format!("{API_BASE}/manga"),
        &[
            ("limit", "25"),
            ("order[followedCount]", "desc"),
            ("contentRating[]", "safe"),
            ("contentRating[]", "suggestive"),
            ("availableTranslatedLanguage[]", &cfg.language),
            ("includes[]", "author"),
        ],
    )?;
    Ok(parse_mangadex_list(&val))
}

/// Searches configured Suwayomi server or MangaDex for manga matching `query`.
pub fn search(cfg: &RakuyomiConfig, query: &str) -> Result<Vec<Manga>> {
    ensure!(!query.trim().is_empty(), "enter a manga title");
    if !cfg.suwayomi_url.trim().is_empty() {
        return suwayomi_list(cfg.suwayomi_url.trim(), query.trim());
    }
    let val = get_json(
        &format!("{API_BASE}/manga"),
        &[
            ("title", query.trim()),
            ("limit", "25"),
            ("order[relevance]", "desc"),
            ("contentRating[]", "safe"),
            ("contentRating[]", "suggestive"),
            ("includes[]", "author"),
        ],
    )?;
    Ok(parse_mangadex_list(&val))
}

/// Lists chapters for `manga` in the configured language (paginating MangaDex feeds).
pub fn chapters(cfg: &RakuyomiConfig, manga: &Manga) -> Result<Vec<Chapter>> {
    if manga.source == "suwayomi" && !cfg.suwayomi_url.trim().is_empty() {
        return suwayomi_chapters(cfg.suwayomi_url.trim(), manga);
    }
    let url = format!("{API_BASE}/manga/{}/feed", manga.id);
    let mut all = Vec::new();
    let mut seen_num = std::collections::HashSet::new();
    let mut offset = 0usize;
    const PAGE_SIZE: usize = 100;
    const MAX_RAW_ENTRIES: usize = 500;
    while offset < MAX_RAW_ENTRIES {
        let offset_str = offset.to_string();
        let val = get_json(
            &url,
            &[
                ("translatedLanguage[]", &cfg.language),
                ("order[chapter]", "asc"),
                ("limit", "100"),
                ("offset", &offset_str),
                ("contentRating[]", "safe"),
                ("contentRating[]", "suggestive"),
            ],
        )?;
        let raw_len = val.get("data").and_then(|v| v.as_array()).map_or(0, Vec::len);
        let total = val.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        for ch in parse_mangadex_chapters(&val, &manga.id) {
            let key = if ch.number.is_empty() { ch.id.clone() } else { ch.number.clone() };
            if seen_num.insert(key) {
                all.push(ch);
            }
        }
        offset += raw_len;
        if raw_len < PAGE_SIZE || (total > 0 && offset >= total) {
            break;
        }
    }
    Ok(all)
}

/// Downloads all pages of `chapter` and packs them atomically into a `.cbz`
/// archive with `ComicInfo.xml` (`Manga = YesAndRightToLeft`).
pub fn download_chapter(store: &Store, cfg: &RakuyomiConfig, manga: &Manga, chapter: &Chapter) -> Result<PathBuf> {
    let dest = chapter_cbz_path(store, manga, chapter);
    if dest.is_file() {
        return Ok(dest);
    }
    let page_urls = if chapter.source == "suwayomi" && !cfg.suwayomi_url.trim().is_empty() {
        suwayomi_page_urls(cfg.suwayomi_url.trim(), manga, chapter)?
    } else {
        mangadex_page_urls(chapter, cfg.data_saver)?
    };
    ensure!(!page_urls.is_empty(), "chapter has no downloadable pages");

    let img_client = Client::named("ZenVerso-Rakuyomi/1.1", Duration::from_secs(20), Duration::from_secs(90), false);
    let mut images: Vec<(String, Vec<u8>)> = Vec::with_capacity(page_urls.len());
    for (idx, url) in page_urls.iter().enumerate() {
        let ans = img_client.get_headers_follow(url, &[], IMAGE_LIMIT).map_err(|e| anyhow!("page {}: {e}", idx + 1))?;
        ensure!(ans.status < 400 && !ans.body.is_empty(), "page {} returned HTTP {}", idx + 1, ans.status);
        let ext = validate_image_ext(&ans.body)
            .with_context(|| format!("page {} was not a valid image (got HTML or corrupted data)", idx + 1))?;
        images.push((format!("{:04}.{ext}", idx + 1), ans.body));
    }

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let cbz_bytes = build_cbz(manga, chapter, &images)?;
    crate::store::atomic_bytes(&dest, &cbz_bytes)?;
    sources::mark_arrived();
    Ok(dest)
}

fn mangadex_page_urls(chapter: &Chapter, data_saver: bool) -> Result<Vec<String>> {
    let url = format!("{API_BASE}/at-home/server/{}", chapter.id);
    let val = get_json(&url, &[])?;
    let base = val.get("baseUrl").and_then(|v| v.as_str()).context("MangaDex @home missing baseUrl")?;
    let ch = val.get("chapter").context("MangaDex @home missing chapter object")?;
    let hash = ch.get("hash").and_then(|v| v.as_str()).context("MangaDex @home missing hash")?;
    let saver_arr = ch.get("dataSaver").and_then(|v| v.as_array()).filter(|a| !a.is_empty());
    let full_arr = ch.get("data").and_then(|v| v.as_array()).filter(|a| !a.is_empty());
    let (mode, files) = if data_saver {
        match saver_arr {
            Some(arr) => ("data-saver", arr),
            None => ("data", full_arr.context("MangaDex @home missing page list")?),
        }
    } else {
        match full_arr {
            Some(arr) => ("data", arr),
            None => ("data-saver", saver_arr.context("MangaDex @home missing page list")?),
        }
    };
    Ok(files.iter().filter_map(|f| f.as_str()).map(|name| format!("{base}/{mode}/{hash}/{name}")).collect())
}

pub fn build_cbz(manga: &Manga, chapter: &Chapter, images: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let xml = comic_info_xml(manga, chapter, images.len());
        zip.start_file("ComicInfo.xml", opts)?;
        zip.write_all(xml.as_bytes())?;
        for (name, bytes) in images {
            zip.start_file(name, opts)?;
            zip.write_all(bytes)?;
        }
        zip.finish()?;
    }
    Ok(cursor.into_inner())
}

fn comic_info_xml(manga: &Manga, chapter: &Chapter, page_count: usize) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <ComicInfo>\n\
           <Series>{}</Series>\n\
           <Title>{}</Title>\n\
           <Number>{}</Number>\n\
           <Writer>{}</Writer>\n\
           <PageCount>{page_count}</PageCount>\n\
           <Manga>YesAndRightToLeft</Manga>\n\
         </ComicInfo>\n",
        esc(&manga.title),
        esc(&chapter.display_title()),
        esc(&chapter.number),
        esc(&manga.author),
    )
}

fn validate_image_ext(bytes: &[u8]) -> Result<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Ok("webp")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Ok("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Ok("gif")
    } else {
        bail!("unsupported or non-image payload")
    }
}

pub fn parse_mangadex_list(val: &serde_json::Value) -> Vec<Manga> {
    let Some(arr) = val.get("data").and_then(|v| v.as_array()) else { return Vec::new() };
    arr.iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_str()?.to_owned();
            let attrs = item.get("attributes")?;
            let title = pick_localized(attrs.get("title")?)?;
            let description = attrs.get("description").and_then(pick_localized).unwrap_or_default();
            let status = attrs.get("status").and_then(|v| v.as_str()).unwrap_or("").to_owned();
            let author = item
                .get("relationships")
                .and_then(|r| r.as_array())
                .and_then(|rels| {
                    rels.iter().find_map(|rel| {
                        (rel.get("type").and_then(|t| t.as_str()) == Some("author"))
                            .then(|| rel.get("attributes")?.get("name")?.as_str().map(str::to_owned))
                            .flatten()
                    })
                })
                .unwrap_or_default();
            Some(Manga { id, title, author, status, description, source: "mangadex".to_owned() })
        })
        .collect()
}

pub fn parse_mangadex_chapters(val: &serde_json::Value, manga_id: &str) -> Vec<Chapter> {
    let Some(arr) = val.get("data").and_then(|v| v.as_array()) else { return Vec::new() };
    let mut out = Vec::new();
    let mut seen_num = std::collections::HashSet::new();
    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else { continue };
        let Some(attrs) = item.get("attributes") else { continue };
        // Skip external-only chapters that have 0 pages on MangaDex.
        let pages = attrs.get("pages").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if pages == 0 {
            continue;
        }
        let number = attrs.get("chapter").and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let title = attrs.get("title").and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let language = attrs.get("translatedLanguage").and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let dedup_key = if number.is_empty() { id.to_owned() } else { number.clone() };
        if !seen_num.insert(dedup_key) {
            continue;
        }
        out.push(Chapter {
            id: id.to_owned(),
            manga_id: manga_id.to_owned(),
            number,
            title,
            pages,
            language,
            source: "mangadex".to_owned(),
        });
    }
    out
}

fn pick_localized(val: &serde_json::Value) -> Option<String> {
    let obj = val.as_object()?;
    for key in ["en", "ja-ro", "ja"] {
        if let Some(s) = obj.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            return Some(s.trim().to_owned());
        }
    }
    obj.values().find_map(|v| v.as_str().filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_owned()))
}

fn suwayomi_id_str(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.trim().to_owned()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

// Optional self-hosted Suwayomi REST API client (matching Rakuyomi's Suwayomi source).
fn suwayomi_list(base: &str, query: &str) -> Result<Vec<Manga>> {
    let base = base.trim_end_matches('/');
    let c = Client::named("ZenVerso-Rakuyomi/1.1", Duration::from_secs(10), Duration::from_secs(20), false);
    // Fetch all category IDs so manga organized outside category 0 are also shown.
    let mut cat_ids: Vec<String> = Vec::new();
    if let Ok(cat_ans) =
        c.get_headers_follow(&format!("{base}/api/v1/category/"), &[("Accept", "application/json")], REPLY_LIMIT)
        && cat_ans.status < 400
        && let Ok(cats) = serde_json::from_slice::<Vec<serde_json::Value>>(&cat_ans.body)
    {
        for cat in cats {
            if let Some(cid) = cat.get("id").and_then(suwayomi_id_str)
                && !cat_ids.contains(&cid)
            {
                cat_ids.push(cid);
            }
        }
    }
    if cat_ids.is_empty() {
        cat_ids.push("0".to_owned());
    }

    let q = query.to_lowercase();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut last_err = None;
    for cid in cat_ids {
        let url = format!("{base}/api/v1/category/{cid}");
        match c.get_headers_follow(&url, &[("Accept", "application/json")], REPLY_LIMIT) {
            Ok(ans) if ans.status < 400 => {
                let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&ans.body) else { continue };
                for m in arr {
                    let Some(id) = m.get("id").and_then(suwayomi_id_str) else { continue };
                    if !seen.insert(id.clone()) {
                        continue;
                    }
                    let Some(title) = m.get("title").and_then(|v| v.as_str()).map(str::to_owned) else { continue };
                    if !q.is_empty() && !title.to_lowercase().contains(&q) {
                        continue;
                    }
                    out.push(Manga {
                        id,
                        title,
                        author: m.get("author").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        status: m.get("status").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        description: m.get("description").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        source: "suwayomi".to_owned(),
                    });
                }
            }
            Ok(ans) => last_err = Some(anyhow!("Suwayomi HTTP {}", ans.status)),
            Err(e) => last_err = Some(anyhow!("Suwayomi: {e}")),
        }
    }
    if out.is_empty()
        && let Some(err) = last_err
    {
        return Err(err);
    }
    Ok(out)
}

fn suwayomi_chapters(base: &str, manga: &Manga) -> Result<Vec<Chapter>> {
    let base = base.trim_end_matches('/');
    let url = format!("{base}/api/v1/manga/{}/chapters", manga.id);
    let c = Client::named("ZenVerso-Rakuyomi/1.1", Duration::from_secs(10), Duration::from_secs(20), false);
    let ans = c.get_headers_follow(&url, &[("Accept", "application/json")], REPLY_LIMIT).map_err(|e| anyhow!("{e}"))?;
    ensure!(ans.status < 400, "Suwayomi HTTP {}", ans.status);
    let arr: Vec<serde_json::Value> = serde_json::from_slice(&ans.body)?;
    Ok(arr
        .into_iter()
        .filter_map(|ch| {
            let idx = ch.get("index")?.as_u64()?;
            let number = ch
                .get("chapterNumber")
                .and_then(|v| match v {
                    serde_json::Value::Number(n) if n.as_f64().is_some_and(|f| f >= 0.0) => Some(n.to_string()),
                    serde_json::Value::String(s) if !s.trim().is_empty() && s.trim() != "-1" => {
                        Some(s.trim().to_owned())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            let pages = ch.get("pageCount").and_then(|v| v.as_i64()).filter(|&n| n > 0).unwrap_or(0) as u32;
            Some(Chapter {
                id: idx.to_string(),
                manga_id: manga.id.clone(),
                number,
                title: ch.get("name").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                pages,
                language: String::new(),
                source: "suwayomi".to_owned(),
            })
        })
        .collect())
}

fn suwayomi_page_urls(base: &str, manga: &Manga, chapter: &Chapter) -> Result<Vec<String>> {
    let base = base.trim_end_matches('/');
    let mut count = chapter.pages;
    if count == 0 {
        // Suwayomi lazily populates pageCount when fetching the chapter detail endpoint.
        let detail_url = format!("{base}/api/v1/manga/{}/chapter/{}", manga.id, chapter.id);
        let c = Client::named("ZenVerso-Rakuyomi/1.1", Duration::from_secs(10), Duration::from_secs(30), false);
        if let Ok(ans) = c.get_headers_follow(&detail_url, &[("Accept", "application/json")], REPLY_LIMIT)
            && ans.status < 400
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&ans.body)
        {
            count = val.get("pageCount").and_then(|v| v.as_i64()).filter(|&n| n > 0).unwrap_or(0) as u32;
        }
    }
    ensure!(count > 0, "Suwayomi reported 0 pages for this chapter");
    Ok((0..count).map(|p| format!("{base}/api/v1/manga/{}/chapter/{}/page/{p}", manga.id, chapter.id)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn parses_mangadex_manga_and_chapters() {
        let list_json: serde_json::Value = serde_json::from_str(
            r#"{"data":[{"id":"m1","attributes":{"title":{"en":"Vagabond"},"status":"hiatus","description":{"en":"Samurai epic"}},"relationships":[{"type":"author","attributes":{"name":"Takehiko Inoue"}}]}]}"#,
        )
        .unwrap();
        let list = parse_mangadex_list(&list_json);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].title.as_str(), list[0].author.as_str()), ("Vagabond", "Takehiko Inoue"));

        let ch_json: serde_json::Value = serde_json::from_str(
            r#"{"data":[{"id":"c1","attributes":{"chapter":"1","title":"Shinmen Takezo","pages":24,"translatedLanguage":"en"}},{"id":"c2","attributes":{"chapter":"2","title":"External","pages":0,"translatedLanguage":"en"}}]}"#,
        )
        .unwrap();
        let chs = parse_mangadex_chapters(&ch_json, "m1");
        assert_eq!(chs.len(), 1);
        assert_eq!(chs[0].display_title(), "Ch. 1 — Shinmen Takezo");
    }

    #[test]
    fn packs_cbz_with_rtl_manga_comicinfo() {
        let manga = Manga {
            id: "m1".into(),
            title: "Monster".into(),
            author: "Naoki Urasawa".into(),
            status: String::new(),
            description: String::new(),
            source: "mangadex".into(),
        };
        let ch = Chapter {
            id: "c1".into(),
            manga_id: "m1".into(),
            number: "1".into(),
            title: "Herr Dr. Tenma".into(),
            pages: 1,
            language: "en".into(),
            source: "mangadex".into(),
        };
        let bytes = build_cbz(&manga, &ch, &[("0001.jpg".into(), b"\xff\xd8\xfftest".to_vec())]).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        archive.by_name("ComicInfo.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains("<Manga>YesAndRightToLeft</Manga>"));
        assert!(xml.contains("<Series>Monster</Series>"));
        assert!(archive.by_name("0001.jpg").is_ok());
    }

    #[test]
    fn cbz_book_id_is_fat32_safe_and_rejects_html_images() {
        let manga = Manga {
            id: "a1b2:c3".into(),
            title: "Berserk".into(),
            author: "Kentaro Miura".into(),
            status: String::new(),
            description: String::new(),
            source: "mangadex".into(),
        };
        let ch = Chapter {
            id: "ch:99".into(),
            manga_id: "a1b2:c3".into(),
            number: String::new(),
            title: String::new(),
            pages: 12,
            language: "en".into(),
            source: "mangadex".into(),
        };
        let book = book_for_cbz(PathBuf::from("/tmp/test.cbz"), &manga, &ch);
        assert!(!book.id.contains(':'), "FAT32 book id must never contain colons: {}", book.id);
        assert!(validate_image_ext(b"<html>error</html>").is_err());
        assert_eq!(validate_image_ext(b"\x89PNG\r\n\x1a\nxxxx").unwrap(), "png");
    }
}
