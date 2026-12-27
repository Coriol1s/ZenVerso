//! The reader's collections, Favorites among them: `zen-collections.json`,
//! first filled from KOReader's `collection.lua` by the import.
use crate::annotations::lua::{self, Value};
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FAVORITES: &str = "Favorites";
pub const TO_READ: &str = "To read";
/// Always there, in this order.
pub const FIXED: [&str; 2] = [FAVORITES, TO_READ];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    pub books: Vec<PathBuf>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelves(pub Vec<Collection>);

impl Shelves {
    fn path(root: &Path) -> PathBuf {
        root.join("zen-collections.json")
    }
    pub fn load(store: &Store) -> Self {
        let read = std::fs::read(Self::path(&store.root())).ok();
        let mut shelves: Self = read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for (at, name) in FIXED.into_iter().enumerate() {
            if !shelves.0.iter().any(|c| c.name == name) {
                shelves.0.insert(at.min(shelves.0.len()), Collection { name: name.into(), books: Vec::new() });
            }
        }
        shelves
    }
    pub fn save(&self, root: &Path) {
        let bytes = serde_json::to_vec_pretty(self).expect("plain data");
        if let Err(e) = crate::store::atomic_bytes(&Self::path(root), &bytes) {
            log::warn!("saving the collections: {e:#}");
        }
    }
    pub fn has(&self, name: &str, book: &Path) -> bool {
        self.0.iter().any(|c| c.name == name && c.books.iter().any(|b| b == book))
    }
    /// Puts `book` in collection `name`, or takes it out.
    pub fn toggle(&mut self, name: &str, book: &Path) {
        let Some(c) = self.0.iter_mut().find(|c| c.name == name) else { return };
        match c.books.iter().position(|b| b == book) {
            Some(i) => drop(c.books.remove(i)),
            None => c.books.push(book.to_owned()),
        }
    }
    /// KOReader's: each collection a list of `{ file, order }`.
    pub fn from_koreader(file: &Path) -> Option<Self> {
        let Value::Table(all) = lua::parse(&std::fs::read(file).ok()?).ok()? else { return None };
        let mut shelves = Self::default();
        for (name, books) in &all {
            let Value::Table(books) = books else { continue };
            let mut listed: Vec<(u32, PathBuf)> = books
                .iter()
                .filter_map(|(at, book)| {
                    let Value::Table(book) = book else { return None };
                    let order = match book.get("order") {
                        Some(Value::Scalar(n)) => n.parse().ok(),
                        _ => at.parse().ok(),
                    };
                    Some((order.unwrap_or(0), device_path(book.get("file")?.string()?)))
                })
                .collect();
            listed.sort();
            let name = match name.to_lowercase().as_str() {
                "favorites" => FAVORITES,
                "to be read" | "tbr" | "to read" => TO_READ,
                _ => name,
            };
            shelves.0.push(Collection { name: name.into(), books: listed.into_iter().map(|(_, b)| b).collect() });
        }
        shelves.0.sort_by_key(|c| (c.name != FAVORITES, c.name != TO_READ, c.name.to_lowercase()));
        Some(shelves)
    }
}
/// KOReader also names the storage by its unwrapped mount.
pub(super) fn device_path(path: &str) -> PathBuf {
    path.strip_prefix("/mnt/base-us/").map_or_else(|| path.into(), |rest| Path::new("/mnt/us").join(rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_koreaders_collections() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("collection.lua");
        let source = r#"return { ["favorites"] = { [1] = { ["file"] = "/mnt/base-us/b.epub", ["order"] = 2 },
            [2] = { ["file"] = "/mnt/us/a.epub", ["order"] = 1 } }, ["Sci-fi"] = {} }"#;
        std::fs::write(&file, source).unwrap();
        let mut shelves = Shelves::from_koreader(&file).unwrap();
        assert_eq!(shelves.0[0].books, [Path::new("/mnt/us/a.epub"), Path::new("/mnt/us/b.epub")]);
        assert_eq!(shelves.0[1].name, "Sci-fi");
        shelves.toggle(FAVORITES, Path::new("/mnt/us/a.epub"));
        assert!(!shelves.has(FAVORITES, Path::new("/mnt/us/a.epub")));
    }
}
