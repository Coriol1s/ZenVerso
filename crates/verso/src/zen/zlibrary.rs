//! Native Z-Library `/eapi/` client: domain discovery, email/password or
//! `remix_userid`/`remix_userkey` auth (with read-only credential import from
//! `zenverso/data/koreader/`), search with language/format filters, Most
//! Popular, Recommended, My Books (Favorites/Booklists), and book downloads.
use crate::net::Client;
use crate::store::Store;
use crate::zen::{host, sources};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPLY_LIMIT: u64 = 8 * 1024 * 1024;
const BOOK_LIMIT: u64 = 256 * 1024 * 1024;
const CONFIG_FILE: &str = "zen-zlibrary.json";

/// Curated Z-Library EAPI domains tried during auto-discovery and fallback.
pub const DEFAULT_DOMAINS: [&str; 10] = [
    "https://z-library.sk",
    "https://1lib.sk",
    "https://z-lib.gd",
    "https://z-lib.fm",
    "https://z-lib.gl",
    "https://z-library.ec",
    "https://z-lib.by",
    "https://z-library.im",
    "https://z-library.la",
    "https://singlelogin.re",
];

pub const LANGUAGES: [(&str, &str); 8] = [
    ("", "Any language"),
    ("english", "English"),
    ("spanish", "Spanish"),
    ("french", "French"),
    ("german", "German"),
    ("russian", "Russian"),
    ("japanese", "Japanese"),
    ("chinese", "Chinese"),
];

pub const FORMATS: [(&str, &str); 6] = [
    ("", "Any format"),
    ("epub", "EPUB"),
    ("pdf", "PDF"),
    ("mobi", "MOBI"),
    ("fb2", "FB2"),
    ("cbz", "CBZ"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZLibConfig {
    pub base_url: String,
    pub source_header: String,
    pub remix_userid: String,
    pub remix_userkey: String,
    pub email: String,
    #[serde(default)]
    pub password: String,
    pub language: String,
    pub format: String,
}

impl Default for ZLibConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_DOMAINS[0].to_owned(),
            source_header: "android".to_owned(),
            remix_userid: String::new(),
            remix_userkey: String::new(),
            email: String::new(),
            password: String::new(),
            language: String::new(),
            format: "epub".to_owned(),
        }
    }
}

impl ZLibConfig {
    pub fn has_auth(&self) -> bool {
        !self.remix_userid.trim().is_empty() && !self.remix_userkey.trim().is_empty()
    }

    pub fn has_email_password(&self) -> bool {
        !self.email.trim().is_empty() && !self.password.is_empty()
    }

    pub fn normalized_base(&self) -> String {
        normalize_base_url(&self.base_url)
    }

    fn path(store: &Store) -> PathBuf {
        store.root().join(CONFIG_FILE)
    }

    /// Loads saved config; if unauthenticated, performs a read-only import from
    /// `zenverso/data/koreader/` and `/mnt/us/koreader/` when KOReader Z-Library
    /// credentials exist.
    pub fn load(store: &Store) -> Self {
        let path = Self::path(store);
        let mut cfg: Self =
            std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if !cfg.has_auth() {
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
                if let Some(imported) = import_from_koreader(&root) {
                    let mut changed = false;
                    if !imported.remix_userid.is_empty() && cfg.remix_userid.is_empty() {
                        cfg.remix_userid = imported.remix_userid;
                        changed = true;
                    }
                    if !imported.remix_userkey.is_empty() && cfg.remix_userkey.is_empty() {
                        cfg.remix_userkey = imported.remix_userkey;
                        changed = true;
                    }
                    if !imported.base_url.is_empty() && cfg.base_url == DEFAULT_DOMAINS[0] {
                        cfg.base_url = imported.base_url;
                        changed = true;
                    }
                    if !imported.email.is_empty() && cfg.email.is_empty() {
                        cfg.email = imported.email;
                        changed = true;
                    }
                    if !imported.password.is_empty() && cfg.password.is_empty() {
                        cfg.password = imported.password;
                        changed = true;
                    }
                    if changed {
                        let _ = cfg.save(store);
                    }
                    if cfg.has_auth() {
                        break;
                    }
                }
            }
        }
        cfg
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::store::atomic_bytes(&Self::path(store), &bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookItem {
    pub id: String,
    pub hash: String,
    pub title: String,
    pub author: String,
    pub extension: String,
    pub filesize: String,
    pub year: String,
    pub language: String,
    pub cover: String,
    pub description: String,
    pub publisher: String,
    pub pages: String,
    pub series: String,
    pub isbn: String,
    pub rating: String,
}

impl BookItem {
    pub fn subtitle(&self) -> String {
        let mut parts = Vec::new();
        if !self.author.is_empty() {
            parts.push(self.author.clone());
        }
        let mut meta = Vec::new();
        if !self.extension.is_empty() {
            meta.push(self.extension.to_uppercase());
        }
        if !self.filesize.is_empty() {
            meta.push(self.filesize.clone());
        }
        if !self.year.is_empty() && self.year != "0" {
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

    /// Merges richer fields from a `/eapi/book/{id}/{hash}` detail reply onto
    /// `self` without discarding fields already known from search results.
    pub fn merge_details(&self, detailed: BookItem) -> BookItem {
        let pick = |new: String, old: &str| if new.trim().is_empty() { old.to_owned() } else { new };
        BookItem {
            id: pick(detailed.id, &self.id),
            hash: pick(detailed.hash, &self.hash),
            title: pick(detailed.title, &self.title),
            author: pick(detailed.author, &self.author),
            extension: pick(detailed.extension, &self.extension),
            filesize: pick(detailed.filesize, &self.filesize),
            year: pick(detailed.year, &self.year),
            language: pick(detailed.language, &self.language),
            cover: pick(detailed.cover, &self.cover),
            description: pick(detailed.description, &self.description),
            publisher: pick(detailed.publisher, &self.publisher),
            pages: pick(detailed.pages, &self.pages),
            series: pick(detailed.series, &self.series),
            isbn: pick(detailed.isbn, &self.isbn),
            rating: pick(detailed.rating, &self.rating),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Booklist {
    pub id: String,
    pub hash: String,
    pub title: String,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Search,
    Popular,
    Recommended,
    Favorites,
    Booklists,
}

impl Section {
    pub const ALL: [Section; 5] =
        [Section::Search, Section::Popular, Section::Recommended, Section::Favorites, Section::Booklists];
}

fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return DEFAULT_DOMAINS[0].to_owned();
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.replacen("http://", "https://", 1)
    } else {
        format!("https://{trimmed}")
    }
}

fn api_client() -> Client {
    Client::named("ZLibrary/1.11.4 (Android)", Duration::from_secs(12), Duration::from_secs(30), true)
}

fn auth_headers(cfg: &ZLibConfig) -> Vec<(String, String)> {
    let mut headers = vec![
        ("source".to_owned(), if cfg.source_header.is_empty() { "android".to_owned() } else { cfg.source_header.clone() }),
        ("Accept".to_owned(), "application/json, text/javascript, */*; q=0.01".to_owned()),
    ];
    if cfg.has_auth() {
        let uid = cfg.remix_userid.trim();
        let key = cfg.remix_userkey.trim();
        headers.push(("remix-userid".to_owned(), uid.to_owned()));
        headers.push(("remix-userkey".to_owned(), key.to_owned()));
        headers.push(("Cookie".to_owned(), format!("remix_userid={uid}; remix_userkey={key}")));
    }
    headers
}

fn header_refs(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

fn looks_like_bot_challenge(body: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&body[..body.len().min(4096)]);
    if head.trim_start().starts_with('{') || head.trim_start().starts_with('[') {
        return false;
    }
    ["Verifying your browser", "DiamWall", "/cdn-cgi/mitigation/", "__cf_chl", "Just a moment", "Checking your browser"]
        .iter()
        .any(|m| head.contains(m))
}

fn candidate_domains(cfg: &ZLibConfig) -> Vec<String> {
    let mut out = vec![cfg.normalized_base()];
    for d in DEFAULT_DOMAINS {
        if !out.iter().any(|c| c == d) {
            out.push(d.to_owned());
        }
    }
    out
}

fn get_json(cfg: &ZLibConfig, path: &str) -> Result<serde_json::Value> {
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let client = api_client();
    let mut last_err = None;
    for base in candidate_domains(cfg).into_iter().take(4) {
        let url = format!("{base}{path}");
        match client.get_answer(&url, &refs, REPLY_LIMIT) {
            Ok(ans) => {
                if looks_like_bot_challenge(&ans.body) {
                    last_err = Some(anyhow!("domain {base} requires browser verification"));
                    continue;
                }
                return parse_eapi_json(&ans.body, ans.status);
            }
            Err(e) => {
                last_err = Some(anyhow!("{e}"));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("could not reach Z-Library")))
}

fn post_form_json(cfg: &ZLibConfig, path: &str, form: &[(&str, &str)]) -> Result<serde_json::Value> {
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let client = api_client();
    let mut last_err = None;
    for base in candidate_domains(cfg).into_iter().take(4) {
        let url = format!("{base}{path}");
        match client.post_form_answer(&url, &refs, form, REPLY_LIMIT) {
            Ok(ans) => {
                if looks_like_bot_challenge(&ans.body) {
                    last_err = Some(anyhow!("domain {base} requires browser verification"));
                    continue;
                }
                return parse_eapi_json(&ans.body, ans.status);
            }
            Err(e) => {
                last_err = Some(anyhow!("{e}"));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("could not reach Z-Library")))
}

fn parse_eapi_json(body: &[u8], status: u16) -> Result<serde_json::Value> {
    if status == 429 {
        bail!("Z-Library is rate-limiting searches right now (HTTP 429); try again shortly");
    }
    let value: serde_json::Value = serde_json::from_slice(body)
        .with_context(|| format!("Z-Library returned HTTP {status} (not JSON)"))?;
    if value.get("success").and_then(|v| v.as_i64()) == Some(0)
        || value.get("success").and_then(|v| v.as_bool()) == Some(false)
    {
        let msg = value
            .get("error")
            .or_else(|| value.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("request rejected");
        if msg.eq_ignore_ascii_case("Access denied") {
            bail!("Z-Library requires sign-in (open Account & Filters above)");
        }
        bail!("Z-Library: {msg}");
    }
    if status >= 400 {
        bail!("Z-Library returned HTTP {status}");
    }
    Ok(value)
}

/// Auto-discovers a reachable Z-Library EAPI domain using
/// `/eapi/info/domains/singlelogin`, `/eapi/info/domains`, and the mirror list.
pub fn discover_domain(cfg: &ZLibConfig) -> Result<String> {
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let client = api_client();
    for base in candidate_domains(cfg) {
        for ep in ["/eapi/info/domains/singlelogin", "/eapi/info/domains"] {
            let url = format!("{base}{ep}");
            if let Ok(ans) = client.get_answer(&url, &refs, REPLY_LIMIT)
                && ans.status < 400
                && !looks_like_bot_challenge(&ans.body)
                && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&ans.body)
            {
                if let Some(domain) = val.get("domains").and_then(|d| d.as_array()).and_then(|arr| {
                    arr.iter().find_map(|item| {
                        item.get("domain")
                            .and_then(|s| s.as_str())
                            .or_else(|| item.as_str())
                    })
                }) {
                    return Ok(normalize_base_url(domain));
                }
                return Ok(base);
            }
        }
    }
    bail!("could not reach any Z-Library domain; set a custom base URL in Account & Filters")
}

/// Logs in with email + password via `POST /eapi/user/login` and returns an
/// updated `ZLibConfig`.
pub fn login(cfg: &ZLibConfig, email: &str, password: &str) -> Result<ZLibConfig> {
    ensure!(!email.trim().is_empty() && !password.is_empty(), "enter both email and password");
    let val = post_form_json(cfg, "/eapi/user/login", &[("email", email.trim()), ("password", password)])?;
    let user = val.get("user").context("Z-Library login response missing user object")?;
    let userid = json_string(&user["id"]);
    let userkey = json_string(&user["remix_userkey"]);
    ensure!(!userid.is_empty() && !userkey.is_empty(), "Z-Library did not return credentials");
    let mut updated = cfg.clone();
    updated.email = email.trim().to_owned();
    updated.password = password.to_owned();
    updated.remix_userid = userid;
    updated.remix_userkey = userkey;
    if let Some(domain) = val.get("domain").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        updated.base_url = normalize_base_url(domain);
    }
    Ok(updated)
}

fn ensure_session(cfg: &ZLibConfig) -> Result<ZLibConfig> {
    if cfg.has_auth() {
        return Ok(cfg.clone());
    }
    if cfg.has_email_password() {
        return login(cfg, &cfg.email, &cfg.password);
    }
    bail!("Sign in to Z-Library first (tap Account & Filters above)")
}

pub fn search(cfg: &ZLibConfig, query: &str, page: u32) -> Result<Vec<BookItem>> {
    ensure!(!query.trim().is_empty(), "enter a search term");
    let active = ensure_session(cfg)?;
    let page_str = page.max(1).to_string();
    let mut form: Vec<(&str, &str)> =
        vec![("message", query.trim()), ("limit", "30"), ("page", &page_str), ("order", "bestmatch")];
    if !active.language.is_empty() {
        form.push(("languages[0]", &active.language));
    }
    if !active.format.is_empty() {
        form.push(("extensions[0]", &active.format));
    }
    let val = post_form_json(&active, "/eapi/book/search", &form)?;
    Ok(parse_books(&val))
}

pub fn most_popular(cfg: &ZLibConfig) -> Result<Vec<BookItem>> {
    let val = get_json(cfg, "/eapi/book/most-popular")?;
    Ok(parse_books(&val))
}

pub fn recommended(cfg: &ZLibConfig) -> Result<Vec<BookItem>> {
    let active = ensure_session(cfg)?;
    let val = get_json(&active, "/eapi/user/book/recommended")?;
    Ok(parse_books(&val))
}

pub fn favorites(cfg: &ZLibConfig, page: u32) -> Result<Vec<BookItem>> {
    let active = ensure_session(cfg)?;
    let path = format!("/eapi/user/book/saved?page={}&limit=25", page.max(1));
    let val = get_json(&active, &path)?;
    Ok(parse_books(&val))
}

pub fn booklists(cfg: &ZLibConfig) -> Result<Vec<Booklist>> {
    let active = ensure_session(cfg)?;
    let val = get_json(&active, "/eapi/user/booklist?limit=30")?;
    Ok(parse_booklists(&val))
}

pub fn booklist_books(cfg: &ZLibConfig, list: &Booklist) -> Result<Vec<BookItem>> {
    let active = ensure_session(cfg)?;
    let path = format!("/eapi/booklist/{}/{}/get-books?limit=30", list.id, list.hash);
    let val = get_json(&active, &path)?;
    Ok(parse_books(&val))
}

/// Fetches full metadata, cover URL, and synopsis from `/eapi/book/{id}/{hash}`.
pub fn book_details(cfg: &ZLibConfig, book: &BookItem) -> Result<BookItem> {
    ensure!(!book.id.is_empty() && !book.hash.is_empty(), "missing Z-Library book id or hash");
    let active = if cfg.has_auth() || cfg.has_email_password() {
        ensure_session(cfg).unwrap_or_else(|_| cfg.clone())
    } else {
        cfg.clone()
    };
    let path = format!("/eapi/book/{}/{}", book.id, book.hash);
    let val = get_json(&active, &path)?;
    let obj = val.get("book").unwrap_or(&val);
    let parsed = parse_book_obj(obj).context("Z-Library book details missing book object")?;
    Ok(book.merge_details(parsed))
}

/// Fetches and scales a book cover image for the detail card.
pub fn fetch_cover(
    url: &str,
    width: u32,
    height: u32,
    color: crate::gfx::ColorMode,
) -> Option<crate::library::covers::CoverImage> {
    let url = usable_cover_url(url);
    if url.is_empty() {
        return None;
    }
    let client = Client::named("ZLibrary/1.11.4 (Android)", Duration::from_secs(10), Duration::from_secs(20), true);
    let ans = client.get_headers_follow(&url, &[("Accept", "image/*")], 2 * 1024 * 1024).ok()?;
    if ans.status >= 400 || ans.body.is_empty() {
        return None;
    }
    crate::library::covers::from_bytes(&ans.body, width, height, color).ok()
}

/// Saves a book to the signed-in user's Z-Library Favorites list.
pub fn save_favorite(cfg: &ZLibConfig, book: &BookItem) -> Result<()> {
    let active = ensure_session(cfg)?;
    let path = format!("/eapi/user/book/{}/save", book.id);
    let _ = get_json(&active, &path)?;
    Ok(())
}

/// Expected destination path in `dir` for a Z-Library book download.
pub fn expected_download_path(book: &BookItem, dir: &Path) -> PathBuf {
    let ext = if book.extension.is_empty() { "epub" } else { &book.extension };
    dir.join(sources::safe_file_name(&book.title, &book.author, ext))
}

/// Resolves the download link via `/eapi/book/{id}/{hash}/file`, downloads the
/// file, validates it, and writes it atomically into `dir`.
pub fn download(cfg: &ZLibConfig, book: &BookItem, dir: &Path) -> Result<PathBuf> {
    let active = ensure_session(cfg)?;
    let path = format!("/eapi/book/{}/{}/file", book.id, book.hash);
    let val = get_json(&active, &path)?;
    let link = val
        .get("file")
        .and_then(|f| f.get("downloadLink"))
        .and_then(|v| v.as_str())
        .or_else(|| val.get("downloadLink").and_then(|v| v.as_str()))
        .context("Z-Library did not provide a download link (check daily download limit)")?;
    let ext = val
        .get("file")
        .and_then(|f| f.get("extension"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(if book.extension.is_empty() { "epub" } else { &book.extension });
    std::fs::create_dir_all(dir)?;
    let to = dir.join(sources::safe_file_name(&book.title, &book.author, ext));
    ensure!(!to.exists(), "already on this device");
    let download_client = Client::named("ZLibrary/1.11.4 (Android)", Duration::from_secs(20), Duration::from_secs(600), false);
    let ans = download_client.get_headers_follow(link, &[], BOOK_LIMIT).map_err(|e| anyhow!("{e}"))?;
    ensure!(ans.status < 400 && !ans.body.is_empty(), "download failed (HTTP {})", ans.status);
    if ext.eq_ignore_ascii_case("epub") {
        ensure!(ans.body.starts_with(b"PK\x03\x04"), "Z-Library didn't return a valid EPUB file");
    } else if ext.eq_ignore_ascii_case("pdf") {
        ensure!(
            ans.body.get(..1024).unwrap_or(&ans.body).windows(5).any(|w| w == b"%PDF-"),
            "Z-Library didn't return a valid PDF file"
        );
    }
    crate::store::atomic_bytes(&to, &ans.body)?;
    sources::mark_arrived();
    Ok(to)
}

fn json_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn usable_cover_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("cover-not-exists") || lower.contains("no-cover") || lower.contains("placeholder") {
        return String::new();
    }
    trimmed.to_owned()
}

fn format_rating(b: &serde_json::Value) -> String {
    let interest = json_string(&b["interestScore"]);
    let quality = json_string(&b["qualityScore"]);
    let valid = |s: &str| !s.is_empty() && s != "0" && s != "0.0" && s != "0.00";
    match (valid(&interest), valid(&quality)) {
        (true, true) => format!("{interest} / {quality}"),
        (true, false) => format!("{interest} / 5.0"),
        (false, true) => format!("{quality} / 5.0"),
        (false, false) => String::new(),
    }
}

pub fn parse_book_obj(b: &serde_json::Value) -> Option<BookItem> {
    let id = json_string(&b["id"]);
    let hash = json_string(&b["hash"]);
    let title = json_string(&b["title"]);
    if id.is_empty() || title.is_empty() {
        return None;
    }
    let pages_raw = json_string(&b["pages"]);
    let pages = if pages_raw == "0" { String::new() } else { pages_raw };
    let year_raw = json_string(&b["year"]);
    let year = if year_raw == "0" { String::new() } else { year_raw };
    let isbn = {
        let ident = json_string(&b["identifier"]);
        if !ident.is_empty() { ident } else { json_string(&b["isbn"]) }
    };
    Some(BookItem {
        id,
        hash,
        title,
        author: json_string(&b["author"]),
        extension: json_string(&b["extension"]).to_lowercase(),
        filesize: json_string(&b["filesizeString"]),
        year,
        language: json_string(&b["language"]),
        cover: usable_cover_url(&json_string(&b["cover"])),
        description: json_string(&b["description"]),
        publisher: json_string(&b["publisher"]),
        pages,
        series: json_string(&b["series"]),
        isbn,
        rating: format_rating(b),
    })
}

pub fn parse_books(val: &serde_json::Value) -> Vec<BookItem> {
    let arr = val
        .get("books")
        .or_else(|| val.get("list"))
        .or_else(|| val.get("results"))
        .and_then(|v| v.as_array());
    let Some(arr) = arr else { return Vec::new() };
    arr.iter().filter_map(parse_book_obj).collect()
}

pub fn parse_booklists(val: &serde_json::Value) -> Vec<Booklist> {
    let arr = val.get("booklists").or_else(|| val.get("list")).and_then(|v| v.as_array());
    let Some(arr) = arr else { return Vec::new() };
    arr.iter()
        .filter_map(|l| {
            let id = json_string(&l["id"]);
            let title = json_string(&l["title"]);
            if id.is_empty() || title.is_empty() {
                return None;
            }
            Some(Booklist {
                id,
                hash: json_string(&l["hash"]),
                title,
                count: l.get("quantity").or_else(|| l.get("booksCount")).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            })
        })
        .collect()
}

/// Read-only import of Z-Library credentials from a KOReader home directory
/// (supports `ZlibraryKO/zlibrary.koplugin`'s `settings/zlibrary.lua`,
/// `plugins/zlibrary.koplugin/zlibrary_credentials.lua`, `settings.reader.lua`,
/// and JSON/Lua variants).
pub fn import_from_koreader(ko_home: &Path) -> Option<ZLibConfig> {
    let candidates = [
        ko_home.join("plugins/zlibrary.koplugin/zlibrary_credentials.lua"),
        ko_home.join("settings/zlibrary.lua"),
        ko_home.join("settings/zlibrary.json"),
        ko_home.join("settings/zlibrary_settings.lua"),
        ko_home.join("settings/zlibrary_config.json"),
        ko_home.join("plugins/zlibrary.koplugin/config.json"),
        ko_home.join("plugins/zlibrary.koplugin/settings.lua"),
        ko_home.join("settings.reader.lua"),
    ];
    for path in candidates {
        let Ok(raw) = std::fs::read_to_string(&path) else { continue };
        if let Some(cfg) = parse_imported_credentials(&raw) {
            return Some(cfg);
        }
    }
    None
}

fn parse_imported_credentials(raw: &str) -> Option<ZLibConfig> {
    // JSON first
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        let obj = val.get("zlibrary").unwrap_or(&val);
        let uid = first_json_str(obj, &["zlib_user_id", "userId", "remix_userid", "userid", "user_id"]);
        let key = first_json_str(obj, &["zlib_user_key", "userKey", "remix_userkey", "userkey", "user_key"]);
        let email = first_json_str(obj, &["zlibrary_username", "email", "zlibrary_email"]);
        let password = first_json_str(obj, &["zlibrary_password", "password"]);
        if (!uid.is_empty() && !key.is_empty()) || (!email.is_empty() && !password.is_empty()) {
            let domain = first_json_str(obj, &["zlibrary_base_url", "baseUrl", "base_url", "domain", "endpoint", "mirror"]);
            return Some(ZLibConfig {
                base_url: if domain.is_empty() { DEFAULT_DOMAINS[0].to_owned() } else { normalize_base_url(&domain) },
                remix_userid: uid,
                remix_userkey: key,
                email,
                password,
                ..ZLibConfig::default()
            });
        }
    }
    // Strip Lua `--` line comments so commented template lines in `zlibrary_credentials.lua` are ignored.
    let uncommented: String = raw
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("--") { "" } else { line }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let uid = extract_lua_field(&uncommented, &["zlib_user_id", "userId", "remix_userid", "userid", "user_id"]);
    let key = extract_lua_field(&uncommented, &["zlib_user_key", "userKey", "remix_userkey", "userkey", "user_key"]);
    let email = extract_lua_field(&uncommented, &["zlibrary_username", "email", "zlibrary_email"]);
    let password = extract_lua_field(&uncommented, &["zlibrary_password", "password"]);
    if (!uid.is_empty() && !key.is_empty()) || (!email.is_empty() && !password.is_empty()) {
        let domain = extract_lua_field(
            &uncommented,
            &["zlibrary_base_url", "baseUrl", "base_url", "domain", "endpoint", "mirror", "zlibrary_url"],
        );
        return Some(ZLibConfig {
            base_url: if domain.is_empty() { DEFAULT_DOMAINS[0].to_owned() } else { normalize_base_url(&domain) },
            remix_userid: uid,
            remix_userkey: key,
            email,
            password,
            ..ZLibConfig::default()
        });
    }
    None
}

fn first_json_str(obj: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            let s = json_string(v);
            if !s.is_empty() {
                return s;
            }
        }
    }
    String::new()
}

fn extract_lua_field(raw: &str, keys: &[&str]) -> String {
    for key in keys {
        for pattern in [format!("[\"{key}\"]"), format!("['{key}']"), (*key).to_owned()] {
            let mut search = raw;
            while let Some(pos) = search.find(&pattern) {
                let after = &search[pos + pattern.len()..];
                let trimmed = after.trim_start();
                if let Some(rest) = trimmed.strip_prefix('=') {
                    let rest = rest.trim_start();
                    if let Some(val) = parse_lua_scalar(rest)
                        && !val.is_empty()
                    {
                        return val;
                    }
                }
                search = &search[pos + pattern.len()..];
            }
        }
    }
    String::new()
}

fn parse_lua_scalar(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let first = *bytes.first()?;
    if first == b'"' || first == b'\'' {
        let mut out = String::new();
        let mut escaped = false;
        for ch in s[1..].chars() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch as u8 == first {
                return Some(out);
            } else {
                out.push(ch);
            }
        }
        None
    } else if first.is_ascii_digit() {
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        Some(digits)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_books_and_booklists() {
        let books_json: serde_json::Value = serde_json::from_str(
            r#"{"success":1,"books":[{"id":42,"hash":"abc123","title":"Dune","author":"Frank Herbert","extension":"epub","filesizeString":"1.4 MB","year":"1965","language":"english"}]}"#,
        )
        .unwrap();
        let books = parse_books(&books_json);
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].id, "42");
        assert_eq!(books[0].hash, "abc123");
        assert_eq!(books[0].title, "Dune");
        assert!(books[0].subtitle().contains("EPUB"));

        let lists_json: serde_json::Value = serde_json::from_str(
            r#"{"success":1,"booklists":[{"id":7,"hash":"ff00","title":"Sci-Fi","quantity":12}]}"#,
        )
        .unwrap();
        let lists = parse_booklists(&lists_json);
        assert_eq!(lists.len(), 1);
        assert_eq!((lists[0].id.as_str(), lists[0].count), ("7", 12));
    }

    #[test]
    fn imports_credentials_from_koreader_lua_and_json() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(
            settings.join("zlibrary.lua"),
            "return {\n  [\"remix_userid\"] = \"99123\",\n  [\"remix_userkey\"] = \"secretkey456\",\n  [\"domain\"] = \"z-lib.gd\",\n}\n",
        )
        .unwrap();
        let imported = import_from_koreader(dir.path()).unwrap();
        assert_eq!(imported.remix_userid, "99123");
        assert_eq!(imported.remix_userkey, "secretkey456");
        assert_eq!(imported.base_url, "https://z-lib.gd");

        let json_cfg = parse_imported_credentials(
            r#"{"remix_userid": 777, "remix_userkey": "tok", "base_url": "https://z-library.sk"}"#,
        )
        .unwrap();
        assert_eq!(json_cfg.remix_userid, "777");
        assert_eq!(json_cfg.remix_userkey, "tok");

        // Official ZlibraryKO/zlibrary.koplugin keys + commented template lines
        let ko_cfg = parse_imported_credentials(
            "-- [\"zlib_user_id\"] = \"ignored\"\nreturn {\n  [\"zlib_user_id\"] = \"55511\",\n  [\"zlib_user_key\"] = \"livekey\",\n  [\"zlibrary_base_url\"] = \"https://1lib.sk\",\n  [\"zlibrary_username\"] = \"reader@example.com\",\n}\n",
        )
        .unwrap();
        assert_eq!(ko_cfg.remix_userid, "55511");
        assert_eq!(ko_cfg.remix_userkey, "livekey");
        assert_eq!(ko_cfg.base_url, "https://1lib.sk");
        assert_eq!(ko_cfg.email, "reader@example.com");
    }

    #[test]
    fn surfaces_eapi_error_messages() {
        let err = parse_eapi_json(br#"{"success":0,"error":"Daily limit reached"}"#, 200).unwrap_err();
        assert!(err.to_string().contains("Daily limit reached"));
    }

    #[test]
    fn parses_book_details_filters_placeholder_cover_and_merges() {
        let search_item = BookItem {
            id: "101".into(),
            hash: "deadbeef".into(),
            title: "Dune".into(),
            author: "Frank Herbert".into(),
            extension: "epub".into(),
            filesize: "1.4 MB".into(),
            year: "1965".into(),
            language: "english".into(),
            ..BookItem::default()
        };

        let detail_json: serde_json::Value = serde_json::from_str(
            r#"{
                "id": 101,
                "hash": "deadbeef",
                "title": "Dune",
                "author": "",
                "extension": "EPUB",
                "filesizeString": "",
                "year": "1965",
                "language": "English",
                "cover": "https://covers.example.org/dune.jpg",
                "description": "Set on the desert planet Arrakis.",
                "publisher": "Chilton Books",
                "pages": 412,
                "series": "Dune Chronicles",
                "identifier": "9780441172719",
                "interestScore": "4.9",
                "qualityScore": "5.0"
            }"#,
        )
        .unwrap();
        let detail = parse_book_obj(&detail_json).unwrap();
        let merged = search_item.merge_details(detail);
        assert_eq!(merged.author, "Frank Herbert", "empty detail field keeps search author");
        assert_eq!(merged.filesize, "1.4 MB", "empty detail field keeps search filesize");
        assert_eq!(merged.cover, "https://covers.example.org/dune.jpg");
        assert_eq!(merged.description, "Set on the desert planet Arrakis.");
        assert_eq!(merged.publisher, "Chilton Books");
        assert_eq!(merged.pages, "412");
        assert_eq!(merged.series, "Dune Chronicles");
        assert_eq!(merged.isbn, "9780441172719");
        assert_eq!(merged.rating, "4.9 / 5.0");

        // Placeholder covers are ignored so the card shows its clean cover fallback.
        let placeholder_json: serde_json::Value = serde_json::from_str(
            r#"{"id": 102, "hash": "aa", "title": "No Cover", "cover": "https://z-library.sk/img/cover-not-exists.png"}"#,
        )
        .unwrap();
        let parsed = parse_book_obj(&placeholder_json).unwrap();
        assert!(parsed.cover.is_empty());
    }
}
