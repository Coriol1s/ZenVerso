//! Word Review: per-book and global vocabulary storage, weighted review
//! selection (`1 + ln(count)` excluding mastered words), and one-way import of
//! KOReader FloatDict's `<book>.sdr/wordreview_history.lua` sidecars.
//!
//! Stored atomically in `zenverso/data/word-review.json`.
use crate::store::{Store, atomic_bytes};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Maximum surrounding context characters kept with a saved word.
pub const CONTEXT_MAX_CHARS: usize = 300;

/// One saved vocabulary entry, scoped to the book it was encountered in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordEntry {
    /// Normalized lookup key (trimmed, punctuation-stripped, lowercased).
    pub key: String,
    /// Display form as saved/resolved.
    pub word: String,
    /// How many times this word was saved/looked up in this book.
    pub count: u32,
    /// Unix timestamp of the most recent save/lookup.
    pub last_ts: u64,
    /// Optional surrounding sentence/passage snippet from the book.
    #[serde(default)]
    pub context: Option<String>,
    /// Book identifier (empty for non-book/global saves).
    #[serde(default)]
    pub book_id: String,
    #[serde(default)]
    pub book_title: String,
    #[serde(default)]
    pub book_author: String,
    #[serde(default)]
    pub mastered: bool,
}

impl WordEntry {
    /// Unique identifier across books (`book_id::key`).
    pub fn uid(&self) -> String {
        format!("{}::{}", self.book_id, self.key)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WordReviewStore {
    #[serde(default)]
    pub entries: Vec<WordEntry>,
}

/// Normalizes a word into its stable lookup key (UTF-8 safe).
pub fn normalize_key(word: &str) -> String {
    let trimmed = word
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'');
    trimmed.to_lowercase()
}

/// Truncates a context snippet cleanly at UTF-8 char boundaries to at most
/// `CONTEXT_MAX_CHARS` characters.
pub fn trim_context(raw: &str) -> Option<String> {
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return None;
    }
    let count = compact.chars().count();
    if count <= CONTEXT_MAX_CHARS {
        return Some(compact);
    }
    let mut out: String = compact.chars().take(CONTEXT_MAX_CHARS.saturating_sub(1)).collect();
    if let Some(space) = out.rfind(' ')
        && space > CONTEXT_MAX_CHARS / 2
    {
        out.truncate(space);
    }
    out.push('…');
    Some(out)
}

impl WordReviewStore {
    pub fn path(store: &Store) -> PathBuf {
        store.root().join("word-review.json")
    }

    pub fn load(store: &Store) -> Self {
        std::fs::read(Self::path(store))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, store: &Store) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = atomic_bytes(&Self::path(store), &bytes);
        }
    }

    /// Saves or increments a word for a book and persists atomically.
    /// Returns `true` if newly added, `false` if an existing entry was updated.
    pub fn record_word(
        &mut self,
        word: &str,
        context: Option<&str>,
        book_id: &str,
        book_title: &str,
        book_author: &str,
        now_ts: u64,
    ) -> Option<bool> {
        let key = normalize_key(word);
        if key.is_empty() {
            return None;
        }
        let clean_word = word.trim().to_owned();
        let clean_ctx = context.and_then(trim_context);
        if let Some(existing) = self.entries.iter_mut().find(|e| e.book_id == book_id && e.key == key) {
            existing.count = existing.count.saturating_add(1);
            existing.last_ts = now_ts;
            existing.word = clean_word;
            if clean_ctx.is_some() {
                existing.context = clean_ctx;
            }
            if !book_title.is_empty() {
                existing.book_title = book_title.to_owned();
            }
            if !book_author.is_empty() {
                existing.book_author = book_author.to_owned();
            }
            return Some(false);
        }
        self.entries.push(WordEntry {
            key,
            word: clean_word,
            count: 1,
            last_ts: now_ts,
            context: clean_ctx,
            book_id: book_id.to_owned(),
            book_title: book_title.to_owned(),
            book_author: book_author.to_owned(),
            mastered: false,
        });
        Some(true)
    }

    pub fn set_mastered(&mut self, uid: &str, mastered: bool) -> bool {
        if let Some(e) = self.entries.iter_mut().find(|e| e.uid() == uid) {
            e.mastered = mastered;
            true
        } else {
            false
        }
    }

    pub fn delete_uids(&mut self, uids: &[String]) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| !uids.iter().any(|u| u == &e.uid()));
        before - self.entries.len()
    }

    pub fn delete_all(&mut self) -> usize {
        let n = self.entries.len();
        self.entries.clear();
        n
    }

    /// Pending (non-mastered) words for a specific book, newest first.
    pub fn book_pending(&self, book_id: &str) -> Vec<WordEntry> {
        let mut list: Vec<_> = self
            .entries
            .iter()
            .filter(|e| !e.mastered && e.book_id == book_id)
            .cloned()
            .collect();
        list.sort_by(|a, b| b.last_ts.cmp(&a.last_ts).then_with(|| a.word.cmp(&b.word)));
        list
    }

    /// All pending (non-mastered) words across every book, newest first.
    pub fn all_pending(&self) -> Vec<WordEntry> {
        let mut list: Vec<_> = self.entries.iter().filter(|e| !e.mastered).cloned().collect();
        list.sort_by(|a, b| b.last_ts.cmp(&a.last_ts).then_with(|| a.word.cmp(&b.word)));
        list
    }

    /// All mastered words across every book, newest first.
    pub fn all_mastered(&self) -> Vec<WordEntry> {
        let mut list: Vec<_> = self.entries.iter().filter(|e| e.mastered).cloned().collect();
        list.sort_by(|a, b| b.last_ts.cmp(&a.last_ts).then_with(|| a.word.cmp(&b.word)));
        list
    }

    pub fn mastered_count(&self) -> usize {
        self.entries.iter().filter(|e| e.mastered).count()
    }

    /// Weighted pick from a book's non-mastered words using FloatDict's exact
    /// `1 + ln(count)` weighting scheme so frequently-looked-up words appear
    /// somewhat more often without crowding out newer words.
    pub fn pick_weighted_for_book(&self, book_id: &str, seed: u64) -> Option<WordEntry> {
        let pool: Vec<&WordEntry> = self
            .entries
            .iter()
            .filter(|e| !e.mastered && e.book_id == book_id)
            .collect();
        pick_weighted(&pool, seed)
    }

    /// Imports entries from a KOReader FloatDict `<book>.sdr/wordreview_history.lua`
    /// sidecar without modifying the original Lua file.
    pub fn import_koreader_sidecar(
        &mut self,
        book_path: &Path,
        book_id: &str,
        book_title: &str,
        book_author: &str,
    ) -> usize {
        let Some(stem) = book_path.file_stem() else { return 0 };
        let Some(parent) = book_path.parent() else { return 0 };
        let sidecar = parent.join(format!("{}.sdr", stem.to_string_lossy())).join("wordreview_history.lua");
        let Ok(bytes) = std::fs::read(&sidecar) else { return 0 };
        let Ok(crate::annotations::lua::Value::Table(root)) = crate::annotations::lua::parse(&bytes) else {
            return 0;
        };
        let Some(crate::annotations::lua::Value::Table(words)) = root.get("words") else {
            return 0;
        };
        let mut added = 0usize;
        for (raw_key, val) in words {
            let crate::annotations::lua::Value::Table(entry) = val else { continue };
            let word = entry.get("word").and_then(|v| v.string()).unwrap_or(raw_key).to_owned();
            let key = normalize_key(&word);
            if key.is_empty() || self.entries.iter().any(|e| e.book_id == book_id && e.key == key) {
                continue;
            }
            let count = entry
                .get("count")
                .and_then(|v| v.string())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1)
                .max(1);
            let last_ts = entry
                .get("last_ts")
                .and_then(|v| v.string())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let context = entry.get("context").and_then(|v| v.string()).and_then(trim_context);
            let mastered = matches!(
                entry.get("mastered"),
                Some(crate::annotations::lua::Value::Scalar(s)) if s == "true"
            );
            self.entries.push(WordEntry {
                key,
                word,
                count,
                last_ts,
                context,
                book_id: book_id.to_owned(),
                book_title: book_title.to_owned(),
                book_author: book_author.to_owned(),
                mastered,
            });
            added += 1;
        }
        added
    }
}

fn pick_weighted(pool: &[&WordEntry], seed: u64) -> Option<WordEntry> {
    if pool.is_empty() {
        return None;
    }
    let weights: Vec<f64> = pool.iter().map(|e| 1.0 + f64::from(e.count.max(1)).ln()).collect();
    let total: f64 = weights.iter().sum();
    if total <= 0.0 {
        return Some(pool[0].clone());
    }
    // SplitMix64 mixing so sequential timestamps distribute uniformly over [0, 1).
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    let unit = ((z >> 11) as f64) / ((1u64 << 53) as f64);
    let roll = unit * total;
    let mut running = 0.0;
    for (entry, w) in pool.iter().zip(weights) {
        running += w;
        if roll <= running {
            return Some((*entry).clone());
        }
    }
    pool.last().map(|e| (*e).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_weights_masters_and_deletes_words() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let mut wr = WordReviewStore::load(&store);

        assert_eq!(
            wr.record_word("Ephemeral,", Some("An ephemeral bloom in spring."), "b1", "Dune", "Frank Herbert", 100),
            Some(true)
        );
        // Same normalized key increments count instead of duplicating.
        assert_eq!(wr.record_word("ephemeral", None, "b1", "Dune", "Frank Herbert", 200), Some(false));
        assert_eq!(wr.entries.len(), 1);
        assert_eq!(wr.entries[0].count, 2);
        assert_eq!(wr.entries[0].context.as_deref(), Some("An ephemeral bloom in spring."));

        wr.record_word("ubiquitous", Some("Everywhere."), "b1", "Dune", "Frank Herbert", 150);
        wr.record_word("luminous", None, "b2", "Foundation", "Isaac Asimov", 180);
        wr.save(&store);

        let mut loaded = WordReviewStore::load(&store);
        assert_eq!(loaded.book_pending("b1").len(), 2);
        assert_eq!(loaded.all_pending().len(), 3);

        // Mastering removes from pending & weighted picks.
        let uid = loaded.entries[0].uid();
        assert!(loaded.set_mastered(&uid, true));
        assert_eq!(loaded.mastered_count(), 1);
        assert_eq!(loaded.book_pending("b1").len(), 1);
        for seed in 0..10 {
            let picked = loaded.pick_weighted_for_book("b1", seed).unwrap();
            assert_eq!(picked.key, "ubiquitous");
        }

        // Delete removes exact uids.
        assert_eq!(loaded.delete_uids(&[uid]), 1);
        assert_eq!(loaded.entries.len(), 2);
    }

    #[test]
    fn imports_koreader_wordreview_lua_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let book = dir.path().join("Dune.epub");
        let sdr = dir.path().join("Dune.sdr");
        std::fs::create_dir_all(&sdr).unwrap();
        std::fs::write(
            sdr.join("wordreview_history.lua"),
            r#"return {
                ["words"] = {
                    ["melange"] = {
                        ["word"] = "melange",
                        ["count"] = 3,
                        ["last_ts"] = 1700000000,
                        ["context"] = "The spice melange extends life.",
                        ["mastered"] = false,
                    },
                    ["sietch"] = {
                        ["word"] = "Sietch",
                        ["count"] = 1,
                        ["last_ts"] = 1700000010,
                        ["mastered"] = true,
                    },
                },
            }"#,
        )
        .unwrap();

        let mut wr = WordReviewStore::default();
        assert_eq!(wr.import_koreader_sidecar(&book, "b1", "Dune", "Frank Herbert"), 2);
        assert_eq!(wr.book_pending("b1").len(), 1);
        assert_eq!(wr.all_mastered().len(), 1);
        // Repeat import does not duplicate.
        assert_eq!(wr.import_koreader_sidecar(&book, "b1", "Dune", "Frank Herbert"), 0);
    }
}
