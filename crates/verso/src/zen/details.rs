//! Book details the reader corrected, kept in `zen-details.json` over what
//! the files say: the files themselves are never changed. Also looks details
//! up at Open Library and Google Books.
use crate::library::{Creator, Metadata};
use crate::net::Client;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::Duration;

/// What replaces the file's own details; empty fields leave them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edit {
    pub title: String,
    pub authors: String,
    pub series: String,
    pub series_index: String,
    /// Genres, separated by commas.
    pub genres: String,
    pub language: String,
}
impl Edit {
    pub fn of(m: &Metadata) -> Self {
        Self {
            title: m.title.clone(),
            authors: m.authors.clone(),
            series: m.series.clone(),
            series_index: m.series_index.clone(),
            genres: m.subjects.join(", "),
            language: m.language.clone(),
        }
    }
    pub fn apply(&self, m: &mut Metadata) {
        let set = |to: &mut String, from: &str| {
            if !from.trim().is_empty() && to != from {
                from.trim().clone_into(to);
                true
            } else {
                false
            }
        };
        if set(&mut m.title, &self.title) {
            m.title_sort.clear();
        }
        if set(&mut m.authors, &self.authors) {
            m.author_sort.clear();
            let names = m.authors.split([';', '&']).flat_map(|p| p.split(" and "));
            m.creators = names.map(|n| Creator { name: n.trim().into(), ..Creator::default() }).filter(|c| !c.name.is_empty()).collect();
        }
        set(&mut m.series, &self.series);
        set(&mut m.series_index, &self.series_index);
        set(&mut m.language, &self.language);
        if !self.genres.trim().is_empty() {
            m.subjects = self.genres.split(',').map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).collect();
        }
    }
}

type Edits = BTreeMap<PathBuf, Edit>;
static EDITS: RwLock<Edits> = RwLock::new(Edits::new());
/// Saved since Books last looked.
static SAVED: RwLock<Vec<(PathBuf, Edit)>> = RwLock::new(Vec::new());

fn file(store: &Store) -> PathBuf {
    store.root().join("zen-details.json")
}
/// Once, before the library is read.
pub fn load(store: &Store) {
    let read = std::fs::read(file(store)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    *EDITS.write().unwrap_or_else(|e| e.into_inner()) = read.unwrap_or_default();
}
pub fn save(store: &Store, path: &Path, edit: Edit) {
    let mut edits = EDITS.write().unwrap_or_else(|e| e.into_inner());
    edits.insert(path.to_owned(), edit.clone());
    let bytes = serde_json::to_vec_pretty(&*edits).expect("plain data");
    if let Err(e) = crate::store::atomic_bytes(&file(store), &bytes) {
        log::warn!("saving book details: {e:#}");
    }
    SAVED.write().unwrap_or_else(|e| e.into_inner()).push((path.to_owned(), edit));
}
pub fn take_saved() -> Vec<(PathBuf, Edit)> {
    std::mem::take(&mut *SAVED.write().unwrap_or_else(|e| e.into_inner()))
}
/// Puts the reader's corrections over details just read from `path`.
pub fn correct(path: &Path, m: &mut Metadata) {
    if let Some(edit) = EDITS.read().unwrap_or_else(|e| e.into_inner()).get(path) {
        edit.apply(m);
    }
}

fn get(url: &str, query: &[(&str, &str)]) -> Result<Vec<u8>> {
    Client::new(Duration::from_secs(15), Duration::from_secs(30), true)
        .get_query(url, query, 4 * 1024 * 1024)
        .map_err(|e| anyhow::anyhow!("{e}"))
}
/// What both services have for `words`; fails only when neither answers.
pub fn look_up(words: &str) -> Result<Vec<Edit>> {
    let fields = "title,author_name,series_name,series_position,subject";
    let google = get("https://www.googleapis.com/books/v1/volumes", &[("q", words), ("maxResults", "12")]);
    let open = get("https://openlibrary.org/search.json", &[("q", words), ("limit", "12"), ("fields", fields)]);
    let mut found = Vec::new();
    let mut error = None;
    for (reply, read) in [(open, open_library as fn(&serde_json::Value) -> Vec<Edit>), (google, google_books)] {
        match reply.and_then(|b| Ok(serde_json::from_slice(&b)?)) {
            Ok(value) => found.extend(read(&value)),
            Err(e) => error = Some(e),
        }
    }
    match error {
        Some(e) if found.is_empty() => Err(e),
        _ => Ok(found),
    }
}
fn words(value: &serde_json::Value, between: &str, most: usize) -> String {
    let list = value.as_array().into_iter().flatten().filter_map(|v| v.as_str());
    list.take(most).collect::<Vec<_>>().join(between)
}
fn open_library(reply: &serde_json::Value) -> Vec<Edit> {
    let docs = reply["docs"].as_array().into_iter().flatten();
    docs.filter_map(|d| {
        Some(Edit {
            title: d["title"].as_str()?.into(),
            authors: words(&d["author_name"], "; ", 4),
            series: words(&d["series_name"], "", 1),
            series_index: words(&d["series_position"], "", 1),
            genres: words(&d["subject"], ", ", 5),
            language: String::new(),
        })
    })
    .collect()
}
fn google_books(reply: &serde_json::Value) -> Vec<Edit> {
    let items = reply["items"].as_array().into_iter().flatten();
    items
        .filter_map(|i| {
            let v = &i["volumeInfo"];
            Some(Edit {
                title: v["title"].as_str()?.into(),
                authors: words(&v["authors"], "; ", 4),
                genres: words(&v["categories"], ", ", 5),
                language: v["language"].as_str().unwrap_or_default().into(),
                ..Edit::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_replaces_only_what_it_holds() {
        let mut m = Metadata { title: "old".into(), title_sort: "x".into(), series: "Kept".into(), ..Metadata::default() };
        Edit { title: "New".into(), authors: "A One; B Two".into(), ..Edit::default() }.apply(&mut m);
        assert_eq!((m.title.as_str(), m.title_sort.as_str(), m.series.as_str()), ("New", "", "Kept"));
        assert_eq!(m.creators.len(), 2);
    }
    #[test]
    fn reads_both_services() {
        let o = serde_json::json!({"docs":[{"title":"Emma","author_name":["Jane Austen"],"subject":["Fiction","Love"]}]});
        let g = serde_json::json!({"items":[{"volumeInfo":{"title":"Emma","authors":["Jane Austen"],"language":"en"}}]});
        assert_eq!(open_library(&o)[0].genres, "Fiction, Love");
        assert_eq!((google_books(&g)[0].authors.as_str(), google_books(&g)[0].language.as_str()), ("Jane Austen", "en"));
    }
}
