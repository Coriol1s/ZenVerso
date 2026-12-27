//! One-tap backup of settings, layout, highlights and reading progress to a
//! zip in `zenverso-backups`, and putting one back. A restore (like an
//! import) is unpacked beside the data and swapped in at the next start,
//! before anything has read the old files.
use crate::store::Store;
use anyhow::{Context, Result, ensure};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Folders rebuilt from the books, or too large and replaceable.
const LEFT_OUT: [&str; 9] =
    ["covers", "home-covers", "dictionary-cache", "cre", "screenshots", "cache", "dictionaries", "hunspell", PENDING];
/// What waits for the next start.
const PENDING: &str = "pending-import";

pub fn folder(store: &Store) -> PathBuf {
    crate::store::storage_root().unwrap_or_else(|| store.root()).join("zenverso-backups")
}

/// Every file to keep below `root`, by its path inside it.
pub fn files(root: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && !(dir == root && LEFT_OUT.contains(&name.as_str())) {
                walk(root, &path, out);
            } else if kind.is_file() && !name.ends_with(".log") && !name.contains(".tmp") {
                out.extend(path.strip_prefix(root).map(Path::to_owned));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

pub fn save(store: &Store, name: &str) -> Result<PathBuf> {
    let dir = folder(store);
    std::fs::create_dir_all(&dir)?;
    let (to, part) = (dir.join(format!("{name}.zip")), dir.join(format!(".{name}.part")));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&part)?);
    let root = store.root();
    for file in files(&root) {
        zip.start_file(file.to_string_lossy(), zip::write::SimpleFileOptions::default())?;
        std::io::copy(&mut std::fs::File::open(root.join(&file))?, &mut zip)?;
    }
    let mut file = zip.finish()?;
    file.flush()?;
    file.sync_all()?;
    std::fs::rename(&part, &to)?;
    Ok(to)
}

pub fn list(store: &Store) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder(store))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "zip"))
        .collect();
    found.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    found
}

/// A clean folder for files that replace the data's at the next start.
pub fn staging(store: &Store) -> Result<PathBuf> {
    let dir = store.root().join(format!("{PENDING}.new"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
/// Marks a filled `staging` folder complete.
pub fn commit(store: &Store, staging: &Path) -> Result<()> {
    let to = store.root().join(PENDING);
    let _ = std::fs::remove_dir_all(&to);
    Ok(std::fs::rename(staging, to)?)
}

pub fn restore(store: &Store, zip: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip)?).context("not a backup")?;
    ensure!(zip.index_for_name("zen.json").is_some() || zip.index_for_name("settings.json").is_some(), "not a backup");
    let dir = staging(store)?;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        let Some(name) = file.enclosed_name().filter(|_| !file.is_dir()) else { continue };
        let to = dir.join(name);
        std::fs::create_dir_all(to.parent().unwrap_or(&dir))?;
        std::io::copy(&mut file, &mut std::fs::File::create(&to)?)?;
    }
    commit(store, &dir)
}

/// Moves a waiting restore or import into place. Called before the store
/// loads. A file moves whole, and one stopped halfway goes on next time.
pub fn apply_pending(root: &Path) {
    let from = root.join(PENDING);
    if !from.is_dir() {
        return;
    }
    let mut failed = 0;
    let mut stack = vec![from.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(inside) = path.strip_prefix(&from) else { continue };
            let to = root.join(inside);
            let moved = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::rename(&path, &to));
            if let Err(e) = moved {
                failed += 1;
                log::warn!("restoring {}: {e}", inside.display());
            }
        }
    }
    log::info!("restored a saved setup, {failed} files failed");
    if failed == 0 {
        let _ = std::fs::remove_dir_all(&from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_comes_back_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("data"));
        let root = store.root();
        for (file, text) in [("zen.json", "{}"), ("books/a.json", "1"), ("covers/x.png", "no")] {
            std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            std::fs::write(root.join(file), text).unwrap();
        }
        assert_eq!(files(&root), [PathBuf::from("books/a.json"), PathBuf::from("zen.json")]);
        let zip = save(&store, "test").unwrap();
        std::fs::write(root.join("books/a.json"), "2").unwrap();
        restore(&store, &zip).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("books/a.json")).unwrap(), "2", "not before the restart");
        apply_pending(&root);
        assert_eq!(std::fs::read_to_string(root.join("books/a.json")).unwrap(), "1");
        assert!(!root.join(PENDING).exists());
        let _ = std::fs::remove_file(zip);
    }
}
