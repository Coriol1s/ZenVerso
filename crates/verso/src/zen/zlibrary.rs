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

pub const FORMATS: [(&str, &str); 6] =
    [("", "Any format"), ("epub", "EPUB"), ("pdf", "PDF"), ("mobi", "MOBI"), ("fb2", "FB2"), ("cbz", "CBZ")];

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
    #[serde(default)]
    pub koreader_imported: bool,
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
            koreader_imported: false,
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

    /// Loads saved config; if unauthenticated and not previously imported/signed out,
    /// performs a one-time read-only import from `zenverso/data/koreader/` and
    /// `/mnt/us/koreader/` when KOReader Z-Library credentials exist.
    pub fn load(store: &Store) -> Self {
        let path = Self::path(store);
        let mut cfg: Self = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if !cfg.has_auth() && !cfg.has_email_password() && !cfg.koreader_imported {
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
                        cfg.koreader_imported = true;
                        let _ = cfg.save(store);
                    }
                    if cfg.has_auth() || cfg.has_email_password() {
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
    pub subtitle: String,
    pub author: String,
    pub extension: String,
    pub filesize: String,
    pub year: String,
    pub published_date: String,
    pub language: String,
    pub cover: String,
    pub description: String,
    pub publisher: String,
    pub pages: String,
    pub series: String,
    pub edition: String,
    pub volume: String,
    pub categories: Vec<String>,
    pub isbn: String,
    pub isbn10: String,
    pub isbn13: String,
    pub asin: String,
    pub rating: String,
    pub rating_value: String,
    pub rating_count: u32,
    pub interest_score: String,
    pub quality_score: String,
    pub href: String,
    pub md5: String,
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

    /// Merges richer fields from a `/eapi/book/{id}/{hash}` detail reply or
    /// metadata enrichment onto `self` without discarding fields already known.
    pub fn merge_details(&self, detailed: BookItem) -> BookItem {
        let pick = |new: String, old: &str| if new.trim().is_empty() { old.to_owned() } else { new };
        let pick_longer = |new: String, old: &str| {
            if new.trim().len() > old.trim().len() { new } else { old.to_owned() }
        };
        let mut categories = self.categories.clone();
        for cat in detailed.categories {
            let trimmed = cat.trim();
            if !trimmed.is_empty() && !categories.iter().any(|c| c.eq_ignore_ascii_case(trimmed)) {
                categories.push(trimmed.to_owned());
            }
        }
        let (rating_value, rating_count) = if !detailed.rating_value.trim().is_empty()
            && (self.rating_value.trim().is_empty() || detailed.rating_count > self.rating_count)
        {
            (detailed.rating_value, detailed.rating_count)
        } else {
            (self.rating_value.clone(), self.rating_count)
        };
        BookItem {
            id: pick(detailed.id, &self.id),
            hash: pick(detailed.hash, &self.hash),
            title: pick(detailed.title, &self.title),
            subtitle: pick(detailed.subtitle, &self.subtitle),
            author: pick(detailed.author, &self.author),
            extension: pick(detailed.extension, &self.extension),
            filesize: pick(detailed.filesize, &self.filesize),
            year: pick(detailed.year, &self.year),
            published_date: pick(detailed.published_date, &self.published_date),
            language: pick(detailed.language, &self.language),
            cover: pick(detailed.cover, &self.cover),
            description: pick_longer(detailed.description, &self.description),
            publisher: pick(detailed.publisher, &self.publisher),
            pages: pick(detailed.pages, &self.pages),
            series: pick(detailed.series, &self.series),
            edition: pick(detailed.edition, &self.edition),
            volume: pick(detailed.volume, &self.volume),
            categories,
            isbn: pick(detailed.isbn, &self.isbn),
            isbn10: pick(detailed.isbn10, &self.isbn10),
            isbn13: pick(detailed.isbn13, &self.isbn13),
            asin: pick(detailed.asin, &self.asin),
            rating: pick(detailed.rating, &self.rating),
            rating_value,
            rating_count,
            interest_score: pick(detailed.interest_score, &self.interest_score),
            quality_score: pick(detailed.quality_score, &self.quality_score),
            href: pick(detailed.href, &self.href),
            md5: pick(detailed.md5, &self.md5),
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
        (
            "source".to_owned(),
            if cfg.source_header.is_empty() { "android".to_owned() } else { cfg.source_header.clone() },
        ),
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

fn looks_like_html_bytes(body: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&body[..body.len().min(256)]);
    let trimmed = head.trim_start().to_ascii_lowercase();
    trimmed.starts_with("<!doctype html") || trimmed.starts_with("<html")
}

fn should_try_next_domain(status: u16, body: &[u8]) -> bool {
    if looks_like_bot_challenge(body) {
        return true;
    }
    if (300..400).contains(&status) || status == 403 || status >= 500 {
        return true;
    }
    if looks_like_html_bytes(body) {
        return true;
    }
    false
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
                if should_try_next_domain(ans.status, &ans.body) {
                    last_err = Some(anyhow!("domain {base} returned HTTP {}", ans.status));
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
                if should_try_next_domain(ans.status, &ans.body) {
                    last_err = Some(anyhow!("domain {base} returned HTTP {}", ans.status));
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
    let value: serde_json::Value =
        serde_json::from_slice(body).with_context(|| format!("Z-Library returned HTTP {status} (not JSON)"))?;
    if value.get("success").and_then(|v| v.as_i64()) == Some(0)
        || value.get("success").and_then(|v| v.as_bool()) == Some(false)
    {
        let msg =
            value.get("error").or_else(|| value.get("message")).and_then(|v| v.as_str()).unwrap_or("request rejected");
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
                    arr.iter().find_map(|item| item.get("domain").and_then(|s| s.as_str()).or_else(|| item.as_str()))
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
    updated.koreader_imported = true;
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

/// Ensures `cfg` has valid session tokens, persisting freshly logged-in tokens
/// back to `zen-zlibrary.json` so subsequent calls don't re-login every time.
pub fn ensure_session_saved(cfg: &ZLibConfig, store: &Store) -> Result<ZLibConfig> {
    let active = ensure_session(cfg)?;
    if active != *cfg {
        let _ = active.save(store);
    }
    Ok(active)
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

/// Fetches full metadata, cover URL, synopsis, categories, ratings, and ISBNs
/// from `/eapi/book/{id}/{hash}`, then enriches any missing Kindle Store-style
/// fields (synopsis, star rating, genres/categories, pages, publication date,
/// ISBN-10/13, high-res cover) from Google Books and Open Library.
pub fn book_details(cfg: &ZLibConfig, book: &BookItem) -> Result<BookItem> {
    let mut merged = book.clone();
    let mut eapi_err = None;
    if !book.id.is_empty() && !book.hash.is_empty() {
        let active = if cfg.has_auth() || cfg.has_email_password() {
            ensure_session(cfg).unwrap_or_else(|_| cfg.clone())
        } else {
            cfg.clone()
        };
        let path = format!("/eapi/book/{}/{}", book.id, book.hash);
        match get_json(&active, &path) {
            Ok(val) => {
                let obj = val.get("book").unwrap_or(&val);
                if let Some(parsed) = parse_book_obj(obj) {
                    merged = merged.merge_details(parsed);
                }
            }
            Err(e) => eapi_err = Some(e),
        }
        // Fallback: if EAPI returned no description and we have a web href, try
        // reading the Z-Library book page's description box directly.
        if merged.description.trim().len() < 40
            && !merged.href.is_empty()
            && let Some(desc) = fetch_zlib_page_description(&active, &merged.href)
        {
            merged.description = desc;
        }
    }

    // Enrich missing Kindle Store fields (synopsis, star ratings, categories,
    // pages, publication date, ISBN-10/13, subtitle, cover) from Google Books
    // and Open Library.
    let needs_enrichment = merged.description.trim().len() < 80
        || merged.categories.is_empty()
        || merged.rating_value.is_empty()
        || merged.pages.is_empty()
        || merged.published_date.is_empty()
        || merged.cover.is_empty();
    if needs_enrichment && !merged.title.trim().is_empty() {
        if let Some(gb) = enrich_google_books(&merged) {
            merged = merged.merge_details(gb);
        }
        let still_missing = merged.description.trim().len() < 80
            || merged.categories.is_empty()
            || merged.rating_value.is_empty()
            || merged.pages.is_empty()
            || merged.cover.is_empty();
        if still_missing && let Some(ol) = enrich_open_library(&merged) {
            merged = merged.merge_details(ol);
        }
    }

    if merged == *book
        && let Some(err) = eapi_err
    {
        return Err(err);
    }
    Ok(merged)
}

fn fetch_zlib_page_description(cfg: &ZLibConfig, href: &str) -> Option<String> {
    let url = if href.starts_with("https://") || href.starts_with("http://") {
        href.to_owned()
    } else if href.starts_with('/') {
        format!("{}{href}", cfg.normalized_base())
    } else {
        return None;
    };
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let client = Client::named(
        "Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36",
        Duration::from_secs(8),
        Duration::from_secs(15),
        true,
    );
    let ans = client.get_headers_follow(&url, &refs, 1024 * 1024).ok()?;
    if ans.status >= 400 || looks_like_bot_challenge(&ans.body) {
        return None;
    }
    let html = String::from_utf8_lossy(&ans.body);
    extract_html_book_description(&html)
}

fn decode_basic_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

fn extract_meta_attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    for quote in ['"', '\''] {
        let pat = format!("{name}={quote}");
        if let Some(pos) = low.find(&pat) {
            let start = pos + pat.len();
            if let Some(end) = tag[start..].find(quote) {
                return Some(decode_basic_entities(tag[start..start + end].trim()));
            }
        }
    }
    None
}

fn extract_balanced_div(after_open_gt: &str) -> Option<&str> {
    let low = after_open_gt.to_ascii_lowercase();
    let mut depth = 1usize;
    let mut cursor = 0usize;
    while cursor < low.len() {
        let next_open = low[cursor..].find("<div").map(|i| cursor + i);
        let next_close = low[cursor..].find("</div").map(|i| cursor + i);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                depth += 1;
                cursor = o + 4;
            }
            (_, Some(c)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(&after_open_gt[..c]);
                }
                cursor = c + 5;
            }
            _ => return None,
        }
    }
    None
}

fn extract_html_book_description(html: &str) -> Option<String> {
    // Prefer Z-Library's dedicated #bookDescriptionBox div (handling nested <div>s).
    for marker in ["id=\"bookDescriptionBox\"", "id='bookDescriptionBox'", "class=\"bookDescriptionBox\""] {
        if let Some(pos) = html.find(marker) {
            let after = &html[pos..];
            if let Some(gt) = after.find('>') {
                let inner = &after[gt + 1..];
                if let Some(body) = extract_balanced_div(inner) {
                    let snippet = body.trim();
                    if snippet.len() >= 25 {
                        return Some(snippet.to_owned());
                    }
                }
            }
        }
    }
    // Fallback: <meta name="description" content="..."> or og:description in any attribute order.
    let mut cursor = 0usize;
    while let Some(pos) = html[cursor..].find("<meta") {
        let start = cursor + pos;
        let Some(end_rel) = html[start..].find('>') else { break };
        let tag = &html[start..start + end_rel + 1];
        cursor = start + end_rel + 1;
        let prop = extract_meta_attr(tag, "property").unwrap_or_default();
        let name = extract_meta_attr(tag, "name").unwrap_or_default();
        if (prop.eq_ignore_ascii_case("og:description") || name.eq_ignore_ascii_case("description"))
            && let Some(text) = extract_meta_attr(tag, "content")
            && text.len() >= 40
            && !text.to_ascii_lowercase().contains("download books for free")
        {
            return Some(text);
        }
    }
    None
}

fn enrich_google_books(book: &BookItem) -> Option<BookItem> {
    let client = Client::new(Duration::from_secs(8), Duration::from_secs(14), true);
    let mut queries = Vec::new();
    let isbn_key = if !book.isbn13.is_empty() {
        book.isbn13.as_str()
    } else if !book.isbn10.is_empty() {
        book.isbn10.as_str()
    } else {
        ""
    };
    if !isbn_key.is_empty() {
        queries.push(format!("isbn:{isbn_key}"));
    }
    let clean_title = clean_lookup_title(&book.title);
    let first_author = primary_author(&book.author);
    if !clean_title.is_empty() {
        if !first_author.is_empty() {
            queries.push(format!("intitle:{clean_title} inauthor:{first_author}"));
        }
        queries.push(clean_title.clone());
    }
    for q in queries {
        let Ok(body) = client.get_query(
            "https://www.googleapis.com/books/v1/volumes",
            &[("q", q.as_str()), ("maxResults", "5")],
            2 * 1024 * 1024,
        ) else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&body) else { continue };
        if let Some(found) = parse_google_books_enrichment(&val, &clean_title, &first_author) {
            return Some(found);
        }
    }
    None
}

pub fn parse_google_books_enrichment(
    val: &serde_json::Value,
    target_title: &str,
    target_author: &str,
) -> Option<BookItem> {
    let items = val.get("items")?.as_array()?;
    let mut best: Option<(i32, BookItem)> = None;
    for item in items {
        let Some(v) = item.get("volumeInfo") else { continue };
        let title = json_string(&v["title"]);
        if title.is_empty() {
            continue;
        }
        let authors = v
            .get("authors")
            .and_then(|a| a.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let score = match_score(target_title, target_author, &title, &authors);
        if score < 1 {
            continue;
        }
        let description = json_string(&v["description"]);
        let subtitle = json_string(&v["subtitle"]);
        let publisher = json_string(&v["publisher"]);
        let published_date = json_string(&v["publishedDate"]);
        let pages_raw = json_string(&v["pageCount"]);
        let pages = if pages_raw == "0" { String::new() } else { pages_raw };
        let categories: Vec<String> = v
            .get("categories")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_owned())).filter(|s| !s.is_empty()).collect()
            })
            .unwrap_or_default();
        let mut isbn10 = String::new();
        let mut isbn13 = String::new();
        if let Some(ids) = v.get("industryIdentifiers").and_then(|x| x.as_array()) {
            for id_obj in ids {
                let kind = json_string(&id_obj["type"]);
                let ident = json_string(&id_obj["identifier"]);
                if kind == "ISBN_13" && isbn13.is_empty() {
                    isbn13 = ident;
                } else if kind == "ISBN_10" && isbn10.is_empty() {
                    isbn10 = ident;
                }
            }
        }
        let rating_value = v
            .get("averageRating")
            .and_then(|r| r.as_f64())
            .filter(|r| *r > 0.0)
            .map(|r| format!("{r:.1}"))
            .unwrap_or_default();
        let rating_count = v.get("ratingsCount").and_then(|c| c.as_u64()).unwrap_or(0) as u32;
        let cover = v
            .get("imageLinks")
            .and_then(|l| {
                l.get("extraLarge")
                    .or_else(|| l.get("large"))
                    .or_else(|| l.get("medium"))
                    .or_else(|| l.get("thumbnail"))
                    .or_else(|| l.get("smallThumbnail"))
            })
            .and_then(|u| u.as_str())
            .map(|u| u.replacen("http://", "https://", 1).replace("&edge=curl", ""))
            .unwrap_or_default();
        let richness = (if description.len() >= 80 { 4 } else { 0 })
            + (if !categories.is_empty() { 2 } else { 0 })
            + (if !rating_value.is_empty() { 2 } else { 0 })
            + (if !pages.is_empty() { 1 } else { 0 });
        let total = score * 10 + richness;
        let candidate = BookItem {
            subtitle,
            published_date,
            cover: usable_cover_url(&cover),
            description,
            publisher,
            pages,
            categories,
            isbn10,
            isbn13,
            rating_value,
            rating_count,
            ..BookItem::default()
        };
        if best.as_ref().is_none_or(|(s, _)| total > *s) {
            best = Some((total, candidate));
        }
    }
    best.map(|(_, b)| b)
}

fn enrich_open_library(book: &BookItem) -> Option<BookItem> {
    let client = Client::new(Duration::from_secs(8), Duration::from_secs(14), true);
    let clean_title = clean_lookup_title(&book.title);
    let first_author = primary_author(&book.author);
    let fields = "key,title,author_name,first_publish_year,number_of_pages_median,publisher,isbn,subject,cover_i,ratings_average,ratings_count";
    let isbn_q = if !book.isbn13.is_empty() {
        book.isbn13.as_str()
    } else if !book.isbn10.is_empty() {
        book.isbn10.as_str()
    } else {
        ""
    };
    let mut attempts: Vec<Vec<(&str, &str)>> = Vec::new();
    if !isbn_q.is_empty() {
        attempts.push(vec![("limit", "5"), ("fields", fields), ("isbn", isbn_q)]);
    }
    if !clean_title.is_empty() {
        let mut by_title = vec![("limit", "5"), ("fields", fields), ("title", clean_title.as_str())];
        if !first_author.is_empty() {
            by_title.push(("author", first_author.as_str()));
        }
        attempts.push(by_title);
    }
    let mut found = None;
    for params in attempts {
        let Ok(body) = client.get_query("https://openlibrary.org/search.json", &params, 2 * 1024 * 1024) else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&body) else { continue };
        if let Some(hit) = parse_open_library_doc(&val, &clean_title, &first_author) {
            found = Some(hit);
            break;
        }
    }
    let (work_key, mut out) = found?;
    if !work_key.is_empty() {
        let work_url = format!("https://openlibrary.org{work_key}.json");
        if let Ok(wbody) = client.get_query(&work_url, &[], 1024 * 1024)
            && let Ok(wval) = serde_json::from_slice::<serde_json::Value>(&wbody)
        {
            if let Some(desc) = extract_open_library_description(&wval) {
                out.description = desc;
            }
            if out.categories.is_empty()
                && let Some(subs) = wval.get("subjects").and_then(|s| s.as_array())
            {
                out.categories = subs
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_owned()))
                    .filter(|s| !s.is_empty() && s.len() <= 36)
                    .take(6)
                    .collect();
            }
        }
    }
    Some(out)
}

fn extract_open_library_description(wval: &serde_json::Value) -> Option<String> {
    let raw = match wval.get("description")? {
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Object(map) => map.get("value").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned(),
        _ => return None,
    };
    (!raw.is_empty()).then_some(raw)
}

pub fn parse_open_library_doc(
    val: &serde_json::Value,
    target_title: &str,
    target_author: &str,
) -> Option<(String, BookItem)> {
    let docs = val.get("docs")?.as_array()?;
    let mut best: Option<(i32, String, BookItem)> = None;
    for d in docs {
        let title = json_string(&d["title"]);
        if title.is_empty() {
            continue;
        }
        let authors = d
            .get("author_name")
            .and_then(|a| a.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let score = match_score(target_title, target_author, &title, &authors);
        if score < 1 {
            continue;
        }
        let work_key = json_string(&d["key"]);
        let pages_raw = json_string(&d["number_of_pages_median"]);
        let pages = if pages_raw == "0" { String::new() } else { pages_raw };
        let year = json_string(&d["first_publish_year"]);
        let publisher = d
            .get("publisher")
            .and_then(|p| p.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_owned();
        let categories: Vec<String> = d
            .get("subject")
            .and_then(|s| s.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_owned()))
                    .filter(|s| !s.is_empty() && s.len() <= 36)
                    .take(6)
                    .collect()
            })
            .unwrap_or_default();
        let mut isbn10 = String::new();
        let mut isbn13 = String::new();
        if let Some(isbns) = d.get("isbn").and_then(|x| x.as_array()) {
            let joined = isbns.iter().filter_map(|v| v.as_str()).take(12).collect::<Vec<_>>().join(",");
            let (i13, i10, _) = parse_identifiers(&joined);
            isbn13 = i13;
            isbn10 = i10;
        }
        let rating_value = d
            .get("ratings_average")
            .and_then(|r| r.as_f64())
            .filter(|r| *r > 0.0)
            .map(|r| format!("{r:.1}"))
            .unwrap_or_default();
        let rating_count = d.get("ratings_count").and_then(|c| c.as_u64()).unwrap_or(0) as u32;
        let cover = d
            .get("cover_i")
            .and_then(|c| c.as_u64())
            .map(|id| format!("https://covers.openlibrary.org/b/id/{id}-L.jpg"))
            .unwrap_or_default();
        let item = BookItem {
            year,
            cover,
            publisher,
            pages,
            categories,
            isbn10,
            isbn13,
            rating_value,
            rating_count,
            ..BookItem::default()
        };
        if best.as_ref().is_none_or(|(s, _, _)| score > *s) {
            best = Some((score, work_key, item));
        }
    }
    best.map(|(_, k, item)| (k, item))
}

fn clean_lookup_title(raw: &str) -> String {
    let mut s = raw.trim();
    for sep in [" (", " [", " : ", ": "] {
        if let Some((head, _)) = s.split_once(sep)
            && head.trim().len() >= 3
        {
            s = head.trim();
        }
    }
    s.to_owned()
}

fn primary_author(raw: &str) -> String {
    raw.split([',', ';', '&']).next().unwrap_or("").trim().to_owned()
}

fn match_score(target_title: &str, target_author: &str, cand_title: &str, cand_authors: &str) -> i32 {
    let fold = |s: &str| -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if c.is_alphanumeric() {
                for lc in c.to_lowercase() {
                    out.push(lc);
                }
            } else {
                out.push(' ');
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let tt = fold(target_title);
    let ct = fold(cand_title);
    if tt.is_empty() || ct.is_empty() {
        return 0;
    }
    let mut score = 0;
    if tt == ct {
        score += 4;
    } else if ct.contains(&tt) || tt.contains(&ct) {
        score += 3;
    } else {
        let tw: Vec<&str> = tt.split_whitespace().filter(|w| w.len() >= 3).collect();
        if !tw.is_empty() {
            let hits = tw.iter().filter(|w| ct.contains(**w)).count();
            if hits * 2 >= tw.len() {
                score += 1;
            }
        }
    }
    if score == 0 {
        return 0;
    }
    let ta = fold(target_author);
    let ca = fold(cand_authors);
    if !ta.is_empty()
        && !ca.is_empty()
        && let Some(last) = ta.split_whitespace().last()
        && last.len() >= 3
        && ca.contains(last)
    {
        score += 3;
    }
    score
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
    ensure!(!book.id.trim().is_empty() && !book.hash.trim().is_empty(), "book is missing Z-Library id/hash");
    let active = ensure_session(cfg)?;
    let path = format!("/eapi/book/{}/{}/file", book.id, book.hash);
    let val = get_json(&active, &path)?;
    let raw_link = val
        .get("file")
        .and_then(|f| f.get("downloadLink"))
        .and_then(|v| v.as_str())
        .or_else(|| val.get("downloadLink").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("Z-Library did not provide a download link (check daily download limit)")?;
    let link = if raw_link.starts_with('/') {
        format!("{}{raw_link}", active.normalized_base())
    } else if raw_link.starts_with("http://") || raw_link.starts_with("https://") {
        raw_link.to_owned()
    } else {
        bail!("Z-Library returned an invalid download link");
    };
    let ext = val
        .get("file")
        .and_then(|f| f.get("extension"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(if book.extension.is_empty() { "epub" } else { &book.extension });
    std::fs::create_dir_all(dir)?;
    let to = dir.join(sources::safe_file_name(&book.title, &book.author, ext));
    ensure!(!to.exists(), "already on this device");
    let download_client =
        Client::named("ZLibrary/1.11.4 (Android)", Duration::from_secs(20), Duration::from_secs(600), false);
    let ans = download_client.get_headers_follow(&link, &[], BOOK_LIMIT).map_err(|e| anyhow!("{e}"))?;
    ensure!(ans.status < 400 && !ans.body.is_empty(), "download failed (HTTP {})", ans.status);
    ensure!(
        !looks_like_html_bytes(&ans.body) && !looks_like_bot_challenge(&ans.body),
        "Z-Library returned a web page instead of the book file (check daily download limit)"
    );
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

fn valid_score(s: &str) -> bool {
    !s.is_empty() && s != "0" && s != "0.0" && s != "0.00"
}

fn format_rating(b: &serde_json::Value) -> String {
    let interest = json_string(&b["interestScore"]);
    let quality = json_string(&b["qualityScore"]);
    match (valid_score(&interest), valid_score(&quality)) {
        (true, true) => format!("{interest} / {quality}"),
        (true, false) => format!("{interest} / 5.0"),
        (false, true) => format!("{quality} / 5.0"),
        (false, false) => String::new(),
    }
}

/// Splits Z-Library's comma-separated `identifier` field into `(isbn13, isbn10, asin)`.
pub fn parse_identifiers(raw: &str) -> (String, String, String) {
    let mut isbn13 = String::new();
    let mut isbn10 = String::new();
    let mut asin = String::new();
    for part in raw.split([',', ';', ' ']) {
        let token = part.trim().trim_matches(|c: char| c == '"' || c == '\'');
        if token.is_empty() {
            continue;
        }
        let cleaned: String = token.chars().filter(|c| *c != '-').collect();
        if !cleaned.is_ascii() {
            continue;
        }
        if cleaned.len() == 13
            && cleaned.bytes().all(|b| b.is_ascii_digit())
            && (cleaned.starts_with("978") || cleaned.starts_with("979"))
        {
            if isbn13.is_empty() {
                isbn13 = cleaned;
            }
        } else if cleaned.len() == 10
            && cleaned.as_bytes()[..9].iter().all(u8::is_ascii_digit)
            && (cleaned.as_bytes()[9].is_ascii_digit() || matches!(cleaned.as_bytes()[9], b'X' | b'x'))
        {
            if isbn10.is_empty() {
                isbn10 = cleaned.to_ascii_uppercase();
            }
        } else if cleaned.len() == 10
            && cleaned.starts_with('B')
            && cleaned.bytes().all(|b| b.is_ascii_alphanumeric())
            && asin.is_empty()
        {
            asin = cleaned.to_ascii_uppercase();
        }
    }
    (isbn13, isbn10, asin)
}

fn parse_categories(b: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_one = |s: &str| {
        for piece in s.split(['/', '>', '—', ',']) {
            let trimmed = piece.trim();
            if !trimmed.is_empty() && !out.iter().any(|c: &String| c.eq_ignore_ascii_case(trimmed)) {
                out.push(trimmed.to_owned());
            }
        }
    };
    for key in ["categories", "categories_list", "category", "genres", "subjects"] {
        match b.get(key) {
            Some(serde_json::Value::String(s)) => push_one(s),
            Some(serde_json::Value::Array(arr)) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        push_one(s);
                    } else if let Some(name) = item.get("name").or_else(|| item.get("title")).and_then(|v| v.as_str()) {
                        push_one(name);
                    }
                }
            }
            Some(serde_json::Value::Object(map)) => {
                if let Some(name) = map.get("name").or_else(|| map.get("title")).and_then(|v| v.as_str()) {
                    push_one(name);
                }
            }
            _ => {}
        }
    }
    out.truncate(8);
    out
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
    let ident_raw = {
        let ident = json_string(&b["identifier"]);
        if !ident.is_empty() { ident } else { json_string(&b["isbn"]) }
    };
    let (mut isbn13, mut isbn10, asin) = parse_identifiers(&ident_raw);
    let explicit_13 = json_string(&b["isbn13"]);
    if !explicit_13.is_empty() && isbn13.is_empty() {
        isbn13 = explicit_13;
    }
    let explicit_10 = json_string(&b["isbn10"]);
    if !explicit_10.is_empty() && isbn10.is_empty() {
        isbn10 = explicit_10;
    }
    let isbn = if !isbn13.is_empty() {
        isbn13.clone()
    } else if !isbn10.is_empty() {
        isbn10.clone()
    } else {
        ident_raw
    };
    let description = first_json_str(b, &["description", "synopsis", "annotation", "summary"]);
    let interest_raw = json_string(&b["interestScore"]);
    let quality_raw = json_string(&b["qualityScore"]);
    let interest_score = if valid_score(&interest_raw) { interest_raw } else { String::new() };
    let quality_score = if valid_score(&quality_raw) { quality_raw } else { String::new() };
    let volume_raw = json_string(&b["volume"]);
    let volume = if volume_raw == "0" { String::new() } else { volume_raw };
    Some(BookItem {
        id,
        hash,
        title,
        subtitle: json_string(&b["subtitle"]),
        author: json_string(&b["author"]),
        extension: json_string(&b["extension"]).to_lowercase(),
        filesize: json_string(&b["filesizeString"]),
        year,
        published_date: String::new(),
        language: json_string(&b["language"]),
        cover: usable_cover_url(&json_string(&b["cover"])),
        description,
        publisher: json_string(&b["publisher"]),
        pages,
        series: json_string(&b["series"]),
        edition: json_string(&b["edition"]),
        volume,
        categories: parse_categories(b),
        isbn,
        isbn10,
        isbn13,
        asin,
        rating: format_rating(b),
        rating_value: String::new(),
        rating_count: 0,
        interest_score,
        quality_score,
        href: json_string(&b["href"]),
        md5: json_string(&b["md5"]),
    })
}

pub fn parse_books(val: &serde_json::Value) -> Vec<BookItem> {
    let arr = val.get("books").or_else(|| val.get("list")).or_else(|| val.get("results")).and_then(|v| v.as_array());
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
        (ko_home.join("plugins/zlibrary.koplugin/zlibrary_credentials.lua"), false),
        (ko_home.join("settings/zlibrary.lua"), false),
        (ko_home.join("settings/zlibrary.json"), false),
        (ko_home.join("settings/zlibrary_settings.lua"), false),
        (ko_home.join("settings/zlibrary_config.json"), false),
        (ko_home.join("plugins/zlibrary.koplugin/config.json"), false),
        (ko_home.join("plugins/zlibrary.koplugin/settings.lua"), false),
        (ko_home.join("settings.reader.lua"), true),
    ];
    for (path, global_file) in candidates {
        let Ok(raw) = std::fs::read_to_string(&path) else { continue };
        if let Some(cfg) = parse_imported_credentials(&raw, global_file) {
            return Some(cfg);
        }
    }
    None
}

fn parse_imported_credentials(raw: &str, global_file: bool) -> Option<ZLibConfig> {
    // JSON first (dedicated files only; settings.reader.lua is Lua).
    if !global_file && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        let obj = val.get("zlibrary").unwrap_or(&val);
        let uid = first_json_str(obj, &["zlib_user_id", "userId", "remix_userid", "userid", "user_id"]);
        let key = first_json_str(obj, &["zlib_user_key", "userKey", "remix_userkey", "userkey", "user_key"]);
        let email = first_json_str(obj, &["zlibrary_username", "email", "zlibrary_email"]);
        let password = first_json_str(obj, &["zlibrary_password", "password"]);
        if (!uid.is_empty() && !key.is_empty()) || (!email.is_empty() && !password.is_empty()) {
            let domain =
                first_json_str(obj, &["zlibrary_base_url", "baseUrl", "base_url", "domain", "endpoint", "mirror"]);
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
    struct LuaKeys {
        uid: &'static [&'static str],
        key: &'static [&'static str],
        email: &'static [&'static str],
        pass: &'static [&'static str],
        domain: &'static [&'static str],
    }
    let keys = if global_file {
        LuaKeys {
            uid: &["zlib_user_id", "remix_userid", "zlibrary_userid"],
            key: &["zlib_user_key", "remix_userkey", "zlibrary_userkey"],
            email: &["zlibrary_username", "zlibrary_email"],
            pass: &["zlibrary_password"],
            domain: &["zlibrary_base_url", "zlibrary_url", "zlibrary_domain"],
        }
    } else {
        LuaKeys {
            uid: &["zlib_user_id", "userId", "remix_userid", "userid", "user_id"],
            key: &["zlib_user_key", "userKey", "remix_userkey", "userkey", "user_key"],
            email: &["zlibrary_username", "email", "zlibrary_email"],
            pass: &["zlibrary_password", "password"],
            domain: &["zlibrary_base_url", "baseUrl", "base_url", "domain", "endpoint", "mirror", "zlibrary_url"],
        }
    };
    let uid = extract_lua_field(&uncommented, keys.uid);
    let key = extract_lua_field(&uncommented, keys.key);
    let email = extract_lua_field(&uncommented, keys.email);
    let password = extract_lua_field(&uncommented, keys.pass);
    if (!uid.is_empty() && !key.is_empty()) || (!email.is_empty() && !password.is_empty()) {
        let domain = extract_lua_field(&uncommented, keys.domain);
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
        let quote = first as char;
        let mut out = String::new();
        let mut escaped = false;
        for ch in s[1..].chars() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == quote {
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
            false,
        )
        .unwrap();
        assert_eq!(json_cfg.remix_userid, "777");
        assert_eq!(json_cfg.remix_userkey, "tok");

        // Official ZlibraryKO/zlibrary.koplugin keys + commented template lines
        let ko_cfg = parse_imported_credentials(
            "-- [\"zlib_user_id\"] = \"ignored\"\nreturn {\n  [\"zlib_user_id\"] = \"55511\",\n  [\"zlib_user_key\"] = \"livekey\",\n  [\"zlibrary_base_url\"] = \"https://1lib.sk\",\n  [\"zlibrary_username\"] = \"reader@example.com\",\n}\n",
            false,
        )
        .unwrap();
        assert_eq!(ko_cfg.remix_userid, "55511");
        assert_eq!(ko_cfg.remix_userkey, "livekey");
        assert_eq!(ko_cfg.base_url, "https://1lib.sk");
        assert_eq!(ko_cfg.email, "reader@example.com");

        // Global settings.reader.lua must NOT steal unrelated plugin email/password keys!
        let unrelated = parse_imported_credentials(
            "return {\n  [\"email\"] = \"other@plugin.test\",\n  [\"password\"] = \"secret\",\n}\n",
            true,
        );
        assert!(unrelated.is_none());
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

    #[test]
    fn enriches_sparse_zlib_book_with_store_metadata_and_identifiers() {
        assert_eq!(
            parse_identifiers("978-0441172719, 0441172717, B00B7NPRY8"),
            ("9780441172719".into(), "0441172717".into(), "B00B7NPRY8".into())
        );
        // Non-ASCII 10-byte identifier must never panic when slicing.
        assert_eq!(parse_identifiers("日本語1"), (String::new(), String::new(), String::new()));

        let sparse = BookItem {
            id: "101".into(),
            hash: "abc".into(),
            title: "Dune".into(),
            author: "Frank Herbert".into(),
            extension: "epub".into(),
            filesize: "1.4 MB".into(),
            ..BookItem::default()
        };
        let gb_json: serde_json::Value = serde_json::from_str(
            r#"{
                "items": [{
                    "volumeInfo": {
                        "title": "Dune",
                        "subtitle": "Book One of the Dune Chronicles",
                        "authors": ["Frank Herbert"],
                        "publisher": "Ace Books",
                        "publishedDate": "1965-08-01",
                        "description": "Set on the desert planet Arrakis, Dune is the story of the boy Paul Atreides, heir to a noble family tasked with ruling an inhospitable world.",
                        "pageCount": 688,
                        "categories": ["Fiction / Science Fiction / Space Opera"],
                        "averageRating": 4.5,
                        "ratingsCount": 3210,
                        "industryIdentifiers": [
                            {"type": "ISBN_13", "identifier": "9780441172719"},
                            {"type": "ISBN_10", "identifier": "0441172717"}
                        ],
                        "imageLinks": {"thumbnail": "http://books.google.com/cover.jpg&edge=curl"}
                    }
                }]
            }"#,
        )
        .unwrap();
        let gb = parse_google_books_enrichment(&gb_json, "Dune", "Frank Herbert").unwrap();
        let merged = sparse.merge_details(gb);
        assert_eq!(merged.subtitle, "Book One of the Dune Chronicles");
        assert!(merged.description.contains("Arrakis"));
        assert_eq!(merged.pages, "688");
        assert_eq!(merged.published_date, "1965-08-01");
        assert_eq!(merged.isbn13, "9780441172719");
        assert_eq!(merged.isbn10, "0441172717");
        assert_eq!(merged.rating_value, "4.5");
        assert_eq!(merged.rating_count, 3210);
        assert_eq!(merged.cover, "https://books.google.com/cover.jpg");

        let html = r#"<html><body><div id="bookDescriptionBox"><div>Nested intro.</div> A sweeping science fiction epic of desert politics.</div></body></html>"#;
        assert_eq!(
            extract_html_book_description(html).as_deref(),
            Some("<div>Nested intro.</div> A sweeping science fiction epic of desert politics.")
        );

        let meta_html = r#"<html><head><meta content="War &amp; Peace in the desert — an unforgettable saga." property="og:description"></head></html>"#;
        assert_eq!(
            extract_html_book_description(meta_html).as_deref(),
            Some("War & Peace in the desert — an unforgettable saga.")
        );
    }
}
