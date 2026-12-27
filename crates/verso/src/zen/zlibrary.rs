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

/// Curated Z-Library EAPI domains tried during auto-discovery.
pub const DEFAULT_DOMAINS: [&str; 5] = [
    "https://z-library.sk",
    "https://z-lib.gd",
    "https://z-library.ec",
    "https://1lib.sk",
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
            language: String::new(),
            format: "epub".to_owned(),
        }
    }
}

impl ZLibConfig {
    pub fn has_auth(&self) -> bool {
        !self.remix_userid.trim().is_empty() && !self.remix_userkey.trim().is_empty()
    }

    pub fn normalized_base(&self) -> String {
        normalize_base_url(&self.base_url)
    }

    fn path(store: &Store) -> PathBuf {
        store.root().join(CONFIG_FILE)
    }

    /// Loads saved config; if unauthenticated, performs a read-only import from
    /// `zenverso/data/koreader/` when KOReader Z-Library credentials exist.
    pub fn load(store: &Store) -> Self {
        let path = Self::path(store);
        let mut cfg: Self =
            std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if !cfg.has_auth()
            && let Some(imported) = import_from_koreader(&host::home(store))
        {
            if !imported.remix_userid.is_empty() {
                cfg.remix_userid = imported.remix_userid;
            }
            if !imported.remix_userkey.is_empty() {
                cfg.remix_userkey = imported.remix_userkey;
            }
            if !imported.base_url.is_empty() {
                cfg.base_url = imported.base_url;
            }
            if !imported.email.is_empty() {
                cfg.email = imported.email;
            }
            let _ = cfg.save(store);
        }
        cfg
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::store::atomic_bytes(&Self::path(store), &bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookItem {
    pub id: String,
    pub hash: String,
    pub title: String,
    pub author: String,
    pub extension: String,
    pub filesize: String,
    pub year: String,
    pub language: String,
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
    Client::named("ZLibrary/1.11.4 (Android)", Duration::from_secs(15), Duration::from_secs(40), true)
}

fn auth_headers(cfg: &ZLibConfig) -> Vec<(String, String)> {
    let mut headers = vec![
        ("source".to_owned(), if cfg.source_header.is_empty() { "android".to_owned() } else { cfg.source_header.clone() }),
        ("Accept".to_owned(), "application/json".to_owned()),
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

fn get_json(cfg: &ZLibConfig, path: &str) -> Result<serde_json::Value> {
    let base = cfg.normalized_base();
    let url = format!("{base}{path}");
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let ans = api_client().get_answer(&url, &refs, REPLY_LIMIT).map_err(|e| anyhow!("{e}"))?;
    parse_eapi_json(&ans.body, ans.status)
}

fn post_form_json(cfg: &ZLibConfig, path: &str, form: &[(&str, &str)]) -> Result<serde_json::Value> {
    let base = cfg.normalized_base();
    let url = format!("{base}{path}");
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let ans = api_client().post_form_answer(&url, &refs, form, REPLY_LIMIT).map_err(|e| anyhow!("{e}"))?;
    parse_eapi_json(&ans.body, ans.status)
}

fn parse_eapi_json(body: &[u8], status: u16) -> Result<serde_json::Value> {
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
        bail!("Z-Library: {msg}");
    }
    if status >= 400 {
        bail!("Z-Library returned HTTP {status}");
    }
    Ok(value)
}

/// Auto-discovers a reachable Z-Library EAPI domain using `/eapi/info/domains`
/// and the fallback mirror list.
pub fn discover_domain(cfg: &ZLibConfig) -> Result<String> {
    let mut candidates = Vec::new();
    let current = cfg.normalized_base();
    candidates.push(current);
    for d in DEFAULT_DOMAINS {
        if !candidates.iter().any(|c| c == d) {
            candidates.push(d.to_owned());
        }
    }
    let headers = auth_headers(cfg);
    let refs = header_refs(&headers);
    let client = api_client();
    for base in candidates {
        let url = format!("{base}/eapi/info/domains");
        if let Ok(ans) = client.get_answer(&url, &refs, REPLY_LIMIT)
            && ans.status < 400
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&ans.body)
        {
            if let Some(domain) = val
                .get("domains")
                .and_then(|d| d.as_array())
                .and_then(|arr| arr.iter().find_map(|item| item.get("domain").and_then(|s| s.as_str()).or_else(|| item.as_str())))
            {
                return Ok(normalize_base_url(domain));
            }
            return Ok(base);
        }
    }
    bail!("could not reach any Z-Library domain; set a custom base URL in Z-Library Account")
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
    updated.remix_userid = userid;
    updated.remix_userkey = userkey;
    if let Some(domain) = val.get("domain").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        updated.base_url = normalize_base_url(domain);
    }
    Ok(updated)
}

pub fn search(cfg: &ZLibConfig, query: &str, page: u32) -> Result<Vec<BookItem>> {
    ensure!(!query.trim().is_empty(), "enter a search term");
    let page_str = page.max(1).to_string();
    let mut form: Vec<(&str, &str)> =
        vec![("message", query.trim()), ("limit", "25"), ("page", &page_str), ("order", "bestmatch")];
    if !cfg.language.is_empty() {
        form.push(("languages[]", &cfg.language));
    }
    if !cfg.format.is_empty() {
        form.push(("extensions[]", &cfg.format));
    }
    let val = post_form_json(cfg, "/eapi/book/search", &form)?;
    Ok(parse_books(&val))
}

pub fn most_popular(cfg: &ZLibConfig) -> Result<Vec<BookItem>> {
    let val = get_json(cfg, "/eapi/book/most-popular")?;
    Ok(parse_books(&val))
}

pub fn recommended(cfg: &ZLibConfig) -> Result<Vec<BookItem>> {
    ensure!(cfg.has_auth(), "sign in to Z-Library to view recommendations");
    let val = get_json(cfg, "/eapi/user/book/recommended")?;
    Ok(parse_books(&val))
}

pub fn favorites(cfg: &ZLibConfig, page: u32) -> Result<Vec<BookItem>> {
    ensure!(cfg.has_auth(), "sign in to Z-Library to view saved books");
    let path = format!("/eapi/user/book/saved?page={}&limit=25", page.max(1));
    let val = get_json(cfg, &path)?;
    Ok(parse_books(&val))
}

pub fn booklists(cfg: &ZLibConfig) -> Result<Vec<Booklist>> {
    ensure!(cfg.has_auth(), "sign in to Z-Library to view booklists");
    let val = get_json(cfg, "/eapi/user/booklist?limit=30")?;
    Ok(parse_booklists(&val))
}

pub fn booklist_books(cfg: &ZLibConfig, list: &Booklist) -> Result<Vec<BookItem>> {
    ensure!(cfg.has_auth(), "sign in to Z-Library to view booklists");
    let path = format!("/eapi/booklist/{}/{}/get-books?limit=30", list.id, list.hash);
    let val = get_json(cfg, &path)?;
    Ok(parse_books(&val))
}

/// Resolves the download link via `/eapi/book/{id}/{hash}/file`, downloads the
/// file, and writes it atomically into `dir`.
pub fn download(cfg: &ZLibConfig, book: &BookItem, dir: &Path) -> Result<PathBuf> {
    ensure!(cfg.has_auth(), "sign in to Z-Library before downloading");
    let path = format!("/eapi/book/{}/{}/file", book.id, book.hash);
    let val = get_json(cfg, &path)?;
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

pub fn parse_books(val: &serde_json::Value) -> Vec<BookItem> {
    let arr = val
        .get("books")
        .or_else(|| val.get("list"))
        .or_else(|| val.get("results"))
        .and_then(|v| v.as_array());
    let Some(arr) = arr else { return Vec::new() };
    arr.iter()
        .filter_map(|b| {
            let id = json_string(&b["id"]);
            let hash = json_string(&b["hash"]);
            let title = json_string(&b["title"]);
            if id.is_empty() || title.is_empty() {
                return None;
            }
            Some(BookItem {
                id,
                hash,
                title,
                author: json_string(&b["author"]),
                extension: json_string(&b["extension"]).to_lowercase(),
                filesize: json_string(&b["filesizeString"]),
                year: json_string(&b["year"]),
                language: json_string(&b["language"]),
            })
        })
        .collect()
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

/// Read-only import of Z-Library credentials from `zenverso/data/koreader/`
/// (supports JSON and Lua table config files written by KOReader Z-Library plugins).
pub fn import_from_koreader(ko_home: &Path) -> Option<ZLibConfig> {
    let candidates = [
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
        let uid = first_json_str(obj, &["remix_userid", "userid", "user_id"]);
        let key = first_json_str(obj, &["remix_userkey", "userkey", "user_key"]);
        if !uid.is_empty() && !key.is_empty() {
            return Some(ZLibConfig {
                base_url: normalize_base_url(&first_json_str(obj, &["base_url", "domain", "endpoint", "mirror"])),
                remix_userid: uid,
                remix_userkey: key,
                email: first_json_str(obj, &["email"]),
                ..ZLibConfig::default()
            });
        }
    }
    // Lua table fallback (`["remix_userid"] = "123"`, `remix_userid = "123"`, etc.)
    let uid = extract_lua_field(raw, &["remix_userid", "userid", "user_id"]);
    let key = extract_lua_field(raw, &["remix_userkey", "userkey", "user_key"]);
    if !uid.is_empty() && !key.is_empty() {
        let domain = extract_lua_field(raw, &["base_url", "domain", "endpoint", "mirror", "zlibrary_url"]);
        let email = extract_lua_field(raw, &["email", "zlibrary_email"]);
        return Some(ZLibConfig {
            base_url: if domain.is_empty() { DEFAULT_DOMAINS[0].to_owned() } else { normalize_base_url(&domain) },
            remix_userid: uid,
            remix_userkey: key,
            email,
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
    }

    #[test]
    fn surfaces_eapi_error_messages() {
        let err = parse_eapi_json(br#"{"success":0,"error":"Daily limit reached"}"#, 200).unwrap_err();
        assert!(err.to_string().contains("Daily limit reached"));
    }
}
