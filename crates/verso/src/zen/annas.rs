//! Native Anna's Archive HTML scraper & `/md5/<hash>` download resolver with
//! configurable mirror rotation/fallback, query/language/format/sort filters,
//! and optional supporter fast-download API key support.
use crate::net::Client;
use crate::store::Store;
use crate::zen::{host, sources};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPLY_LIMIT: u64 = 12 * 1024 * 1024;
const BOOK_LIMIT: u64 = 256 * 1024 * 1024;
const CONFIG_FILE: &str = "zen-annas.json";
const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";

pub const DEFAULT_MIRRORS: [&str; 4] =
    ["https://annas-archive.gd", "https://annas-archive.gl", "https://annas-archive.pk", "https://annas-archive.org"];

pub const LANGUAGES: [(&str, &str); 8] = [
    ("", "Any language"),
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("ru", "Russian"),
    ("ja", "Japanese"),
    ("zh", "Chinese"),
];

pub const FORMATS: [(&str, &str); 6] =
    [("", "Any format"), ("epub", "EPUB"), ("pdf", "PDF"), ("mobi", "MOBI"), ("azw3", "AZW3"), ("cbz", "CBZ")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Relevant,
    Newest,
    Oldest,
    Smallest,
    Largest,
}

impl SortOrder {
    pub const ALL: [SortOrder; 5] =
        [SortOrder::Relevant, SortOrder::Newest, SortOrder::Oldest, SortOrder::Smallest, SortOrder::Largest];

    pub fn label(self) -> &'static str {
        match self {
            SortOrder::Relevant => "Most relevant",
            SortOrder::Newest => "Newest",
            SortOrder::Oldest => "Oldest",
            SortOrder::Smallest => "Smallest",
            SortOrder::Largest => "Largest",
        }
    }

    pub fn param(self) -> &'static str {
        match self {
            SortOrder::Relevant => "",
            SortOrder::Newest => "newest",
            SortOrder::Oldest => "oldest",
            SortOrder::Smallest => "smallest",
            SortOrder::Largest => "largest",
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnnasConfig {
    pub mirrors: Vec<String>,
    pub active_mirror: usize,
    pub supporter_key: String,
    pub language: String,
    pub format: String,
    pub sort: SortOrder,
    #[serde(default)]
    pub koreader_imported: bool,
}

impl Default for AnnasConfig {
    fn default() -> Self {
        Self {
            mirrors: DEFAULT_MIRRORS.iter().map(|s| (*s).to_owned()).collect(),
            active_mirror: 0,
            supporter_key: String::new(),
            language: String::new(),
            format: "epub".to_owned(),
            sort: SortOrder::Relevant,
            koreader_imported: false,
        }
    }
}

impl AnnasConfig {
    fn path(store: &Store) -> PathBuf {
        store.root().join(CONFIG_FILE)
    }

    pub fn load(store: &Store) -> Self {
        let mut cfg: Self =
            std::fs::read(Self::path(store)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if cfg.mirrors.is_empty() {
            cfg.mirrors = DEFAULT_MIRRORS.iter().map(|s| (*s).to_owned()).collect();
        }
        if cfg.supporter_key.is_empty() && !cfg.koreader_imported {
            let mut roots = vec![host::home(store)];
            if let Some(ko) = host::koreader()
                && !roots.contains(&ko)
            {
                roots.push(ko);
            }
            if let Some(storage) = crate::store::storage_root() {
                let ko = storage.join("koreader");
                if !roots.contains(&ko) {
                    roots.push(ko);
                }
            }
            for root in roots {
                if let Some(key) = import_key_from_koreader(&root) {
                    cfg.supporter_key = key;
                    cfg.koreader_imported = true;
                    let _ = cfg.save(store);
                    break;
                }
            }
        }
        cfg.active_mirror %= cfg.mirrors.len();
        cfg
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::store::atomic_bytes(&Self::path(store), &bytes)
    }

    pub fn current_mirror(&self) -> String {
        self.mirrors
            .get(self.active_mirror)
            .or_else(|| self.mirrors.first())
            .map(|m| normalize_mirror(m))
            .unwrap_or_else(|| DEFAULT_MIRRORS[0].to_owned())
    }

    /// Mirrors ordered starting at `active_mirror` for automatic rotation.
    pub fn ordered_mirrors(&self) -> Vec<String> {
        let n = self.mirrors.len();
        if n == 0 {
            return DEFAULT_MIRRORS.iter().map(|s| (*s).to_owned()).collect();
        }
        (0..n).map(|offset| normalize_mirror(&self.mirrors[(self.active_mirror + offset) % n])).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub md5: String,
    pub title: String,
    pub author: String,
    pub format: String,
    pub size: String,
    pub language: String,
    pub year: String,
    pub mirror: String,
}

impl SearchResult {
    pub fn subtitle(&self) -> String {
        let mut parts = Vec::new();
        if !self.author.is_empty() {
            parts.push(self.author.clone());
        }
        let mut meta = Vec::new();
        if !self.format.is_empty() {
            meta.push(self.format.to_uppercase());
        }
        if !self.size.is_empty() {
            meta.push(self.size.clone());
        }
        if !self.year.is_empty() {
            meta.push(self.year.clone());
        }
        if !self.language.is_empty() {
            meta.push(self.language.clone());
        }
        if !meta.is_empty() {
            parts.push(meta.join(" · "));
        }
        parts.join(" — ")
    }
}

pub fn normalize_mirror(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return DEFAULT_MIRRORS[0].to_owned();
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.replacen("http://", "https://", 1)
    } else {
        format!("https://{trimmed}")
    }
}

fn client() -> Client {
    Client::named(BROWSER_UA, Duration::from_secs(15), Duration::from_secs(45), true)
}

/// Searches Anna's Archive across configured mirrors with automatic fallback.
pub fn search(cfg: &AnnasConfig, query: &str) -> Result<(Vec<SearchResult>, String)> {
    ensure!(!query.trim().is_empty(), "enter a search term");
    let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string();
    let mut qs = format!("q={}", enc(query.trim()));
    if !cfg.language.is_empty() {
        qs.push_str("&lang=");
        qs.push_str(&enc(&cfg.language));
    }
    if !cfg.format.is_empty() {
        qs.push_str("&ext=");
        qs.push_str(&enc(&cfg.format));
    }
    let sort = cfg.sort.param();
    if !sort.is_empty() {
        qs.push_str("&sort=");
        qs.push_str(sort);
    }

    let c = client();
    let mut last_err = String::from("no mirrors configured");
    for mirror in cfg.ordered_mirrors() {
        let url = format!("{mirror}/search?{qs}");
        match c.get_headers_follow(&url, &[("Accept", "text/html,application/xhtml+xml")], REPLY_LIMIT) {
            Ok(ans) if ans.status < 400 => {
                let html = String::from_utf8_lossy(&ans.body);
                if looks_like_challenge(&html) {
                    last_err = format!("{mirror} asked for browser verification");
                    continue;
                }
                let results = parse_search_html(&html, &mirror);
                return Ok((results, mirror));
            }
            Ok(ans) => {
                last_err = format!("{mirror} returned HTTP {}", ans.status);
            }
            Err(e) => {
                last_err = format!("{mirror}: {e}");
            }
        }
    }
    bail!("Anna's Archive search failed ({last_err})")
}

/// Resolves direct download candidates for `md5` (via fast_download API when a
/// supporter key is present, then trying every candidate on `/md5/<hash>`),
/// downloads the first valid book file, and saves it atomically into `dir`.
pub fn download(cfg: &AnnasConfig, item: &SearchResult, dir: &Path) -> Result<PathBuf> {
    ensure!(is_md5(&item.md5), "invalid MD5 hash");
    let ext = if item.format.is_empty() { "epub" } else { &item.format };
    std::fs::create_dir_all(dir)?;
    let to = dir.join(sources::safe_file_name(&item.title, &item.author, ext));
    ensure!(!to.exists(), "already on this device");

    let mirrors = if !item.mirror.is_empty() {
        let mut list = vec![normalize_mirror(&item.mirror)];
        for m in cfg.ordered_mirrors() {
            if !list.contains(&m) {
                list.push(m);
            }
        }
        list
    } else {
        cfg.ordered_mirrors()
    };

    let mut urls = Vec::new();
    let mut fast_err: Option<String> = None;
    if !cfg.supporter_key.trim().is_empty() {
        match resolve_fast_download(&mirrors, &item.md5, cfg.supporter_key.trim()) {
            Ok(dl) => urls.push(dl),
            Err(e) => fast_err = Some(e.to_string()),
        }
    }
    let page_res = resolve_md5_candidates(&mirrors, &item.md5);
    match page_res {
        Ok(found) => {
            for u in found {
                if !urls.contains(&u) {
                    urls.push(u);
                }
            }
        }
        Err(e) if urls.is_empty() => {
            if let Some(fe) = fast_err {
                bail!("{fe}; fallback failed ({e})");
            }
            return Err(e);
        }
        Err(_) => {}
    }
    ensure!(!urls.is_empty(), "no downloadable links found for this book");

    // Some partner download endpoints hand off to HTTP or external hosts.
    let dl_client = Client::named(BROWSER_UA, Duration::from_secs(20), Duration::from_secs(600), false);
    let mut last_err = String::from("mirror returned a web page or challenge instead of the book file");
    for candidate in urls {
        let ans = match dl_client.get_headers_follow(&candidate, &[], BOOK_LIMIT) {
            Ok(a) if a.status < 400 && !a.body.is_empty() => a,
            Ok(a) => {
                last_err = format!("download server returned HTTP {}", a.status);
                continue;
            }
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        if looks_like_html(&ans.body) {
            // Partner landing pages (e.g. libgen/library.lol) often contain a direct GET link.
            let html = String::from_utf8_lossy(&ans.body);
            if !looks_like_challenge(&html)
                && let Some(direct) = extract_direct_file_link(&html)
                && direct != candidate
                && let Ok(inner) = dl_client.get_headers_follow(&direct, &[], BOOK_LIMIT)
                && inner.status < 400
                && !inner.body.is_empty()
                && !looks_like_html(&inner.body)
            {
                crate::store::atomic_bytes(&to, &inner.body)?;
                sources::mark_arrived();
                return Ok(to);
            }
            last_err = "mirror returned a web page or challenge instead of the book file; add a supporter key or try another mirror".to_owned();
            continue;
        }
        crate::store::atomic_bytes(&to, &ans.body)?;
        sources::mark_arrived();
        return Ok(to);
    }
    if let Some(fe) = fast_err {
        bail!("{fe}; {last_err}");
    }
    bail!("{last_err}")
}

fn resolve_fast_download(mirrors: &[String], md5: &str, key: &str) -> Result<String> {
    let c = client();
    let enc_key = percent_encoding::utf8_percent_encode(key, percent_encoding::NON_ALPHANUMERIC);
    let mut last_err = String::from("fast download unavailable");
    for mirror in mirrors {
        let url = format!("{mirror}/dyn/api/fast_download.json?md5={md5}&key={enc_key}");
        match c.get_answer(&url, &[("Accept", "application/json")], REPLY_LIMIT) {
            Ok(ans) if ans.status < 400 => {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&ans.body) {
                    if let Some(dl) = val.get("download_url").and_then(|v| v.as_str()).filter(|s| s.starts_with("http"))
                    {
                        return Ok(dl.to_owned());
                    }
                    if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
                        last_err = err.to_owned();
                    }
                }
            }
            Ok(ans) => last_err = format!("HTTP {}", ans.status),
            Err(e) => last_err = e.to_string(),
        }
    }
    bail!("Anna's Archive fast download failed: {last_err}")
}

fn resolve_md5_candidates(mirrors: &[String], md5: &str) -> Result<Vec<String>> {
    let c = client();
    let mut last_err = String::from("no download links found");
    let mut resolved = Vec::new();
    for mirror in mirrors {
        let page_url = format!("{mirror}/md5/{md5}");
        let ans = match c.get_headers_follow(&page_url, &[("Accept", "text/html")], REPLY_LIMIT) {
            Ok(a) if a.status < 400 => a,
            Ok(a) => {
                last_err = format!("{mirror} returned HTTP {}", a.status);
                continue;
            }
            Err(e) => {
                last_err = format!("{mirror}: {e}");
                continue;
            }
        };
        let html = String::from_utf8_lossy(&ans.body);
        if looks_like_challenge(&html) {
            last_err = format!("{mirror} requires browser verification (add a supporter key for direct downloads)");
            continue;
        }
        let candidates = extract_download_links(&html, mirror);
        for candidate in candidates {
            if candidate.contains("/slow_download/") {
                if let Ok(slow) = c.get_headers_follow(&candidate, &[("Accept", "text/html")], REPLY_LIMIT)
                    && slow.status < 400
                {
                    let slow_html = String::from_utf8_lossy(&slow.body);
                    if !looks_like_challenge(&slow_html)
                        && let Some(direct) = extract_direct_file_link(&slow_html)
                        && !resolved.contains(&direct)
                    {
                        resolved.push(direct);
                    }
                }
            } else if !resolved.contains(&candidate) {
                resolved.push(candidate);
            }
            if resolved.len() >= 6 {
                break;
            }
        }
        if !resolved.is_empty() {
            return Ok(resolved);
        }
        last_err =
            format!("no open direct link on {mirror}; add a supporter key in Anna's settings for fast downloads");
    }
    bail!("{last_err}")
}

fn looks_like_challenge(html: &str) -> bool {
    let low = html.to_ascii_lowercase();
    low.contains("ddos-guard")
        || low.contains("cf-challenge")
        || low.contains("just a moment...")
        || low.contains("checking your browser")
        || low.contains("verify you are human")
}

fn looks_like_html(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(256)];
    let s = String::from_utf8_lossy(head).trim_start().to_ascii_lowercase();
    s.starts_with("<!doctype html") || s.starts_with("<html")
}

pub fn is_md5(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Parses Anna's Archive `/search` HTML into `SearchResult` items.
/// Handles both live DOM cards and HTML-commented lazy result blocks.
pub fn parse_search_html(html: &str, mirror: &str) -> Vec<SearchResult> {
    // Anna's Archive wraps lower search cards in `<!-- ... -->` for JS hydration.
    let unwrapped = html.replace("<!--", " ").replace("-->", " ");
    let mut results = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cursor = 0usize;
    while let Some(pos) = unwrapped[cursor..].find("/md5/") {
        let start = cursor + pos + 5;
        let hash_end = start + 32;
        cursor = ceil_char_boundary(&unwrapped, start + 1);
        let Some(hash) = unwrapped.get(start..hash_end) else {
            if hash_end > unwrapped.len() {
                break;
            }
            continue;
        };
        if !is_md5(hash) {
            continue;
        }
        let md5 = hash.to_ascii_lowercase();
        if seen.contains(&md5) {
            continue;
        }
        // Advance past the closing `>` of the `<a href="/md5/...">` tag itself.
        let body_start = unwrapped[hash_end..].find('>').map(|rel| hash_end + rel + 1).unwrap_or(hash_end);
        let win_end = floor_char_boundary(&unwrapped, body_start.saturating_add(2600));
        // Clip at next `/md5/` result card so fields don't bleed across books.
        let next_card = unwrapped[body_start..win_end].find("/md5/").map(|rel| body_start + rel).unwrap_or(win_end);
        let snippet = &unwrapped[body_start..next_card];
        let texts = extract_text_chunks(snippet);
        let (title, author, format, size, language, year) = classify_card_texts(&texts);
        if title.is_empty() {
            // Cover-image anchor `<a href="/md5/..."><img .../></a>` carries no text;
            // leave `md5` out of `seen` so the sibling title anchor parses this book!
            continue;
        }
        seen.insert(md5.clone());
        results.push(SearchResult { md5, title, author, format, size, language, year, mirror: mirror.to_owned() });
        if results.len() >= 30 {
            break;
        }
    }
    results
}

fn strip_tag_blocks(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let low = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;
    while let Some(pos) = low[cursor..].find(&open) {
        let start = cursor + pos;
        out.push_str(&html[cursor..start]);
        if let Some(end_rel) = low[start..].find(&close) {
            cursor = start + end_rel + close.len();
        } else {
            cursor = html.len();
            break;
        }
    }
    out.push_str(&html[cursor..]);
    out
}

fn extract_text_chunks(html: &str) -> Vec<String> {
    let cleaned = strip_tag_blocks(&strip_tag_blocks(html, "script"), "style");
    let mut chunks = Vec::new();
    let mut in_tag = false;
    let mut cur = String::new();
    for ch in cleaned.chars() {
        match ch {
            '<' => {
                if !in_tag {
                    let clean = decode_html_entities(cur.trim());
                    if !clean.is_empty() {
                        chunks.push(clean);
                    }
                    cur.clear();
                    in_tag = true;
                }
            }
            '>' => in_tag = false,
            _ if !in_tag => cur.push(ch),
            _ => {}
        }
    }
    let clean = decode_html_entities(cur.trim());
    if !clean.is_empty() {
        chunks.push(clean);
    }
    chunks
}

fn classify_card_texts(chunks: &[String]) -> (String, String, String, String, String, String) {
    let mut title = String::new();
    let mut author = String::new();
    let mut format = String::new();
    let mut size = String::new();
    let mut language = String::new();
    let mut year = String::new();

    for raw in chunks {
        let s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.len() < 2 {
            continue;
        }
        // Metadata line typically looks like: "English [en] · EPUB · 1.2MB · 2020 · ..."
        // or comma-separated: "English [en], epub, 1.2MB, ..."
        let is_meta = (s.contains("·") || s.contains(", "))
            && ["epub", "pdf", "mobi", "azw3", "fb2", "cbz", "cbr", "djvu", "mb", "kb"]
                .iter()
                .any(|tok| s.to_ascii_lowercase().contains(tok));
        if is_meta {
            for part in s.split(['·', ',']) {
                let p = part.trim();
                let low = p.to_ascii_lowercase();
                if format.is_empty()
                    && matches!(low.as_str(), "epub" | "pdf" | "mobi" | "azw3" | "fb2" | "cbz" | "cbr" | "djvu")
                {
                    format = low;
                } else if size.is_empty()
                    && (low.ends_with("mb") || low.ends_with("kb") || low.ends_with("gb"))
                    && p.len() <= 14
                {
                    size = p.to_owned();
                } else if language.is_empty() && p.contains('[') && p.contains(']') && p.len() <= 28 {
                    language = p.to_owned();
                } else if year.is_empty() && p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()) {
                    year = p.to_owned();
                }
            }
            continue;
        }
        if title.is_empty() {
            // Skip stray leading path/hash or UI label noise.
            if s.starts_with('/') || s.eq_ignore_ascii_case("book") {
                continue;
            }
            title = s;
        } else if author.is_empty() && s.len() <= 120 {
            author = s;
        }
    }
    (title, author, format, size, language, year)
}

pub fn extract_download_links(html: &str, mirror: &str) -> Vec<String> {
    let mut direct_files = Vec::new();
    let mut slow = Vec::new();
    let mut partner_pages = Vec::new();
    let mut cursor = 0usize;
    while let Some(pos) = html[cursor..].find("href=") {
        let start = cursor + pos + 5;
        let bytes = html.as_bytes();
        let Some(&quote) = bytes.get(start) else { break };
        if quote != b'"' && quote != b'\'' {
            cursor = start;
            continue;
        }
        let rest = &html[start + 1..];
        let Some(end) = rest.find(quote as char) else { break };
        let href = decode_html_entities(&rest[..end]);
        cursor = start + 1 + end;
        if href.starts_with("/slow_download/") {
            let full = format!("{mirror}{href}");
            if !slow.contains(&full) {
                slow.push(full);
            }
        } else if href.starts_with("https://") || href.starts_with("http://") {
            let low = href.to_ascii_lowercase();
            if low.ends_with(".epub")
                || low.ends_with(".pdf")
                || low.ends_with(".mobi")
                || low.ends_with(".cbz")
                || low.contains("ipfs")
            {
                if !direct_files.contains(&href) {
                    direct_files.push(href);
                }
            } else if (low.contains("library.lol") || low.contains("libgen")) && !partner_pages.contains(&href) {
                partner_pages.push(href);
            }
        }
    }
    direct_files.extend(slow);
    direct_files.extend(partner_pages);
    direct_files
}

fn extract_direct_file_link(html: &str) -> Option<String> {
    let mut cursor = 0usize;
    while let Some(pos) = html[cursor..].find("href=") {
        let start = cursor + pos + 5;
        let bytes = html.as_bytes();
        let Some(&quote) = bytes.get(start) else { break };
        if quote != b'"' && quote != b'\'' {
            cursor = start;
            continue;
        }
        let rest = &html[start + 1..];
        let Some(end) = rest.find(quote as char) else { break };
        let href = decode_html_entities(&rest[..end]);
        cursor = start + 1 + end;
        if (href.starts_with("https://") || href.starts_with("http://"))
            && !href.contains("annas-archive.")
            && (href.contains("/get")
                || href.contains("download")
                || href.contains(".epub")
                || href.contains(".pdf")
                || href.contains(".mobi")
                || href.contains(".cbz"))
        {
            return Some(href);
        }
    }
    None
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

fn import_key_from_koreader(ko_home: &Path) -> Option<String> {
    let candidates = [
        ko_home.join("settings/annas_archive.lua"),
        ko_home.join("settings/annas.lua"),
        ko_home.join("settings/annas_archive.json"),
        ko_home.join("plugins/annasarchive.koplugin/config.json"),
        ko_home.join("plugins/annasarchive.koplugin/settings.lua"),
    ];
    for path in candidates {
        let Ok(raw) = std::fs::read_to_string(&path) else { continue };
        if let Some(key) = parse_imported_key(&raw) {
            return Some(key);
        }
    }
    None
}

fn parse_imported_key(raw: &str) -> Option<String> {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        for key in ["supporter_key", "api_key", "secret_key", "key"] {
            if let Some(s) = val.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                return Some(s.trim().to_owned());
            }
        }
    }
    for line in raw.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("--") {
            continue;
        }
        for key in ["supporter_key", "api_key", "secret_key", "key"] {
            for pat in [format!("[\"{key}\"]"), format!("['{key}']"), key.to_owned()] {
                if let Some(pos) = trimmed.find(&pat) {
                    let after = trimmed[pos + pat.len()..].trim_start();
                    if let Some(rest) = after.strip_prefix('=') {
                        let rest = rest.trim_start();
                        if let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'')
                            && let Some(end) = rest[1..].find(q)
                        {
                            let val = rest[1..1 + end].trim();
                            if !val.is_empty() {
                                return Some(val.to_owned());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrapes_live_and_commented_search_cards() {
        let html = r#"
            <div>
              <a href="/md5/0123456789abcdef0123456789abcdef" class="js-vim-focus">
                <div>English [en] · EPUB · 1.2MB · 1965</div>
                <h3>Dune</h3>
                <div>Frank Herbert</div>
              </a>
            </div>
            <!--
            <div>
              <a href="/md5/fedcba9876543210fedcba9876543210">
                <div>English [en], pdf, 3.4MB, 2008</div>
                <h3>Clean Code</h3>
                <div>Robert C. Martin</div>
              </a>
            </div>
            -->
        "#;
        let items = parse_search_html(html, "https://annas-archive.gd");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].md5, "0123456789abcdef0123456789abcdef");
        assert_eq!(items[0].title, "Dune");
        assert_eq!(items[0].author, "Frank Herbert");
        assert_eq!(items[0].format, "epub");
        assert_eq!(items[0].size, "1.2MB");
        assert_eq!(items[0].year, "1965");
        assert_eq!(items[1].title, "Clean Code");
        assert_eq!(items[1].format, "pdf");
    }

    #[test]
    fn extracts_download_links_with_direct_before_slow() {
        let html = r#"
            <a href="/slow_download/0123456789abcdef0123456789abcdef/0/0">Slow</a>
            <a href="https://ipfs.io/ipfs/QmTest/book.epub">IPFS</a>
        "#;
        let links = extract_download_links(html, "https://annas-archive.gd");
        assert_eq!(links.len(), 2);
        assert!(links[0].contains("ipfs.io"));
        assert!(links[1].contains("/slow_download/"));
    }

    #[test]
    fn rotates_mirrors_from_active_index() {
        let cfg = AnnasConfig { active_mirror: 2, ..AnnasConfig::default() };
        let ordered = cfg.ordered_mirrors();
        assert_eq!(ordered[0], DEFAULT_MIRRORS[2]);
        assert_eq!(ordered[3], DEFAULT_MIRRORS[1]);
    }

    #[test]
    fn handles_cover_anchor_before_title_utf8_boundaries_and_lua_key_import() {
        // Multi-byte UTF-8 ("·" = 2 bytes) padding crossing the 2600-byte window must never panic,
        // and an empty cover link `<a href="/md5/..."><img/></a>` must not drop the real title card.
        let pad = "· ".repeat(1400);
        let html = format!(
            r#"<div>
                 <a href="/md5/0123456789abcdef0123456789abcdef"><img src="cover.jpg"/></a>
                 <a href="/md5/0123456789abcdef0123456789abcdef">
                   <script>var ignored = "noise";</script>
                   <div>English [en] · EPUB · 2.1MB · 2024</div>
                   <h3>The Left Hand of Darkness</h3>
                   <div>Ursula K. Le Guin</div>
                   <p>{pad}</p>
                 </a>
               </div>"#
        );
        let items = parse_search_html(&html, "https://annas-archive.gd");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "The Left Hand of Darkness");
        assert_eq!(items[0].author, "Ursula K. Le Guin");

        let lua = "-- [\"secret_key\"] = \"commented\"\nreturn {\n  [\"secret_key\"] = \"anna-live-key\",\n}\n";
        assert_eq!(parse_imported_key(lua).as_deref(), Some("anna-live-key"));
    }
}
