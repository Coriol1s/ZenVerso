//! FloatDict: native Rust port of `FloatDict.koplugin` (compact floating
//! dictionary card with four visual styles, cascade breadcrumb lookups,
//! configurable preview & small selection menu actions, Smart Highlight,
//! lookup history, and Word Review integration).
//!
//! Configuration lives inside `zen.json` (`Config::floatdict`); lookup history
//! is persisted atomically in `zenverso/data/floatdict-history.json`.
use crate::gfx::Icon;
use crate::store::{Store, atomic_bytes};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Valid font sizes exposed in FloatDict's appearance menu (Verso typographic
/// pt; Verso's default dictionary body is 9 pt).
pub const FONT_SIZES: [u8; 10] = [6, 7, 8, 9, 10, 11, 12, 14, 16, 18];
/// Height threshold (%) at which a dedicated top-right Close button and
/// top safe-area clearance appear so the user is never trapped.
pub const FULLSCREEN_CLOSE_PCT: u8 = 85;
/// Height threshold (%) above which the paired small selection menu is
/// automatically suppressed to prevent overlapping the card.
pub const SMALL_MENU_MAX_CARD_PCT: u8 = 60;
/// Maximum buttons in the small selection menu.
pub const SMALL_MENU_MAX_BUTTONS: usize = 5;
/// Maximum cascade stack depth (matching `CASCADE_MAX_DEPTH = 4`).
pub const CASCADE_MAX_DEPTH: usize = 4;
/// Maximum recent lookup history entries retained.
pub const HISTORY_LIMIT: usize = 100;

/// Visual presentation style of the floating dictionary card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupStyle {
    /// Rounded floating card with full-width justified footer row.
    #[default]
    Classic,
    /// Square floating card with larger italic headword and compact left-aligned footer buttons.
    Kobo,
    /// Square floating card with compact buttons placed in the header beside the headword (no footer bar).
    KoboCompact,
    /// Full-width panel docked to the screen edge, bold body-sized headword, italic definition body, bottom citation.
    Kindle,
}

impl PopupStyle {
    #[cfg(test)]
    pub const ALL: [PopupStyle; 4] =
        [PopupStyle::Classic, PopupStyle::Kobo, PopupStyle::KoboCompact, PopupStyle::Kindle];

    pub fn label(self) -> &'static str {
        match self {
            PopupStyle::Classic => "Classic",
            PopupStyle::Kobo => "Kobo",
            PopupStyle::KoboCompact => "Kobo Compact",
            PopupStyle::Kindle => "Kindle",
        }
    }

    pub fn next(self) -> Self {
        match self {
            PopupStyle::Classic => PopupStyle::Kobo,
            PopupStyle::Kobo => PopupStyle::KoboCompact,
            PopupStyle::KoboCompact => PopupStyle::Kindle,
            PopupStyle::Kindle => PopupStyle::Classic,
        }
    }
}

/// Where the floating dictionary card is anchored vertically in portrait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupPosition {
    /// Hugs directly above or below the selected word.
    #[default]
    NearWord,
    /// Anchors flush to the top or bottom screen edge away from the selection.
    ScreenEdge,
}

impl PopupPosition {
    pub fn label(self) -> &'static str {
        match self {
            PopupPosition::NearWord => "Near word",
            PopupPosition::ScreenEdge => "Screen edge",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            PopupPosition::NearWord => PopupPosition::ScreenEdge,
            PopupPosition::ScreenEdge => PopupPosition::NearWord,
        }
    }
}

/// Which words the on-book-open Word Review popup picks from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSource {
    /// Only words saved by the reader (shows no popup on books with no saved words).
    #[default]
    OnlySaved,
    /// Random headword from the book's enabled dictionaries.
    Random,
    /// Saved word if available, else a random dictionary headword.
    SavedOrRandom,
}

impl ReviewSource {
    pub fn label(self) -> &'static str {
        match self {
            ReviewSource::OnlySaved => "Only saved words",
            ReviewSource::Random => "Random dictionary word",
            ReviewSource::SavedOrRandom => "Saved, then random",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ReviewSource::OnlySaved => ReviewSource::Random,
            ReviewSource::Random => ReviewSource::SavedOrRandom,
            ReviewSource::SavedOrRandom => ReviewSource::OnlySaved,
        }
    }
}

/// Configurable action buttons available in the FloatDict preview card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloatAction {
    NavPrev,
    Highlight,
    SearchBook,
    Wikipedia,
    SaveReview,
    Translate,
    EditWord,
    SearchDict,
    LookupHistory,
    OpenVocab,
    XRay,
    WordPrev,
    WordNext,
    NavNext,
}

impl FloatAction {
    pub const ALL: [FloatAction; 14] = [
        FloatAction::NavPrev,
        FloatAction::Highlight,
        FloatAction::SearchBook,
        FloatAction::Wikipedia,
        FloatAction::SaveReview,
        FloatAction::Translate,
        FloatAction::EditWord,
        FloatAction::SearchDict,
        FloatAction::LookupHistory,
        FloatAction::OpenVocab,
        FloatAction::XRay,
        FloatAction::WordPrev,
        FloatAction::WordNext,
        FloatAction::NavNext,
    ];

    pub fn key(self) -> &'static str {
        match self {
            FloatAction::NavPrev => "nav_prev",
            FloatAction::Highlight => "highlight",
            FloatAction::SearchBook => "search_book",
            FloatAction::Wikipedia => "wikipedia",
            FloatAction::SaveReview => "vocabulary",
            FloatAction::Translate => "translate",
            FloatAction::EditWord => "edit_word",
            FloatAction::SearchDict => "search_dict",
            FloatAction::LookupHistory => "lookup_history",
            FloatAction::OpenVocab => "open_vocab",
            FloatAction::XRay => "xray",
            FloatAction::WordPrev => "word_prev",
            FloatAction::WordNext => "word_next",
            FloatAction::NavNext => "nav_next",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FloatAction::NavPrev => "Previous result",
            FloatAction::Highlight => "Highlight",
            FloatAction::SearchBook => "Fulltext search",
            FloatAction::Wikipedia => "Wikipedia",
            FloatAction::SaveReview => "Save for review",
            FloatAction::Translate => "Translate",
            FloatAction::EditWord => "Edit word",
            FloatAction::SearchDict => "Search dictionary",
            FloatAction::LookupHistory => "Lookup history",
            FloatAction::OpenVocab => "Word Review",
            FloatAction::XRay => "X-Ray",
            FloatAction::WordPrev => "Previous word",
            FloatAction::WordNext => "Next word",
            FloatAction::NavNext => "Next result",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            FloatAction::NavPrev => "Prev",
            FloatAction::Highlight => "Highlight",
            FloatAction::SearchBook => "Search",
            FloatAction::Wikipedia => "Wiki",
            FloatAction::SaveReview => "Save",
            FloatAction::Translate => "Translate",
            FloatAction::EditWord => "Edit",
            FloatAction::SearchDict => "Dict",
            FloatAction::LookupHistory => "History",
            FloatAction::OpenVocab => "Review",
            FloatAction::XRay => "X-Ray",
            FloatAction::WordPrev => "↑ Word",
            FloatAction::WordNext => "↓ Word",
            FloatAction::NavNext => "Next",
        }
    }

    pub fn default_icon(self) -> Icon {
        match self {
            FloatAction::NavPrev => Icon::ChevronLeft,
            FloatAction::Highlight => Icon::Highlighter,
            FloatAction::SearchBook => Icon::Search,
            FloatAction::Wikipedia => Icon::Globe,
            FloatAction::SaveReview => Icon::Bookmark,
            FloatAction::Translate => Icon::Transfer,
            FloatAction::EditWord => Icon::Pencil,
            FloatAction::SearchDict => Icon::BookOpen,
            FloatAction::LookupHistory => Icon::List,
            FloatAction::OpenVocab => Icon::Library,
            FloatAction::XRay => Icon::Info,
            FloatAction::WordPrev => Icon::ChevronUp,
            FloatAction::WordNext => Icon::ChevronDown,
            FloatAction::NavNext => Icon::ChevronRight,
        }
    }

    pub fn default_hidden(self) -> bool {
        matches!(
            self,
            FloatAction::EditWord
                | FloatAction::SearchDict
                | FloatAction::LookupHistory
                | FloatAction::OpenVocab
                | FloatAction::XRay
                | FloatAction::WordPrev
                | FloatAction::WordNext
        )
    }
}

/// Configurable actions available in the Small Selection Menu (max 5 active).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmallAction {
    Highlight,
    AddNote,
    SaveReview,
    Dictionary,
    Wikipedia,
    Translate,
    SearchBook,
    XRay,
    Extend,
}

impl SmallAction {
    pub const ALL: [SmallAction; 9] = [
        SmallAction::Highlight,
        SmallAction::AddNote,
        SmallAction::SaveReview,
        SmallAction::Dictionary,
        SmallAction::Wikipedia,
        SmallAction::Translate,
        SmallAction::SearchBook,
        SmallAction::XRay,
        SmallAction::Extend,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SmallAction::Highlight => "Highlight",
            SmallAction::AddNote => "Add Note",
            SmallAction::SaveReview => "Save for review",
            SmallAction::Dictionary => "Dictionary",
            SmallAction::Wikipedia => "Wikipedia",
            SmallAction::Translate => "Translate",
            SmallAction::SearchBook => "Search",
            SmallAction::XRay => "X-Ray",
            SmallAction::Extend => "Extend",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SmallAction::Highlight => "Highlight",
            SmallAction::AddNote => "Note",
            SmallAction::SaveReview => "Save",
            SmallAction::Dictionary => "Dict",
            SmallAction::Wikipedia => "Wiki",
            SmallAction::Translate => "Translate",
            SmallAction::SearchBook => "Search",
            SmallAction::XRay => "X-Ray",
            SmallAction::Extend => "Extend",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            SmallAction::Highlight => Icon::Highlighter,
            SmallAction::AddNote => Icon::Pencil,
            SmallAction::SaveReview => Icon::Bookmark,
            SmallAction::Dictionary => Icon::BookOpen,
            SmallAction::Wikipedia => Icon::Globe,
            SmallAction::Translate => Icon::Transfer,
            SmallAction::SearchBook => Icon::Search,
            SmallAction::XRay => Icon::Info,
            SmallAction::Extend => Icon::Extend,
        }
    }
}

/// Persisted FloatDict configuration inside `zen.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloatDictConfig {
    pub enabled: bool,
    pub style: PopupStyle,
    pub position: PopupPosition,
    /// Card height as a percentage of screen height (`20..=100`).
    pub card_height_pct: u8,
    /// Definition font size in Verso typographic points (`FONT_SIZES`, default 9 pt).
    pub font_size_pt: u8,
    /// Marks configs already migrated from v1.1.4/v1.1.5's KOReader font scale (12..=44)
    /// to Verso's typographic point scale (6..=18).
    #[serde(default)]
    pub font_scale_v2: bool,
    /// Border thickness in pixels (`0..=10`).
    pub border_thickness: u8,
    /// Border darkness percentage (`0` white .. `100` solid black).
    pub border_darkness_pct: u8,
    /// Kindle style: show icons alongside/instead of text on tabs.
    pub kindle_tab_icons: bool,
    /// Kindle style top bar height in scaled px (`24..=90`).
    pub kindle_top_bar_h: u8,
    /// Kindle style bottom bar height in scaled px (`26..=96`).
    pub kindle_bottom_bar_h: u8,
    /// Ordered list of preview card actions.
    pub action_order: Vec<FloatAction>,
    /// Actions hidden from the preview card.
    pub hidden_actions: Vec<FloatAction>,
    /// Optional custom short labels keyed by `FloatAction::key()`.
    pub custom_labels: BTreeMap<String, String>,
    /// Optional custom icon keys (`ICON_CHOICES`) keyed by `FloatAction::key()`.
    pub custom_icons: BTreeMap<String, String>,
    /// Show the compact floating action menu on text selection.
    pub small_menu_enabled: bool,
    /// Ordered buttons shown in the small selection menu (max 5).
    pub small_menu_buttons: Vec<SmallAction>,
    /// Turn any 2+ word selection into an instant highlight with no popup.
    pub smart_highlight: bool,
    /// Show a Word Review card when opening a book.
    pub word_review_on_open: bool,
    /// Where the on-open Word Review card picks words from.
    pub word_review_source: ReviewSource,
    /// Automatically record every looked-up word into Word Review.
    pub auto_save_lookups: bool,
}

impl Default for FloatDictConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            style: PopupStyle::Classic,
            position: PopupPosition::NearWord,
            card_height_pct: 38,
            font_size_pt: 9,
            font_scale_v2: true,
            border_thickness: 2,
            border_darkness_pct: 100,
            kindle_tab_icons: false,
            kindle_top_bar_h: 40,
            kindle_bottom_bar_h: 46,
            action_order: FloatAction::ALL.to_vec(),
            hidden_actions: FloatAction::ALL.into_iter().filter(|a| a.default_hidden()).collect(),
            custom_labels: BTreeMap::new(),
            custom_icons: BTreeMap::new(),
            small_menu_enabled: true,
            small_menu_buttons: vec![SmallAction::Highlight, SmallAction::AddNote, SmallAction::SaveReview],
            smart_highlight: false,
            word_review_on_open: true,
            word_review_source: ReviewSource::OnlySaved,
            auto_save_lookups: false,
        }
    }
}

impl FloatDictConfig {
    /// Clamps numeric fields and ensures every `FloatAction` appears once in `action_order`.
    pub fn fix(&mut self) {
        self.card_height_pct = self.card_height_pct.clamp(20, 100);
        if !self.font_scale_v2 {
            // Migrate saved v1.1.4/v1.1.5 configs (KOReader 12..=44 scale, default 20)
            // into Verso's 72-DPI typographic points (6..=18, default 9).
            if self.font_size_pt >= 12 {
                self.font_size_pt = ((u16::from(self.font_size_pt) * 9 + 10) / 20) as u8;
            }
            self.font_scale_v2 = true;
        }
        if !FONT_SIZES.contains(&self.font_size_pt) {
            self.font_size_pt = FONT_SIZES
                .into_iter()
                .min_by_key(|&s| (i16::from(s) - i16::from(self.font_size_pt)).abs())
                .unwrap_or(9);
        }
        self.border_thickness = self.border_thickness.min(10);
        self.border_darkness_pct = ((self.border_darkness_pct.min(100) + 5) / 10) * 10;
        self.kindle_top_bar_h = self.kindle_top_bar_h.clamp(24, 90);
        self.kindle_bottom_bar_h = self.kindle_bottom_bar_h.clamp(26, 96);

        let mut deduped = Vec::with_capacity(FloatAction::ALL.len());
        for &a in &self.action_order {
            if !deduped.contains(&a) {
                deduped.push(a);
            }
        }
        for a in FloatAction::ALL {
            if !deduped.contains(&a) {
                deduped.push(a);
            }
        }
        self.action_order = deduped;

        let mut sm = Vec::new();
        for &a in &self.small_menu_buttons {
            if !sm.contains(&a) && sm.len() < SMALL_MENU_MAX_BUTTONS {
                sm.push(a);
            }
        }
        self.small_menu_buttons = sm;
    }

    /// Effective vertical position mode (`Kindle` style always anchors to screen edge).
    pub fn effective_position(&self) -> PopupPosition {
        if self.style == PopupStyle::Kindle { PopupPosition::ScreenEdge } else { self.position }
    }

    /// Whether the card should show a dedicated top-right Close button and safe top margin.
    pub fn needs_fullscreen_close(&self) -> bool {
        self.card_height_pct >= FULLSCREEN_CLOSE_PCT
    }

    /// Whether the paired small selection menu can appear alongside the card.
    pub fn paired_small_menu_allowed(&self) -> bool {
        self.small_menu_enabled && self.card_height_pct < SMALL_MENU_MAX_CARD_PCT && !self.small_menu_buttons.is_empty()
    }

    /// Border gray value (`0` black .. `255` white) derived from `border_darkness_pct`.
    pub fn border_gray(&self) -> u8 {
        let pct = f32::from(self.border_darkness_pct.min(100)) / 100.0;
        ((1.0 - pct) * 255.0).round().clamp(0.0, 255.0) as u8
    }

    pub fn is_action_visible(&self, action: FloatAction) -> bool {
        !self.hidden_actions.contains(&action)
    }

    pub fn toggle_action(&mut self, action: FloatAction) {
        if let Some(pos) = self.hidden_actions.iter().position(|a| *a == action) {
            self.hidden_actions.remove(pos);
        } else {
            self.hidden_actions.push(action);
        }
    }

    pub fn visible_actions(&self) -> Vec<FloatAction> {
        self.action_order.iter().copied().filter(|a| self.is_action_visible(*a)).collect()
    }

    pub fn action_label(&self, action: FloatAction) -> &str {
        self.custom_labels
            .get(action.key())
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| action.short_label())
    }

    pub fn action_icon(&self, action: FloatAction) -> Icon {
        self.custom_icons.get(action.key()).and_then(|k| super::icon_by_key(k)).unwrap_or_else(|| action.default_icon())
    }

    pub fn action_icon_key(&self, action: FloatAction) -> Option<&str> {
        self.custom_icons.get(action.key()).map(String::as_str)
    }

    pub fn set_action_icon(&mut self, action: FloatAction, key: Option<&str>) {
        match key {
            Some(k) => {
                self.custom_icons.insert(action.key().to_owned(), k.to_owned());
            }
            None => {
                self.custom_icons.remove(action.key());
            }
        }
    }

    pub fn set_action_label(&mut self, action: FloatAction, label: Option<&str>) {
        match label.map(str::trim).filter(|s| !s.is_empty()) {
            Some(text) => {
                self.custom_labels.insert(action.key().to_owned(), text.to_owned());
            }
            None => {
                self.custom_labels.remove(action.key());
            }
        }
    }

    pub fn step_font_size(&mut self, delta: isize) {
        let cur = FONT_SIZES.iter().position(|&s| s == self.font_size_pt).unwrap_or(2) as isize;
        let next = (cur + delta).clamp(0, FONT_SIZES.len() as isize - 1) as usize;
        self.font_size_pt = FONT_SIZES[next];
    }
}

/// Persisted list of recently looked-up words (newest first).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LookupHistory {
    pub words: Vec<String>,
}

impl LookupHistory {
    pub fn path(store: &Store) -> PathBuf {
        store.root().join("floatdict-history.json")
    }

    pub fn load(store: &Store) -> Self {
        std::fs::read(Self::path(store)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, store: &Store) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = atomic_bytes(&Self::path(store), &bytes);
        }
    }

    pub fn record(store: &Store, word: &str) {
        let clean = word.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() || clean.chars().count() > 80 {
            return;
        }
        let mut hist = Self::load(store);
        hist.words.retain(|w| !w.eq_ignore_ascii_case(&clean));
        hist.words.insert(0, clean);
        hist.words.truncate(HISTORY_LIMIT);
        hist.save(store);
    }

    pub fn clear(store: &Store) {
        Self::default().save(store);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_fixes_and_custom_action_overrides() {
        let mut cfg = FloatDictConfig::default();
        assert!(cfg.enabled);
        assert_eq!(cfg.style, PopupStyle::Classic);
        assert_eq!(cfg.effective_position(), PopupPosition::NearWord);
        assert!(cfg.paired_small_menu_allowed());
        assert!(!cfg.needs_fullscreen_close());

        // Kindle style always forces ScreenEdge without overwriting saved position.
        cfg.style = PopupStyle::Kindle;
        assert_eq!(cfg.effective_position(), PopupPosition::ScreenEdge);
        cfg.style = PopupStyle::KoboCompact;
        assert_eq!(cfg.effective_position(), PopupPosition::NearWord);

        // Tall cards suppress paired small menu and enable fullscreen close.
        cfg.card_height_pct = 90;
        assert!(!cfg.paired_small_menu_allowed());
        assert!(cfg.needs_fullscreen_close());

        // Custom labels & icons override defaults and reset cleanly.
        cfg.set_action_label(FloatAction::Highlight, Some("Mark"));
        cfg.set_action_icon(FloatAction::Highlight, Some("flame"));
        assert_eq!(cfg.action_label(FloatAction::Highlight), "Mark");
        assert_eq!(cfg.action_icon(FloatAction::Highlight), Icon::Flame);
        cfg.set_action_label(FloatAction::Highlight, Some("   "));
        cfg.set_action_icon(FloatAction::Highlight, None);
        assert_eq!(cfg.action_label(FloatAction::Highlight), "Highlight");
        assert_eq!(cfg.action_icon(FloatAction::Highlight), Icon::Highlighter);

        // Border darkness maps 100% -> 0 (black), 0% -> 255 (white).
        cfg.border_darkness_pct = 100;
        assert_eq!(cfg.border_gray(), 0);
        cfg.border_darkness_pct = 0;
        assert_eq!(cfg.border_gray(), 255);

        // `fix` restores missing actions and clamps values.
        cfg.action_order = vec![FloatAction::Highlight, FloatAction::Highlight];
        cfg.card_height_pct = 150;
        cfg.border_thickness = 99;
        cfg.fix();
        assert_eq!(cfg.action_order.len(), FloatAction::ALL.len());
        assert_eq!(cfg.card_height_pct, 100);
        assert_eq!(cfg.border_thickness, 10);
    }

    #[test]
    fn lookup_history_records_dedupes_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        LookupHistory::record(&store, "serendipity");
        LookupHistory::record(&store, "ephemeral");
        LookupHistory::record(&store, "Serendipity");
        let h = LookupHistory::load(&store);
        assert_eq!(h.words, vec!["Serendipity", "ephemeral"]);
        LookupHistory::clear(&store);
        assert!(LookupHistory::load(&store).words.is_empty());
    }

    #[test]
    fn legacy_koreader_font_size_migrates_to_verso_points() {
        let mut cfg: FloatDictConfig = serde_json::from_str(r#"{"font_size_pt": 20}"#).unwrap();
        assert!(!cfg.font_scale_v2);
        cfg.fix();
        assert!(cfg.font_scale_v2);
        assert_eq!(cfg.font_size_pt, 9);

        let mut large: FloatDictConfig = serde_json::from_str(r#"{"font_size_pt": 36}"#).unwrap();
        large.fix();
        assert_eq!(large.font_size_pt, 16);

        // Once migrated, an explicit 16 pt setting is preserved across future `fix()` calls.
        large.fix();
        assert_eq!(large.font_size_pt, 16);
    }
}
