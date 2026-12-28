//! X-Ray: spoiler-free character, location, glossary/term, historical figure,
//! and timeline lookup compatible with `ultimatejimmy/xray.koplugin`'s
//! `xray_cache.json` (`schema_version: "1.0"`).
//!
//! Reads and writes `<book_stem>.sdr/xray_cache.json` (KOReader sidecar) when
//! present, with a ZenVerso fallback under `zenverso/data/xray/<book_id>.json`.
//! Tracks the open book's live reading position so entities, aliases, links,
//! and evolution states beyond the reader's current chapter/page stay hidden
//! in spoiler-free mode.
use crate::lock::MutexExt;
use crate::store::Store;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const SCHEMA_VERSION: &str = "1.0";

/// Current reading position of the active book, updated by `Reader`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadingPosition {
    pub book_id: String,
    pub book_path: Option<PathBuf>,
    pub book_title: String,
    pub book_author: String,
    /// 1-based flattened TOC chapter index (0 if book has no TOC).
    pub chapter_index: usize,
    pub chapter_title: String,
    /// Progress within the current chapter (`0.0..=1.0`).
    pub chapter_pct: f32,
    /// 1-based current page number.
    pub page: usize,
    pub pages: usize,
}

static CURRENT_POS: Mutex<Option<ReadingPosition>> = Mutex::new(None);

pub fn set_reading_position(pos: Option<ReadingPosition>) {
    *CURRENT_POS.lock_unpoisoned() = pos;
}

pub fn reading_position() -> Option<ReadingPosition> {
    CURRENT_POS.lock_unpoisoned().clone()
}

/// Spoiler-free visibility gate matching `ultimatejimmy/xray.koplugin`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PositionGate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_pct: Option<f32>,
    #[serde(alias = "page", skip_serializing_if = "Option::is_none")]
    pub page_hint: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ch_start_page: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ch_end_page: Option<usize>,
}

impl PositionGate {
    /// True if this gate is unlocked at `pos`.
    pub fn unlocked_at(&self, pos: &ReadingPosition) -> bool {
        if let Some(gate_ch) = self.chapter_index
            && gate_ch > 0
        {
            if pos.chapter_index == 0 {
                if let Some(gate_page) = self.page_hint
                    && pos.page > 0
                {
                    return pos.page >= gate_page;
                }
                return false;
            }
            if pos.chapter_index < gate_ch {
                return false;
            }
            if pos.chapter_index > gate_ch {
                return true;
            }
            if let Some(gate_pct) = self.chapter_pct {
                return pos.chapter_pct + 0.01 >= gate_pct;
            }
            if let Some(gate_page) = self.page_hint
                && pos.page > 0
            {
                return pos.page >= gate_page;
            }
            return true;
        }
        if let Some(gate_page) = self.page_hint
            && gate_page > 0
        {
            return pos.page >= gate_page;
        }
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntityState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_pct: Option<f32>,
    #[serde(alias = "page", skip_serializing_if = "Option::is_none")]
    pub page_hint: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub change: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub evidence: String,
}

impl EntityState {
    pub fn gate(&self) -> PositionGate {
        PositionGate {
            chapter_index: self.chapter_index,
            chapter_title: self.chapter_title.clone(),
            chapter_pct: self.chapter_pct,
            page_hint: self.page_hint,
            ..PositionGate::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EntityLink {
    Name(String),
    Detailed {
        name: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        relation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible_from: Option<PositionGate>,
    },
}

impl EntityLink {
    pub fn target_name(&self) -> &str {
        match self {
            EntityLink::Name(s) => s,
            EntityLink::Detailed { name, .. } => name,
        }
    }
    pub fn relation(&self) -> &str {
        match self {
            EntityLink::Name(_) => "",
            EntityLink::Detailed { relation, .. } => relation,
        }
    }
    pub fn unlocked_at(&self, pos: &ReadingPosition) -> bool {
        match self {
            EntityLink::Name(_) => true,
            EntityLink::Detailed { visible_from, .. } => visible_from.as_ref().is_none_or(|g| g.unlocked_at(pos)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entity {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub alias_visible_from: BTreeMap<String, PositionGate>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub occupation: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub era: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub definition: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expansion: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<EntityLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_from: Option<PositionGate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<EntityState>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineEvent {
    pub chapter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    pub event: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

impl TimelineEvent {
    pub fn unlocked_at(&self, pos: &ReadingPosition) -> bool {
        PositionGate { chapter_index: self.chapter_index, page_hint: self.page, ..PositionGate::default() }
            .unlocked_at(pos)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalSource {
    pub name: String,
    #[serde(default)]
    pub prevent_overwrite: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub synced_at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XRayCache {
    pub schema_version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub book_title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub book_type: String,
    #[serde(default)]
    pub prevent_overwrite: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_source: Option<ExternalSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fetch_page: Option<usize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chapters_fetched: BTreeMap<String, bool>,
    #[serde(default)]
    pub characters: Vec<Entity>,
    #[serde(default)]
    pub locations: Vec<Entity>,
    #[serde(default)]
    pub terms: Vec<Entity>,
    #[serde(default)]
    pub historical_figures: Vec<Entity>,
    #[serde(default)]
    pub timeline: Vec<TimelineEvent>,
}

impl Default for XRayCache {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_owned(),
            book_title: String::new(),
            author: String::new(),
            book_type: "fiction".to_owned(),
            prevent_overwrite: false,
            read_only: false,
            external_source: None,
            last_fetch_page: None,
            chapters_fetched: BTreeMap::new(),
            characters: Vec::new(),
            locations: Vec::new(),
            terms: Vec::new(),
            historical_figures: Vec::new(),
            timeline: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Character,
    Location,
    Term,
    Historical,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Character => "Character",
            Kind::Location => "Location",
            Kind::Term => "Term",
            Kind::Historical => "Historical figure",
        }
    }
}

/// Spoiler-filtered view of one entity at a reading position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedEntity {
    pub kind: Kind,
    pub name: String,
    pub aliases: Vec<String>,
    pub role: String,
    pub status: String,
    pub description: String,
    pub changes: Vec<String>,
    pub links: Vec<(String, String)>,
}

impl Entity {
    pub fn is_visible(&self, pos: Option<&ReadingPosition>) -> bool {
        let Some(pos) = pos else { return true };
        self.visible_from.as_ref().is_none_or(|g| g.unlocked_at(pos))
    }

    pub fn resolve(&self, kind: Kind, pos: Option<&ReadingPosition>) -> ResolvedEntity {
        let mut role = if !self.role.is_empty() {
            self.role.clone()
        } else if !self.category.is_empty() {
            self.category.clone()
        } else {
            self.era.clone()
        };
        let mut status = self.status.clone();
        let mut desc = if !self.description.is_empty() {
            self.description.clone()
        } else if !self.definition.is_empty() {
            self.definition.clone()
        } else {
            self.expansion.clone()
        };
        let mut changes = Vec::new();
        for st in &self.states {
            if let Some(p) = pos
                && !st.gate().unlocked_at(p)
            {
                continue;
            }
            if !st.role.is_empty() {
                role = st.role.clone();
            }
            if !st.status.is_empty() {
                status = st.status.clone();
            }
            if !st.description.is_empty() {
                desc = st.description.clone();
            }
            if !st.change.is_empty() {
                let prefix = st.chapter_title.as_deref().unwrap_or("");
                if prefix.is_empty() {
                    changes.push(st.change.clone());
                } else {
                    changes.push(format!("{prefix}: {}", st.change));
                }
            }
        }
        let aliases = self
            .aliases
            .iter()
            .filter(|a| {
                let Some(p) = pos else { return true };
                let lower = a.to_lowercase();
                self.alias_visible_from
                    .iter()
                    .find(|(k, _)| k.to_lowercase() == lower)
                    .map(|(_, g)| g)
                    .is_none_or(|g| g.unlocked_at(p))
            })
            .cloned()
            .collect();
        let links = self
            .links
            .iter()
            .filter(|l| pos.is_none_or(|p| l.unlocked_at(p)))
            .map(|l| (l.target_name().to_owned(), l.relation().to_owned()))
            .collect();
        ResolvedEntity { kind, name: self.name.clone(), aliases, role, status, description: desc, changes, links }
    }
}

impl XRayCache {
    pub fn is_read_only(&self) -> bool {
        self.read_only || self.external_source.as_ref().is_some_and(|e| e.read_only)
    }

    /// Looks up a selected word or phrase (case-insensitive) across all
    /// unlocked entities and their unlocked aliases.
    pub fn lookup(&self, query: &str, pos: Option<&ReadingPosition>) -> Option<ResolvedEntity> {
        let needle = normalize_term(query);
        if needle.len() < 2 {
            return None;
        }
        let all = [
            (Kind::Character, &self.characters),
            (Kind::Location, &self.locations),
            (Kind::Term, &self.terms),
            (Kind::Historical, &self.historical_figures),
        ];
        // Pass 1: exact name or alias match.
        for (kind, list) in all {
            for entity in list {
                if !entity.is_visible(pos) {
                    continue;
                }
                let resolved = entity.resolve(kind, pos);
                if normalize_term(&resolved.name) == needle
                    || resolved.aliases.iter().any(|a| normalize_term(a) == needle)
                {
                    return Some(resolved);
                }
            }
        }
        // Pass 2: word-boundary / substring match (e.g. tapping "Paul" matches "Paul Atreides").
        for (kind, list) in all {
            for entity in list {
                if !entity.is_visible(pos) {
                    continue;
                }
                let resolved = entity.resolve(kind, pos);
                let name_norm = normalize_term(&resolved.name);
                if name_norm.split_whitespace().any(|w| w == needle)
                    || (needle.len() >= 4 && name_norm.contains(&needle))
                    || resolved.aliases.iter().any(|a| normalize_term(a).split_whitespace().any(|w| w == needle))
                {
                    return Some(resolved);
                }
            }
        }
        None
    }

    pub fn visible_entities(&self, kind: Kind, pos: Option<&ReadingPosition>) -> Vec<ResolvedEntity> {
        let list = match kind {
            Kind::Character => &self.characters,
            Kind::Location => &self.locations,
            Kind::Term => &self.terms,
            Kind::Historical => &self.historical_figures,
        };
        list.iter().filter(|e| e.is_visible(pos)).map(|e| e.resolve(kind, pos)).collect()
    }

    pub fn visible_timeline(&self, pos: Option<&ReadingPosition>) -> Vec<TimelineEvent> {
        self.timeline.iter().filter(|ev| pos.is_none_or(|p| ev.unlocked_at(p))).cloned().collect()
    }
}

fn normalize_term(s: &str) -> String {
    s.trim_matches(|c: char| !c.is_alphanumeric()).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// KOReader sidecar path `<book_stem>.sdr/xray_cache.json`.
pub fn sidecar_path(book_path: &Path) -> Option<PathBuf> {
    let parent = book_path.parent()?;
    let stem = book_path.file_stem()?.to_string_lossy();
    Some(parent.join(format!("{stem}.sdr")).join("xray_cache.json"))
}

/// ZenVerso fallback path `zenverso/data/xray/<book_id>.json`.
pub fn store_path(store: &Store, book_id: &str) -> PathBuf {
    let safe: String =
        book_id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect();
    store.root().join("xray").join(format!("{safe}.json"))
}

/// Loads `xray_cache.json` for a book, checking the book's `.sdr/xray_cache.json`
/// first and falling back to `zenverso/data/xray/<book_id>.json`.
pub fn load(store: &Store, book_id: &str, book_path: Option<&Path>) -> Option<(XRayCache, PathBuf)> {
    let mut candidates = Vec::new();
    if let Some(p) = book_path.and_then(sidecar_path) {
        candidates.push(p);
    }
    if !book_id.is_empty() {
        candidates.push(store_path(store, book_id));
    }
    for path in candidates {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if let Ok(cache) = serde_json::from_slice::<XRayCache>(&bytes) {
            return Some((cache, path));
        }
    }
    None
}

/// Saves `xray_cache.json` atomically unless marked `read_only`.
pub fn save(store: &Store, book_id: &str, book_path: Option<&Path>, cache: &XRayCache) -> Result<PathBuf> {
    if cache.is_read_only() {
        bail!("X-Ray cache is marked read-only");
    }
    // Prefer existing sidecar dir if it already exists, otherwise write to ZenVerso's xray folder.
    let target = book_path
        .and_then(sidecar_path)
        .filter(|p| p.parent().is_some_and(|d| d.is_dir()))
        .unwrap_or_else(|| store_path(store, book_id));
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(cache).context("encoding xray_cache.json")?;
    crate::store::atomic_bytes(&target, &bytes)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cache() -> XRayCache {
        serde_json::from_str(
            r#"{
                "schema_version": "1.0",
                "book_title": "Dune",
                "characters": [
                    {
                        "name": "Paul Atreides",
                        "aliases": ["Usul", "Muad'Dib"],
                        "alias_visible_from": { "muad'dib": { "chapter_index": 5 } },
                        "role": "Heir of House Atreides",
                        "status": "alive",
                        "description": "Young son of Duke Leto.",
                        "visible_from": { "chapter_index": 1 },
                        "states": [
                            { "chapter_index": 2, "role": "Fugitive", "change": "Fled into the desert" },
                            { "chapter_index": 6, "role": "Emperor", "change": "Claimed the throne" }
                        ],
                        "links": [
                            { "name": "Chani", "relation": "Companion", "visible_from": { "chapter_index": 5 } }
                        ]
                    },
                    {
                        "name": "Chani",
                        "role": "Fremen",
                        "description": "Fremen warrior.",
                        "visible_from": { "chapter_index": 5 }
                    }
                ],
                "timeline": [
                    { "chapter": "Chapter 1", "chapter_index": 1, "event": "The Gom Jabbar test." },
                    { "chapter": "Chapter 6", "chapter_index": 6, "event": "Final battle." }
                ]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn enforces_spoiler_free_gates_for_entities_aliases_states_links_and_timeline() {
        let cache = sample_cache();
        let ch3 = ReadingPosition { chapter_index: 3, chapter_pct: 0.5, page: 40, ..ReadingPosition::default() };

        // Chani unlocks at chapter 5 -> hidden at chapter 3
        assert!(cache.lookup("Chani", Some(&ch3)).is_none());
        // Alias "Muad'Dib" unlocks at chapter 5 -> hidden at chapter 3
        assert!(cache.lookup("Muad'Dib", Some(&ch3)).is_none());
        // Paul is visible at chapter 3 with chapter 2 state, NOT chapter 6 spoiler state
        let paul = cache.lookup("Paul", Some(&ch3)).unwrap();
        assert_eq!(paul.role, "Fugitive");
        assert_eq!(paul.aliases, vec!["Usul"]);
        assert!(paul.links.is_empty());
        assert_eq!(cache.visible_timeline(Some(&ch3)).len(), 1);

        // At chapter 6 everything is unlocked
        let ch6 = ReadingPosition { chapter_index: 6, chapter_pct: 0.8, page: 200, ..ReadingPosition::default() };
        let paul6 = cache.lookup("Muad'Dib", Some(&ch6)).unwrap();
        assert_eq!(paul6.role, "Emperor");
        assert_eq!(paul6.links.len(), 1);
        assert_eq!(cache.visible_timeline(Some(&ch6)).len(), 2);
    }

    #[test]
    fn round_trips_xray_cache_json_and_respects_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let mut cache = sample_cache();
        let saved = save(&store, "book-1", None, &cache).unwrap();
        let (loaded, path) = load(&store, "book-1", None).unwrap();
        assert_eq!(path, saved);
        assert_eq!(loaded.characters.len(), 2);

        cache.read_only = true;
        assert!(save(&store, "book-1", None, &cache).is_err());
    }

    #[test]
    fn chapter_zero_stays_locked_and_mixed_case_alias_gates_match() {
        let mut cache = sample_cache();
        // Replace lowercase key with mixed-case "Muad'Dib" as produced by external tools.
        let paul = &mut cache.characters[0];
        let gate = paul.alias_visible_from.remove("muad'dib").unwrap();
        paul.alias_visible_from.insert("Muad'Dib".to_owned(), gate);

        // Before chapter 1 (e.g., cover/frontmatter where chapter_index == 0), chapter-gated
        // entities and timeline events must stay hidden.
        let ch0 = ReadingPosition { chapter_index: 0, chapter_pct: 0.0, page: 1, ..ReadingPosition::default() };
        assert!(cache.lookup("Chani", Some(&ch0)).is_none());
        assert!(cache.lookup("Paul", Some(&ch0)).is_none());
        assert!(cache.visible_timeline(Some(&ch0)).is_empty());

        // Mixed-case "Muad'Dib" gate hides alias at chapter 3 and reveals it at chapter 5.
        let ch3 = ReadingPosition { chapter_index: 3, chapter_pct: 0.2, page: 30, ..ReadingPosition::default() };
        assert!(cache.lookup("Muad'Dib", Some(&ch3)).is_none());
        let resolved3 = cache.lookup("Paul", Some(&ch3)).unwrap();
        assert!(!resolved3.aliases.iter().any(|a| a == "Muad'Dib"));

        let ch5 = ReadingPosition { chapter_index: 5, chapter_pct: 0.1, page: 120, ..ReadingPosition::default() };
        let resolved5 = cache.lookup("Muad'Dib", Some(&ch5)).unwrap();
        assert!(resolved5.aliases.iter().any(|a| a == "Muad'Dib"));
    }
}
