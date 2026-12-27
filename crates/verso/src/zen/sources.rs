//! Online book search over free, legal catalogues: Project Gutenberg (through
//! Gutendex) and the Internet Archive's items marked public domain or openly
//! licensed. The reader's own OPDS servers stay in Verso's Catalogs.
use crate::net::Client;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const REPLY_LIMIT: u64 = 8 * 1024 * 1024;
const BOOK_LIMIT: u64 = 256 * 1024 * 1024;

/// A download landed since the library last looked.
static ARRIVED: AtomicBool = AtomicBool::new(false);
pub fn take_arrived() -> bool {
    ARRIVED.swap(false, Ordering::AcqRel)
}
pub fn mark_arrived() {
    ARRIVED.store(true, Ordering::Release);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Gutenberg,
    Archive,
}
impl Source {
    pub const ALL: [Source; 2] = [Source::Gutenberg, Source::Archive];
    pub fn name(self) -> &'static str {
        match self {
            Source::Gutenberg => "Project Gutenberg",
            Source::Archive => "Internet Archive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub source: Source,
    pub title: String,
    pub author: String,
    /// The EPUB's address, or the Internet Archive item to look it up in.
    pub address: String,
}

fn get(url: &str, query: &[(&str, &str)]) -> Result<Vec<u8>> {
    Client::new(Duration::from_secs(15), Duration::from_secs(40), true)
        .get_query(url, query, REPLY_LIMIT)
        .map_err(|e| anyhow::anyhow!("{e}"))
}

pub fn search(source: Source, words: &str) -> Result<Vec<Found>> {
    match source {
        Source::Gutenberg => gutenberg(&get("https://gutendex.com/books/", &[("search", words)])?),
        Source::Archive => {
            // Quotes and operators would change what the query means.
            let words: String = words.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
            let query = format!(
                "(title:({words}) OR creator:({words})) AND mediatype:texts AND format:EPUB AND \
                 (possible-copyright-status:NOT_IN_COPYRIGHT OR licenseurl:*creativecommons*) AND \
                 NOT access-restricted-item:true"
            );
            let fields = "identifier,title,creator";
            archive(&get(
                "https://archive.org/advancedsearch.php",
                &[("q", &query), ("fl", fields), ("rows", "30"), ("output", "json")],
            )?)
        }
    }
}

fn gutenberg(bytes: &[u8]) -> Result<Vec<Found>> {
    #[derive(Deserialize)]
    struct Reply {
        results: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        title: String,
        #[serde(default)]
        authors: Vec<Author>,
        #[serde(default)]
        formats: std::collections::HashMap<String, String>,
    }
    #[derive(Deserialize)]
    struct Author {
        name: String,
    }
    let reply: Reply = serde_json::from_slice(bytes).context("Project Gutenberg's answer")?;
    let books = reply.results.into_iter().filter_map(|item| {
        Some(Found {
            source: Source::Gutenberg,
            address: item.formats.get("application/epub+zip")?.clone(),
            title: item.title,
            author: item.authors.into_iter().map(|a| a.name).collect::<Vec<_>>().join("; "),
        })
    });
    Ok(books.collect())
}

/// One value or a list of them, as the Archive writes its fields.
fn text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(list) => list.iter().map(text).collect::<Vec<_>>().join("; "),
        _ => String::new(),
    }
}
fn archive(bytes: &[u8]) -> Result<Vec<Found>> {
    let reply: serde_json::Value = serde_json::from_slice(bytes).context("the Internet Archive's answer")?;
    let docs = reply["response"]["docs"].as_array().context("the Internet Archive's answer")?;
    let found = docs.iter().map(|d| Found {
        source: Source::Archive,
        title: text(&d["title"]),
        author: text(&d["creator"]),
        address: text(&d["identifier"]),
    });
    Ok(found.filter(|f| !f.address.is_empty() && !f.title.is_empty()).collect())
}

/// The EPUB among an Internet Archive item's files.
fn archive_file(bytes: &[u8]) -> Option<String> {
    let reply: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let names = reply["result"].as_array()?.iter().filter_map(|f| f["name"].as_str());
    names.filter(|n| n.ends_with(".epub") && !n.contains("_lcp")).min_by_key(|n| n.len()).map(str::to_owned)
}

/// Where downloads go: `Books` on the device's storage, or the first library
/// folder where there is no storage (the simulator).
pub fn folder(store: &crate::store::Store) -> PathBuf {
    match crate::store::storage_root() {
        Some(root) => root.join("Books"),
        None => store.library_folders().into_iter().next().unwrap_or_else(std::env::temp_dir),
    }
}

pub fn safe_file_name(title: &str, author: &str, ext: &str) -> String {
    let raw = if author.is_empty() { title.to_owned() } else { format!("{title} - {author}") };
    let clean: String =
        raw.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).take(110).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches('.').trim();
    let ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let ext = if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) { "epub" } else { ext.as_str() };
    format!("{}.{ext}", if clean.is_empty() { "Book" } else { clean })
}

fn file_name(found: &Found) -> String {
    safe_file_name(&found.title, &found.author, "epub")
}

/// Downloads a book; it appears only once whole and readable.
pub fn download(found: &Found, dir: &Path) -> Result<PathBuf> {
    let url = match found.source {
        Source::Gutenberg => found.address.replacen("http://", "https://", 1),
        Source::Archive => {
            let id = &found.address;
            let file = archive_file(&get(&format!("https://archive.org/metadata/{id}/files"), &[])?)
                .context("this item has no EPUB to download")?;
            let file = percent_encoding::utf8_percent_encode(&file, percent_encoding::NON_ALPHANUMERIC).to_string();
            format!("https://archive.org/download/{id}/{file}")
        }
    };
    std::fs::create_dir_all(dir)?;
    let to = dir.join(file_name(found));
    ensure!(!to.exists(), "already on this device");
    let bytes = Client::new(Duration::from_secs(20), Duration::from_secs(600), true)
        .get(&url, BOOK_LIMIT)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    ensure!(bytes.starts_with(b"PK"), "the server didn't send an EPUB");
    crate::store::atomic_bytes(&to, &bytes)?;
    ARRIVED.store(true, Ordering::Release);
    Ok(to)
}

/// Registers a newly downloaded or imported book file into Verso's library
/// index immediately (when the library worker is running) and returns a `Book`
/// ready to open in the reader.
pub fn register_in_library(
    store: &crate::store::Store,
    path: &Path,
    fallback_title: &str,
    fallback_author: &str,
) -> Option<crate::library::Book> {
    use crate::library::{format::BookFormat, intake};
    let format = BookFormat::from_path(path)?;
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = intake::Hasher::new();
    hasher.update(&bytes);
    let fingerprint = hasher.finish();
    let mut metadata = intake::read_book_metadata(path, format).unwrap_or_default();
    if metadata.title.trim().is_empty() && !fallback_title.trim().is_empty() {
        metadata.title = fallback_title.trim().to_owned();
    }
    if metadata.authors.trim().is_empty() && !fallback_author.trim().is_empty() {
        metadata.authors = fallback_author.trim().to_owned();
    }
    let mut book = intake::library_book(path, metadata, fingerprint).ok()?;
    match intake::add_book(store, book.clone()) {
        Ok(indexed) if !indexed.id.is_empty() => Some(indexed),
        _ => {
            if book.id.is_empty() {
                book.id = book.legacy_id.clone();
                book.annotation_id = book.legacy_id.clone();
            }
            Some(book)
        }
    }
}

/// Finds an already-imported/downloaded file in the library index by path,
/// indexing it on the fly if it is already on disk in `Books/`.
pub fn find_in_library(
    store: &crate::store::Store,
    path: &Path,
    fallback_title: &str,
    fallback_author: &str,
) -> Option<crate::library::Book> {
    let normalized = crate::library::collections::normalize(path);
    if let Some(found) = store.library().books.into_iter().find(|b| b.available && b.path == normalized) {
        return Some(found);
    }
    if path.is_file() {
        return register_in_library(store, path, fallback_title, fallback_author);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_catalogues() {
        let g = gutenberg(br#"{"results":[{"title":"Emma","authors":[{"name":"Austen, Jane"}],"formats":{"application/epub+zip":"https://x/1.epub"}},{"title":"No file","formats":{}}]}"#).unwrap();
        assert_eq!((g.len(), g[0].author.as_str()), (1, "Austen, Jane"));
        let a = archive(br#"{"response":{"docs":[{"identifier":"emma00","title":["Emma"],"creator":"Jane"},{"title":"x"}]}}"#).unwrap();
        assert_eq!((a.len(), a[0].title.as_str()), (1, "Emma"));
        let files = br#"{"result":[{"name":"emma00_lcp.epub"},{"name":"emma00.epub"},{"name":"a.pdf"}]}"#;
        assert_eq!(archive_file(files).as_deref(), Some("emma00.epub"));
    }
    #[test]
    fn names_are_safe_on_the_kindle() {
        let f = |t: &str| file_name(&Found { source: Source::Archive, title: t.into(), author: String::new(), address: String::new() });
        assert_eq!(f("Who? What: a/b"), "Who What a b.epub");
        assert_eq!(f("..."), "Book.epub");
    }
}
