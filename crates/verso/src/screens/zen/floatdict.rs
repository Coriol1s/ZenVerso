//! FloatDict UI overlays:
//! - [`FloatDictCard`]: compact floating dictionary card with 4 styles
//!   (`Classic`, `Kobo`, `Kobo Compact`, `Kindle`), clickable cascade
//!   breadcrumb, multi-dictionary navigation (tap/hold/picker/PgFwd-PgBack
//!   boundary flow), adjacent StarDict headwords (`WordPrev`/`WordNext`),
//!   inline `EditWord` (+ find in definition), `SearchDict`, `LookupHistory`,
//!   live Wikipedia & Translate views, Highlight style picker, Save for
//!   review, and optional paired small selection menu on the opposite side
//!   of the selected word.
//! - [`FloatActionMenu`]: configurable compact selection menu (up to 5 buttons).
//! - [`WordReviewPopup`]: on-book-open vocabulary review card.
use crate::annotations::Mark;
use crate::dictionary::{
    ContextWindow, Dictionary,
    sets::Selection,
    worker::{Match, Reply, State, Worker},
};
use crate::geom::{Point, Rect};
use crate::gfx::{HAlign, Icon, StyledBlock, StyledPagination, StyledWordHit, TextRenderer, Weight};
use crate::i18n::L10n;
use crate::platform::{KeyAction, RefreshMode, TextInput};
use crate::screens::{
    EventCx,
    dictionary::{Picked, Replies, StylePicker, Tab, Tabs, dictionary_content, plain_block},
};
use crate::store::Store;
use crate::ui::{
    gesture::{Direction, Gesture},
    theme::{INK, INK_FILL, INK2, INK3, LINE, PAPER, Theme},
    widget::{DrawCx, Press, PressEvent},
    widgets::{
        Button, ButtonKind, IconButton, Keyboard, KeyboardLayout, List, ListEvent, Pager, PagerEvent, Row, TextField,
    },
};
use crate::zen::floatdict::{
    CASCADE_MAX_DEPTH, FloatAction, FloatDictConfig, LookupHistory, PopupPosition, PopupStyle, SmallAction,
};
use crate::zen::word_review::WordEntry;
use std::rc::Rc;
use std::sync::mpsc;

/// Events emitted by [`FloatDictCard`] back to [`crate::screens::reader::Reader`].
pub enum FloatDictEvent {
    Close,
    Highlight,
    PickStyle,
    HighlightAs(Mark),
    Note,
    SearchBook(String),
    Extend,
    SaveReview { word: String, context: Option<String> },
    OpenWordReview,
    OpenXRay(String),
    OpenDictionaries,
}

struct CascadeStep {
    query: String,
    tab: Tab,
    page: usize,
    selected: Option<String>,
    matches: Vec<Match>,
    state: State,
    online: Replies,
}

struct WordPress {
    at: Point,
    hit: Option<Option<StyledWordHit>>,
    released: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModalView {
    None,
    DictPicker,
    HistoryList,
    EditQuery { allow_find: bool },
}

struct ActionSlot {
    action: FloatAction,
    rect: Rect,
    press: Press,
}

/// Compact floating dictionary overlay porting `FloatDict.koplugin`.
pub struct FloatDictCard {
    screen: Rect,
    l10n: L10n,
    config: FloatDictConfig,
    store: Store,
    worker: Rc<Worker>,
    selection: Selection,
    word_rect: Option<Rect>,
    context: Option<ContextWindow>,
    context_text: Option<String>,
    query: String,
    request: u64,
    pending: bool,
    complete: bool,
    matches: Vec<Match>,
    catalog: Vec<Dictionary>,
    selected: Option<String>,
    state: State,
    tabs: Tabs,
    /// Cascade stack (up to `CASCADE_MAX_DEPTH`), oldest first.
    history: Vec<CascadeStep>,
    /// True once older cascade entries were dropped to enforce `CASCADE_MAX_DEPTH`.
    dropped_older: bool,
    /// Clickable breadcrumb segments `(Option<history_index>, Rect, label)`.
    crumbs: Vec<(Option<usize>, Rect, String)>,
    crumb_press: Press,
    /// Pending adjacent headword query from `WordPrev`/`WordNext`.
    adjacent_rx: Option<mpsc::Receiver<Option<String>>>,
    /// Optional status banner (e.g. "Found on page 2" or "Saved for review").
    banner: Option<String>,
    /// Geometry
    card_rect: Rect,
    crumb_rect: Rect,
    header_rect: Rect,
    meta_rect: Rect,
    meta_press: Press,
    body_rect: Rect,
    footer_rect: Rect,
    close_btn: IconButton,
    action_slots: Vec<ActionSlot>,
    /// Pagination & definition word tap
    pages: Option<StyledPagination>,
    pager: Pager,
    paged: bool,
    restore_page: Option<usize>,
    word_press: Option<WordPress>,
    /// Sub-modals inside the card
    modal: ModalView,
    modal_list: List,
    history_words: Vec<String>,
    field: TextField,
    keyboard: Keyboard,
    lookup_btn: Button,
    find_btn: Button,
    style_picker: Option<StylePicker>,
    /// Optional paired small selection menu floating opposite the card.
    small_menu: Option<FloatActionMenu>,
    /// Track touch starting outside both card and small menu.
    outside_down: bool,
    /// Track vertical swipe on near-fullscreen cards.
    first_frame: bool,
    has_xray: bool,
}

impl FloatDictCard {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        query: &str,
        context: Option<ContextWindow>,
        context_text: Option<String>,
        worker: Rc<Worker>,
        store: Store,
        config: FloatDictConfig,
        t: &Theme,
        screen: Rect,
        word_rect: Option<Rect>,
        selection: Selection,
        tabs: Tabs,
        keyboard_layouts: &[KeyboardLayout],
        has_xray: bool,
        l10n: L10n,
    ) -> Self {
        let mut config = config;
        config.fix();
        let context = context.filter(|c| c.selected() == Some(query));
        let asked_dict = tabs.current() == Tab::Dictionary;
        let request = if asked_dict {
            worker.lookup_context(query.to_owned(), false, selection.clone(), context.clone())
        } else {
            0
        };
        let mut keyboard = Keyboard::new(keyboard_layouts);
        keyboard.set_submit("Look up");
        keyboard.place(screen, t);
        let mut field = TextField::new("Word or phrase");
        field.edit(&TextInput::Insert(one_line(query)));

        let mut card = Self {
            screen,
            l10n,
            config,
            store,
            worker,
            selection,
            word_rect,
            context,
            context_text,
            query: query.to_owned(),
            request,
            pending: asked_dict,
            complete: !asked_dict,
            matches: Vec::new(),
            catalog: Vec::new(),
            selected: None,
            state: State::NoResult,
            tabs,
            history: Vec::new(),
            dropped_older: false,
            crumbs: Vec::new(),
            crumb_press: Press::default(),
            adjacent_rx: None,
            banner: None,
            card_rect: Rect::default(),
            crumb_rect: Rect::default(),
            header_rect: Rect::default(),
            meta_rect: Rect::default(),
            meta_press: Press::default(),
            body_rect: Rect::default(),
            footer_rect: Rect::default(),
            close_btn: IconButton::new(Icon::Close),
            action_slots: Vec::new(),
            pages: None,
            pager: Pager::new(1),
            paged: false,
            restore_page: None,
            word_press: None,
            modal: ModalView::None,
            modal_list: List::new(Vec::new()),
            history_words: Vec::new(),
            field,
            keyboard,
            lookup_btn: Button::new("Look up", ButtonKind::Primary),
            find_btn: Button::new("Find in def", ButtonKind::Secondary),
            style_picker: None,
            small_menu: None,
            outside_down: false,
            first_frame: true,
            has_xray,
        };
        if !asked_dict {
            card.tabs.ask(query);
        }
        LookupHistory::record(&card.store, query);
        card.place(t);
        card
    }

    #[cfg(test)]
    pub fn rect(&self) -> Rect {
        self.card_rect
    }

    pub fn bounds(&self, t: &Theme) -> Rect {
        match &self.small_menu {
            Some(menu) => self.card_rect.union(&menu.bounds(t)),
            None => self.card_rect,
        }
    }

    pub fn shown_query(&self) -> &str {
        if self.tabs.current() == Tab::Dictionary
            && let Some(m) = self.matches.iter().find(|m| Some(&m.dictionary) == self.selected.as_ref())
        {
            return &m.query;
        }
        &self.query
    }

    /// Units of the book's selection matched by the currently shown dictionary.
    pub fn book_units(&self) -> Option<std::ops::Range<usize>> {
        if self.tabs.current() != Tab::Dictionary {
            return None;
        }
        self.matches.iter().find(|m| Some(&m.dictionary) == self.selected.as_ref()).and_then(|m| m.units.clone())
    }

    pub fn resolved_headword(&self) -> String {
        if let State::Definition { entries, .. } = &self.state
            && let Some(first) = entries.first()
            && !first.headword.trim().is_empty()
        {
            return first.headword.trim().to_owned();
        }
        self.shown_query().trim().to_owned()
    }

    pub fn context_snippet(&self) -> Option<String> {
        if let Some(ctx) = &self.context_text
            && !ctx.trim().is_empty()
        {
            return crate::zen::word_review::trim_context(ctx);
        }
        self.context.as_ref().and_then(|c| crate::zen::word_review::trim_context(&c.text))
    }

    pub fn pick_style(&mut self, t: &Theme, mark: Mark, color: bool) {
        let mut picker = StylePicker::new(mark, color);
        let area = if self.footer_rect.h > 0 {
            self.footer_rect
        } else {
            Rect::new(
                self.card_rect.x + t.mm(3.0),
                self.card_rect.bottom() - t.mm(11.0),
                self.card_rect.w - t.mm(6.0),
                t.mm(9.0),
            )
        };
        picker.place(t, area);
        self.style_picker = Some(picker);
    }

    pub fn busy(&self) -> bool {
        let waiting = if self.tabs.current() == Tab::Dictionary {
            !self.complete || self.pending
        } else {
            self.tabs.waiting() && !self.tabs.joining()
        };
        waiting || self.adjacent_rx.is_some() || self.paginating()
    }

    pub fn paginating(&self) -> bool {
        self.pages.as_ref().is_some_and(|p| !p.is_complete())
    }

    pub fn on_idle(&mut self, text: &mut TextRenderer) -> bool {
        let Some(pages) = self.pages.as_mut().filter(|p| !p.is_complete()) else { return false };
        let had_next = self.pager.page + 1 < pages.pages().len();
        if text.paginate_styled_step(pages).is_err() {
            self.pages = None;
            self.pager.set(0, 1);
            return true;
        }
        self.pager.set(self.pager.page, pages.pages().len());
        self.pager.incomplete = !pages.is_complete();
        pages.is_complete() || (!had_next && self.pager.page + 1 < pages.pages().len())
    }

    fn effective_card_height(&self, t: &Theme) -> i32 {
        let s = self.screen;
        if self.keyboard.visible {
            let max_h = (self.keyboard.rect().y - s.y - t.mm(2.0)).max(t.mm(38.0));
            return max_h.min(s.h * 55 / 100);
        }
        let pct = i32::from(self.config.card_height_pct.clamp(20, 100));
        let top_clear = if self.config.needs_fullscreen_close() { t.mm(7.5) } else { 0 };
        let max_h = (s.h - top_clear).max(t.mm(35.0));
        (s.h * pct / 100).clamp(t.mm(30.0), max_h)
    }

    fn place(&mut self, t: &Theme) {
        let s = self.screen;
        let style = self.config.style;
        let side_m = match style {
            PopupStyle::Classic => t.mm(2.5),
            PopupStyle::Kobo | PopupStyle::KoboCompact => t.mm(1.5),
            PopupStyle::Kindle => 0,
        };
        let bottom_m = match style {
            PopupStyle::Classic => t.mm(2.5),
            PopupStyle::Kobo | PopupStyle::KoboCompact => t.mm(1.5),
            PopupStyle::Kindle => 0,
        };
        let top_clear = if self.config.needs_fullscreen_close() { t.mm(7.5) } else { bottom_m };

        let card_w = (s.w - 2 * side_m).max(t.mm(40.0));
        let card_h = self.effective_card_height(t);
        let card_x = s.x + side_m;

        let place_top;
        let card_y = if self.keyboard.visible {
            place_top = true;
            s.y + top_clear
        } else {
            match self.config.effective_position() {
                PopupPosition::ScreenEdge => {
                    place_top = self.word_rect.is_some_and(|w| w.center().y >= s.center().y);
                    if place_top { s.y + top_clear } else { s.bottom() - bottom_m - card_h }
                }
                PopupPosition::NearWord => {
                    if let Some(w) = self.word_rect {
                        let gap = t.mm(3.0);
                        let below = w.bottom() + gap;
                        let above = w.y - gap - card_h;
                        if below + card_h <= s.bottom() - bottom_m {
                            place_top = false;
                            below
                        } else if above >= s.y + top_clear {
                            place_top = true;
                            above
                        } else {
                            place_top = w.center().y >= s.center().y;
                            if place_top { s.y + top_clear } else { s.bottom() - bottom_m - card_h }
                        }
                    } else {
                        place_top = false;
                        s.bottom() - bottom_m - card_h
                    }
                }
            }
        };
        self.card_rect = Rect::new(card_x, card_y, card_w, card_h);

        let pad_x = t.mm(if style == PopupStyle::Classic { 4.2 } else { 4.6 });
        let pad_top = t.mm(if style == PopupStyle::Kindle { 3.0 } else { 2.2 });
        let pad_bot = t.mm(1.6);
        let inner = Rect::new(
            self.card_rect.x + pad_x,
            self.card_rect.y + pad_top,
            (self.card_rect.w - 2 * pad_x).max(1),
            (self.card_rect.h - pad_top - pad_bot).max(1),
        );

        let mut y = inner.y;

        // 1. Cascade breadcrumb strip (when depth >= 1). Do NOT clear `self.crumbs`
        // here; `draw()` rebuilds clickable crumb rects when `crumb_rect.h > 0`,
        // so taps never race with `place()`.
        if !self.history.is_empty() {
            let crumb_h = t.mm(5.6);
            self.crumb_rect = Rect::new(inner.x, y, inner.w, crumb_h);
            y = self.crumb_rect.bottom() + t.mm(1.0);
        } else {
            self.crumbs.clear();
            self.crumb_rect = Rect::default();
        }

        // Visible actions (filtering XRay if book has no X-Ray cache).
        let actions: Vec<FloatAction> =
            self.config.visible_actions().into_iter().filter(|a| *a != FloatAction::XRay || self.has_xray).collect();

        // 2. Header row (headword, close button at >=85% or always compact, and header buttons in KoboCompact).
        let show_close =
            self.config.needs_fullscreen_close() || matches!(style, PopupStyle::Classic | PopupStyle::Kindle);
        let close_side = if show_close { t.mm(8.0) } else { 0 };
        let header_h = if style == PopupStyle::Kindle {
            t.mm((f32::from(self.config.kindle_top_bar_h) * 0.17).clamp(6.5, 11.0))
        } else if style == PopupStyle::KoboCompact {
            t.mm(9.0)
        } else {
            t.mm(7.6)
        };
        self.header_rect = Rect::new(inner.x, y, inner.w, header_h);
        if show_close {
            self.close_btn.place(Rect::new(
                inner.right() - close_side,
                self.header_rect.center().y - close_side / 2,
                close_side,
                close_side,
            ));
        } else {
            self.close_btn.place(Rect::default());
        }
        y = self.header_rect.bottom();

        // 3. Dictionary name / counter line (Classic: under headword; Kobo/Kindle: at bottom above footer).
        let meta_h = t.mm(5.4);
        if style == PopupStyle::Classic {
            self.meta_rect = Rect::new(inner.x, y + t.mm(0.5), inner.w, meta_h);
            y = self.meta_rect.bottom() + t.mm(1.2);
        } else {
            y += t.mm(1.2);
        }

        // 4. Footer actions (or header actions in KoboCompact), preserving any
        // active `Press` state on existing action slots so taps/long-presses work!
        let mut bottom = inner.bottom();
        let prev_slots = std::mem::take(&mut self.action_slots);
        let take_press =
            |act: FloatAction| prev_slots.iter().find(|s| s.action == act).map(|s| s.press).unwrap_or_default();
        if style == PopupStyle::KoboCompact {
            self.footer_rect = Rect::default();
            if !actions.is_empty() {
                let right_edge = if show_close { self.close_btn.rect().x - t.mm(1.0) } else { inner.right() };
                let head_min = (inner.w * 28 / 100).max(t.mm(20.0));
                let avail_w = (right_edge - (inner.x + head_min)).max(t.mm(12.0));
                let n = actions.len() as i32;
                let gap = if n > 5 { t.mm(0.6) } else { t.mm(1.0) };
                let max_btn = t.mm(7.8);
                let min_btn = t.mm(5.4);
                let fit_w = ((avail_w - (n - 1) * gap) / n).clamp(min_btn, max_btn);
                let max_btns = ((avail_w + gap) / (fit_w + gap)).max(1) as usize;
                let shown: Vec<FloatAction> = actions.into_iter().take(max_btns).collect();
                let total_w = shown.len() as i32 * fit_w + (shown.len().saturating_sub(1) as i32) * gap;
                let mut bx = (right_edge - total_w).max(inner.x + head_min);
                for a in shown {
                    let r = Rect::new(bx, self.header_rect.y, fit_w, self.header_rect.h);
                    self.action_slots.push(ActionSlot { action: a, rect: r, press: take_press(a) });
                    bx += fit_w + gap;
                }
            }
        } else if !actions.is_empty() {
            let foot_h = if style == PopupStyle::Kindle {
                t.mm((f32::from(self.config.kindle_bottom_bar_h) * 0.17).clamp(7.0, 11.0))
            } else if style == PopupStyle::Kobo {
                t.mm(8.0)
            } else {
                t.mm(9.2)
            };
            self.footer_rect = Rect::new(inner.x, bottom - foot_h, inner.w, foot_h);
            bottom = self.footer_rect.y - t.mm(1.2);

            if style == PopupStyle::Kobo {
                let btn_w = t.mm(9.0);
                let gap = t.mm(2.0);
                let mut bx = self.footer_rect.x;
                for a in actions {
                    if bx + btn_w > self.footer_rect.right() {
                        break;
                    }
                    let r = Rect::new(bx, self.footer_rect.y, btn_w, self.footer_rect.h);
                    self.action_slots.push(ActionSlot { action: a, rect: r, press: take_press(a) });
                    bx += btn_w + gap;
                }
            } else {
                let n = actions.len() as i32;
                let slot_w = (self.footer_rect.w / n).max(1);
                for (i, a) in actions.into_iter().enumerate() {
                    let x = self.footer_rect.x + i as i32 * slot_w;
                    let w = if i + 1 == n as usize { self.footer_rect.right() - x } else { slot_w };
                    let r = Rect::new(x, self.footer_rect.y, w, self.footer_rect.h);
                    self.action_slots.push(ActionSlot { action: a, rect: r, press: take_press(a) });
                }
            }
        } else {
            self.footer_rect = Rect::default();
        }

        // Bottom citation line for Kobo / KoboCompact / Kindle.
        if style != PopupStyle::Classic {
            self.meta_rect = Rect::new(inner.x, bottom - meta_h, inner.w, meta_h);
            bottom = self.meta_rect.y - t.mm(1.0);
        }

        // Edit row inside body if editing query.
        if let ModalView::EditQuery { allow_find } = self.modal {
            let row_h = t.target;
            let gap = t.mm(1.6);
            let btn_w = t.mm(20.0).min(inner.w / 4);
            let find_w = if allow_find { t.mm(22.0).min(inner.w / 4) } else { 0 };
            let field_w = (inner.w - btn_w - gap - if allow_find { find_w + gap } else { 0 }).max(t.mm(24.0));
            self.field.place(Rect::new(inner.x, y, field_w, row_h));
            let mut bx = inner.x + field_w + gap;
            if allow_find {
                self.find_btn.place(Rect::new(bx, y, find_w, row_h), t);
                bx += find_w + gap;
            } else {
                self.find_btn.place(Rect::default(), t);
            }
            self.lookup_btn.place(Rect::new(bx, y, btn_w, row_h), t);
            y += row_h + t.mm(1.5);
        }

        // Pager row (only reserves space when paged).
        let pager_h = t.mm(6.4);
        let pager_rect = Rect::new(inner.x, bottom - pager_h, inner.w, pager_h);
        self.pager.place(pager_rect, t);
        let body_bottom = if self.paged && self.modal == ModalView::None { pager_rect.y - t.mm(0.8) } else { bottom };
        self.body_rect = Rect::new(inner.x, y, inner.w, (body_bottom - y).max(1));

        if matches!(self.modal, ModalView::DictPicker | ModalView::HistoryList) {
            self.modal_list.place(self.body_rect, t.target, t.mm(2.0));
        }
        if let Some(picker) = &mut self.style_picker {
            let area = if self.footer_rect.h > 0 { self.footer_rect } else { self.body_rect };
            picker.place(t, area);
        }

        // Paired small selection menu on the opposite side of the selected word.
        // Never reconstruct it while it is already placed (doing so wipes its
        // active `Press` / `StylePicker` state!).
        if self.config.paired_small_menu_allowed()
            && self.modal == ModalView::None
            && !self.keyboard.visible
            && self.history.is_empty()
            && let Some(word_r) = self.word_rect
        {
            if self.small_menu.is_none() {
                let menu_above = !place_top;
                self.small_menu = FloatActionMenu::placed_avoiding(
                    t,
                    self.screen,
                    word_r,
                    self.card_rect,
                    menu_above,
                    &self.config.small_menu_buttons,
                    self.config.border_thickness,
                    self.config.border_gray(),
                    self.has_xray,
                );
            }
        } else {
            self.small_menu = None;
        }
    }

    fn prose_theme(&self, t: &Theme) -> Theme {
        let want = i32::from(self.config.font_size_pt).clamp(6, 18);
        let fits = |pt: &i32| t.with_dictionary_size(*pt).dictionary_headword.line_height() <= self.body_rect.h as f32;
        let pt = (6..=want).rev().find(fits).unwrap_or(6);
        t.with_dictionary_size(pt)
    }

    fn status_text(&self) -> String {
        match self.tabs.current() {
            Tab::Dictionary => {
                let dict_name = self
                    .catalog
                    .iter()
                    .find(|d| Some(&d.id) == self.selected.as_ref())
                    .map(|d| d.name.as_str())
                    .unwrap_or("Dictionary");
                let n = self.matches.len();
                let counter = match self.matches.iter().position(|m| Some(&m.dictionary) == self.selected.as_ref()) {
                    Some(i) => format!("{}/{}", i + 1, n),
                    None if self.pending || !self.complete => "Searching…".to_owned(),
                    None => "No results".to_owned(),
                };
                format!("{dict_name} · {counter}")
            }
            Tab::Wikipedia => format!("Wikipedia ({})", self.tabs.languages().wikipedia.code().to_uppercase()),
            Tab::Translate => {
                let tgt = self.tabs.languages().target.unwrap_or("?");
                format!("Translate → {}", tgt.to_uppercase())
            }
        }
    }

    fn poll_replies(&mut self, wait: bool) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.adjacent_rx
            && let Ok(word) = rx.try_recv()
        {
            self.adjacent_rx = None;
            if let Some(word) = word {
                self.banner = None;
                self.replace_query(word, None);
                changed = true;
            } else {
                self.banner = Some("No adjacent headword in this dictionary".to_owned());
                changed = true;
            }
        }
        let mut reply =
            if wait { self.worker.receive_wait(std::time::Duration::from_millis(80)) } else { self.worker.receive() };
        while let Some(r) = reply {
            self.apply_reply(r);
            changed = true;
            reply = self.worker.receive();
        }
        if self.tabs.receive() {
            if self.tabs.current() != Tab::Dictionary {
                self.pages = None;
            }
            changed = true;
        }
        changed
    }

    fn apply_reply(&mut self, reply: Reply) {
        if reply.id != self.request {
            return;
        }
        self.catalog = reply.dictionaries;
        self.matches = reply.matches;
        self.complete = reply.complete;
        if let Some(state) = reply.state {
            self.selected = reply.selected;
            self.state = state;
            self.pending = false;
            self.pages = None;
            if self.config.auto_save_lookups && matches!(self.state, State::Definition { .. }) && !self.query.is_empty()
            {
                let mut wr = crate::zen::word_review::WordReviewStore::load(&self.store);
                let hw = self.resolved_headword();
                let ctx = self.context_snippet();
                if wr.record_word(&hw, ctx.as_deref(), "", "", "", crate::update::unix_now()).is_some() {
                    wr.save(&self.store);
                }
            }
        } else if self.complete && self.matches.is_empty() {
            self.pending = false;
            self.state = State::NoResult;
            self.pages = None;
        }
    }

    fn start_lookup(&mut self, query: String, context: Option<ContextWindow>) {
        self.query = query.clone();
        self.context = context.clone();
        self.tabs.show(Tab::Dictionary);
        self.matches.clear();
        self.selected = None;
        self.state = State::NoResult;
        self.pending = true;
        self.complete = false;
        self.pages = None;
        self.pager.set(0, 1);
        self.paged = false;
        self.modal = ModalView::None;
        self.keyboard.visible = false;
        self.field = TextField::new("Word or phrase");
        self.field.edit(&TextInput::Insert(one_line(&query)));
        self.request = self.worker.lookup_context(query.clone(), false, self.selection.clone(), context);
        LookupHistory::record(&self.store, &query);
    }

    fn replace_query(&mut self, query: String, context: Option<ContextWindow>) {
        let _ = self.tabs.take_replies();
        self.start_lookup(query, context);
    }

    /// Cascade lookup: pushes the current card onto `history` (sliding window
    /// capped at `CASCADE_MAX_DEPTH`) and opens `word` in place.
    pub fn cascade_lookup(&mut self, word: String, context: Option<ContextWindow>) {
        let step = CascadeStep {
            query: self.query.clone(),
            tab: self.tabs.current(),
            page: self.pager.page,
            selected: self.selected.clone(),
            matches: self.matches.clone(),
            state: self.state.clone(),
            online: self.tabs.take_replies(),
        };
        self.history.push(step);
        while self.history.len() > CASCADE_MAX_DEPTH {
            self.history.remove(0);
            self.dropped_older = true;
        }
        self.banner = None;
        self.start_lookup(word, context);
    }

    /// Jumps back to `history[idx]` (popping everything after it).
    pub fn pop_to_history(&mut self, idx: usize) {
        if idx >= self.history.len() {
            return;
        }
        self.history.truncate(idx + 1);
        let Some(step) = self.history.pop() else { return };
        if self.history.is_empty() {
            self.dropped_older = false;
        }
        self.query = step.query;
        self.matches = step.matches;
        self.selected = step.selected;
        self.state = step.state;
        self.pending = false;
        self.complete = true;
        self.tabs.restore(step.tab, step.online);
        self.pages = None;
        self.restore_page = Some(step.page);
        self.modal = ModalView::None;
        self.keyboard.visible = false;
        self.banner = None;
    }

    fn switch_dict(&mut self, index: usize) {
        if index >= self.matches.len() {
            return;
        }
        let id = self.matches[index].dictionary.clone();
        if self.selected.as_deref() == Some(id.as_str()) && !self.pending {
            return;
        }
        self.selected = Some(id.clone());
        self.pending = true;
        self.pages = None;
        self.pager.set(0, 1);
        self.worker.open(&id);
    }

    fn cycle_dict(&mut self, delta: isize) -> bool {
        if self.matches.len() <= 1 {
            return false;
        }
        let cur = self.matches.iter().position(|m| Some(&m.dictionary) == self.selected.as_ref()).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(self.matches.len() as isize) as usize;
        self.switch_dict(next);
        true
    }

    fn jump_dict_end(&mut self, first: bool) {
        if self.matches.is_empty() {
            return;
        }
        let idx = if first { 0 } else { self.matches.len() - 1 };
        self.switch_dict(idx);
    }

    fn open_dict_picker(&mut self, t: &Theme) {
        if self.matches.is_empty() {
            return;
        }
        let rows: Vec<Row> = self
            .matches
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let name = self
                    .catalog
                    .iter()
                    .find(|d| d.id == m.dictionary)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| m.dictionary.clone());
                let mut row = Row::new(name).value(format!("{}/{}", i + 1, self.matches.len()));
                if Some(&m.dictionary) == self.selected.as_ref() {
                    row = row.check();
                }
                row
            })
            .collect();
        self.modal = ModalView::DictPicker;
        self.modal_list = List::new(rows);
        self.place(t);
    }

    fn open_history_list(&mut self, t: &Theme) {
        self.history_words = LookupHistory::load(&self.store).words;
        let rows: Vec<Row> = if self.history_words.is_empty() {
            vec![Row::new("No lookup history yet").dim()]
        } else {
            self.history_words.iter().map(|w| Row::new(w).icon(Icon::Search)).collect()
        };
        self.modal = ModalView::HistoryList;
        self.modal_list = List::new(rows);
        self.place(t);
    }

    fn open_edit_query(&mut self, prefill: bool, allow_find: bool, t: &Theme) {
        self.field = TextField::new("Word or phrase");
        if prefill {
            self.field.edit(&TextInput::Insert(one_line(self.shown_query())));
        }
        self.field.focused = true;
        self.keyboard.visible = true;
        self.modal = ModalView::EditQuery { allow_find };
        self.place(t);
    }

    fn find_in_definition(&mut self) {
        let needle = self.field.value().trim().to_lowercase();
        self.modal = ModalView::None;
        self.keyboard.visible = false;
        if needle.is_empty() {
            return;
        }
        if let Some(pages) = &self.pages {
            for (page_idx, page) in pages.pages().iter().enumerate() {
                let hit =
                    page.paragraphs.iter().any(|pp| pages.piece(pp.paragraph).text.to_lowercase().contains(&needle));
                if hit {
                    self.pager.set(page_idx, pages.pages().len());
                    self.banner = Some(format!("Found \"{needle}\" on page {}", page_idx + 1));
                    return;
                }
            }
        }
        self.banner = Some(format!("\"{needle}\" not found in this definition"));
    }

    fn paginate(&mut self, cx: &mut DrawCx) {
        let t = cx.theme;
        if let Some(pages) = &self.pages
            && pages.size() != (self.body_rect.w, self.body_rect.h)
        {
            self.pages = None;
        }
        if self.pages.is_some() {
            return;
        }
        let prose = self.prose_theme(t);
        let mut blocks: Vec<StyledBlock> = if self.tabs.current() == Tab::Dictionary {
            let mut b = dictionary_content(&self.state, self.pending, false, &[], false, &prose, self.l10n);
            if self.config.style == PopupStyle::Kindle {
                // Kindle style italicizes definition body lines cleanly while
                // preserving Sorted + Disjoint + Nonempty StyledSpan invariants.
                for blk in &mut b {
                    if let StyledBlock::Paragraph(p) = blk
                        && !p.inert
                        && !p.text.is_empty()
                    {
                        p.spans = italicize_spans(p.text.len(), std::mem::take(&mut p.spans));
                    }
                }
            }
            b
        } else {
            self.tabs.content(&prose, self.l10n)
        };
        if let Some(note) = &self.banner {
            blocks.insert(0, plain_block(note.clone(), t.small.gray(INK2), true));
        }
        let target = self.restore_page.take().unwrap_or(0);
        let paginated_res = StyledPagination::new(blocks.clone(), self.body_rect.w, self.body_rect.h).or_else(|_| {
            // Defensive fallback: strip inline spans so malformed dictionary markup can never leave the card blank.
            let plain: Vec<StyledBlock> = blocks
                .into_iter()
                .map(|blk| match blk {
                    StyledBlock::Paragraph(mut p) => {
                        p.spans.clear();
                        StyledBlock::Paragraph(p)
                    }
                    other => other,
                })
                .collect();
            StyledPagination::new(plain, self.body_rect.w.max(1), self.body_rect.h.max(1))
        });
        if let Ok(mut paginated) = paginated_res {
            if cx.text.paginate_styled_until(&mut paginated, target + 1).is_err() {
                return;
            }
            let total = paginated.pages().len().max(1);
            let now_paged = total > 1 || !paginated.is_complete();
            if now_paged != self.paged {
                let prev_paged = self.paged;
                self.paged = now_paged;
                self.place(t);
                if paginated.repage(self.body_rect.h).is_ok() {
                    let _ = cx.text.paginate_styled_until(&mut paginated, target + 1);
                } else {
                    // Revert to unpaged height rather than keeping a mismatched pagination.
                    self.paged = prev_paged;
                    self.place(t);
                }
            }
            let final_total = paginated.pages().len().max(1);
            self.pager.set(target.min(final_total - 1), final_total);
            self.pager.incomplete = !paginated.is_complete();
            self.pages = Some(paginated);
        }
    }

    fn resolve_word_tap(&mut self, cx: &mut DrawCx) -> bool {
        let Some(press) = &mut self.word_press else { return false };
        if press.hit.is_none() {
            press.hit = Some(self.pages.as_mut().and_then(|pages| {
                cx.text.hit_test_styled_page(pages, self.pager.page, self.body_rect, press.at, cx.theme.mm(2.0))
            }));
        }
        if press.released {
            let hit = press.hit.take().flatten();
            self.word_press = None;
            if let Some(hit) = hit {
                self.cascade_lookup(hit.query, hit.context);
                return true;
            }
        }
        false
    }

    pub fn draw(&mut self, cx: &mut DrawCx) {
        let wait = self.first_frame;
        self.first_frame = false;
        self.poll_replies(wait);
        self.place(cx.theme);
        if self.resolve_word_tap(cx) {
            self.place(cx.theme);
        }
        if self.modal == ModalView::None {
            self.paginate(cx);
        }

        let t = cx.theme;
        let style = self.config.style;
        let radius = if style == PopupStyle::Classic { t.mm(3.5) as f32 } else { 0.0 };
        let border_px = i32::from(self.config.border_thickness);
        let border_gray = self.config.border_gray();

        // Card fill & border.
        if style == PopupStyle::Classic {
            cx.canvas.fill_rounded_rect(self.card_rect.moved(t.mm(0.8), t.mm(0.8)), radius, cx.shadow_gray());
        }
        cx.canvas.fill_rounded_rect(self.card_rect, radius, PAPER);
        if border_px > 0 {
            if style == PopupStyle::Kindle {
                // Kindle style draws a single edge rule (top if anchored bottom, bottom if anchored top).
                let rule_y = if self.card_rect.y <= self.screen.center().y {
                    self.card_rect.bottom() - border_px
                } else {
                    self.card_rect.y
                };
                cx.fill(Rect::new(self.card_rect.x, rule_y, self.card_rect.w, border_px), border_gray);
            } else if radius > 0.0 {
                cx.canvas.stroke_rounded_rect(self.card_rect, radius, border_px as f32, border_gray);
            } else {
                cx.canvas.stroke_rounded_rect(self.card_rect, 0.0, border_px as f32, border_gray);
            }
        }

        // 1. Clickable cascade breadcrumb strip.
        if self.crumb_rect.h > 0 {
            self.crumbs.clear();
            let mut x = self.crumb_rect.x;
            let arrow = " → ";
            let arrow_w = cx.text.width(arrow, t.caption).ceil() as i32;
            if self.dropped_older {
                let ell = "…";
                let ew = cx.text.width(ell, t.caption).ceil() as i32 + 2;
                cx.line(
                    ell,
                    t.caption.gray(INK2),
                    Rect::new(x, self.crumb_rect.y, ew, self.crumb_rect.h),
                    HAlign::Left,
                );
                x += ew;
                cx.line(
                    arrow,
                    t.caption.gray(INK3),
                    Rect::new(x, self.crumb_rect.y, arrow_w, self.crumb_rect.h),
                    HAlign::Left,
                );
                x += arrow_w;
            }
            for (idx, step) in self.history.iter().enumerate() {
                let lbl = one_line(&step.query);
                let w = (cx.text.width(&lbl, t.caption).ceil() as i32 + t.mm(1.2)).min(self.crumb_rect.w / 3);
                if x + w > self.crumb_rect.right() - t.mm(12.0) {
                    break;
                }
                let r = Rect::new(x, self.crumb_rect.y, w, self.crumb_rect.h);
                cx.line(&lbl, t.caption.gray(INK2), r, HAlign::Left);
                self.crumbs.push((Some(idx), r, lbl));
                x += w;
                cx.line(
                    arrow,
                    t.caption.gray(INK3),
                    Rect::new(x, self.crumb_rect.y, arrow_w, self.crumb_rect.h),
                    HAlign::Left,
                );
                x += arrow_w;
            }
            let cur = one_line(self.shown_query());
            let rem = (self.crumb_rect.right() - x).max(1);
            cx.line(
                &cur,
                t.caption.weight(Weight::SemiBold),
                Rect::new(x, self.crumb_rect.y, rem, self.crumb_rect.h),
                HAlign::Left,
            );
            cx.fill(Rect::new(self.crumb_rect.x, self.crumb_rect.bottom(), self.crumb_rect.w, t.hairline), LINE);
        }

        // 2. Headword header.
        let head_right = if style == PopupStyle::KoboCompact && !self.action_slots.is_empty() {
            self.action_slots[0].rect.x - t.mm(1.5)
        } else if self.close_btn.rect().w > 0 {
            self.close_btn.rect().x - t.mm(1.0)
        } else {
            self.header_rect.right()
        };
        let head_w = (head_right - self.header_rect.x).max(1);
        let head_r = Rect::new(self.header_rect.x, self.header_rect.y, head_w, self.header_rect.h);
        let head_style = match style {
            PopupStyle::Kobo | PopupStyle::KoboCompact => t.heading.weight(Weight::SemiBold),
            PopupStyle::Kindle => t.body.weight(Weight::SemiBold),
            PopupStyle::Classic => t.dictionary_headword,
        };
        let head_text = if matches!(style, PopupStyle::Kobo | PopupStyle::KoboCompact) && !self.matches.is_empty() {
            let idx =
                self.matches.iter().position(|m| Some(&m.dictionary) == self.selected.as_ref()).map_or(1, |i| i + 1);
            format!("{} ({}/{})", one_line(self.shown_query()), idx, self.matches.len())
        } else {
            one_line(self.shown_query())
        };
        cx.line(&head_text, head_style, head_r, HAlign::Left);
        if self.close_btn.rect().w > 0 {
            self.close_btn.draw(cx);
        }

        // 3. Metadata / dictionary citation bar.
        let status = self.status_text();
        let meta_style = match style {
            PopupStyle::Classic => t.caption.gray(INK2),
            PopupStyle::Kobo | PopupStyle::KoboCompact => t.caption.gray(INK2),
            PopupStyle::Kindle => t.caption.gray(INK2),
        };
        if style == PopupStyle::Kindle {
            cx.fill(Rect::new(self.meta_rect.x, self.meta_rect.y, self.meta_rect.w, t.hairline), LINE);
        }
        let meta_label = if style == PopupStyle::Classic { status.to_uppercase() } else { status };
        cx.line(&meta_label, meta_style, self.meta_rect, HAlign::Left);
        if matches!(style, PopupStyle::Classic | PopupStyle::Kobo | PopupStyle::KoboCompact) {
            let div_y = if style == PopupStyle::Classic { self.meta_rect.bottom() } else { self.header_rect.bottom() };
            cx.fill(Rect::new(self.header_rect.x, div_y, self.header_rect.w, t.hairline), LINE);
        }

        // 4. Body or sub-modal.
        let clip = self.body_rect.inset(-t.mm(0.5).max(2));
        match self.modal {
            ModalView::DictPicker | ModalView::HistoryList => {
                self.modal_list.draw(cx);
            }
            ModalView::EditQuery { allow_find } => {
                self.field.draw(cx);
                if allow_find {
                    self.find_btn.draw(cx);
                }
                self.lookup_btn.draw(cx);
                if let Some(pages) = &mut self.pages {
                    let _ =
                        cx.text.draw_styled_page(cx.canvas, pages, self.pager.page, self.body_rect, clip, t.hairline);
                }
            }
            ModalView::None => {
                if let Some(pages) = &mut self.pages {
                    let _ =
                        cx.text.draw_styled_page(cx.canvas, pages, self.pager.page, self.body_rect, clip, t.hairline);
                }
                if self.paged {
                    self.pager.draw(cx);
                }
            }
        }

        // 5. Action buttons (footer or KoboCompact header) or StylePicker.
        if let Some(picker) = &self.style_picker {
            picker.draw(cx);
        } else {
            if self.footer_rect.h > 0 {
                cx.fill(Rect::new(self.footer_rect.x, self.footer_rect.y, self.footer_rect.w, t.hairline), LINE);
            }
            let icon_only = matches!(style, PopupStyle::Kobo | PopupStyle::KoboCompact)
                || (style == PopupStyle::Kindle && self.config.kindle_tab_icons)
                || self.action_slots.len() >= 6;
            for (i, slot) in self.action_slots.iter().enumerate() {
                let pressed = slot.press.is_down();
                let fg = if pressed {
                    cx.canvas.fill_rounded_rect(slot.rect.inset(1), t.radius, INK_FILL);
                    cx.hint(slot.rect, RefreshMode::Fast);
                    PAPER
                } else {
                    INK
                };
                if i > 0 && matches!(style, PopupStyle::Classic | PopupStyle::Kindle) {
                    cx.fill(Rect::new(slot.rect.x, slot.rect.y + t.mm(1.2), t.hairline, slot.rect.h - t.mm(2.4)), LINE);
                }
                let icon = self.config.action_icon(slot.action);
                if icon_only {
                    cx.icon(icon, slot.rect, t.icon_small, fg);
                } else {
                    let lbl = self.config.action_label(slot.action);
                    let st = crate::ui::widgets::button::shrink_to_fit(
                        cx.text,
                        lbl,
                        t.caption.weight(Weight::SemiBold),
                        slot.rect.w - t.mm(1.0),
                    );
                    let icon_r = Rect::new(slot.rect.x, slot.rect.y + t.mm(0.8), slot.rect.w, t.icon_small);
                    cx.icon(icon, icon_r, t.icon_small, fg);
                    let txt_r = Rect::new(
                        slot.rect.x + 2,
                        icon_r.bottom(),
                        slot.rect.w - 4,
                        (slot.rect.bottom() - icon_r.bottom()).max(1),
                    );
                    cx.line(lbl, st.gray(fg), txt_r, HAlign::Center);
                }
            }
        }

        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
        if let Some(menu) = &self.small_menu {
            menu.draw(cx);
        }
    }

    pub fn on_key(&mut self, key: KeyAction, t: &Theme) -> bool {
        if self.keyboard.visible {
            return false;
        }
        if matches!(self.modal, ModalView::DictPicker | ModalView::HistoryList) {
            let pages = self.modal_list.paging().pages();
            if pages <= 1 {
                return false;
            }
            let next_page = match key {
                KeyAction::PageNext => (self.modal_list.page + 1).min(pages - 1),
                KeyAction::PagePrev => self.modal_list.page.saturating_sub(1),
            };
            if next_page != self.modal_list.page {
                self.modal_list.page = next_page;
                return true;
            }
            return false;
        }
        match key {
            KeyAction::PageNext => {
                if self.pager.page + 1 < self.pager.pages {
                    self.pager.set(self.pager.page + 1, self.pager.pages);
                    return true;
                }
                // FloatDict boundary flow: PgFwd at end of definition moves to next dictionary!
                if self.tabs.current() == Tab::Dictionary && self.cycle_dict(1) {
                    self.place(t);
                    return true;
                }
                false
            }
            KeyAction::PagePrev => {
                if self.pager.page > 0 {
                    self.pager.set(self.pager.page - 1, self.pager.pages);
                    return true;
                }
                // FloatDict boundary flow: PgBack at top of definition moves to previous dictionary!
                if self.tabs.current() == Tab::Dictionary && self.cycle_dict(-1) {
                    self.place(t);
                    return true;
                }
                false
            }
        }
    }

    pub fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if !self.keyboard.visible {
            return false;
        }
        match input {
            TextInput::Submit => {
                let q = self.field.value().trim().to_owned();
                self.keyboard.visible = false;
                self.modal = ModalView::None;
                if !q.is_empty() {
                    self.replace_query(q, None);
                }
            }
            TextInput::Dismiss => {
                self.keyboard.visible = false;
                self.modal = ModalView::None;
            }
            _ => {
                self.field.edit(input);
            }
        }
        self.place(cx.theme);
        cx.redraw();
        true
    }

    pub fn on_background(&mut self, cx: &mut EventCx) {
        if self.poll_replies(false) {
            self.place(cx.theme);
            cx.redraw();
        }
    }

    pub fn on_gesture(&mut self, g: &Gesture, cx: &mut EventCx) -> Option<FloatDictEvent> {
        let t = cx.theme;
        self.place(t);

        // 1. Style picker intercepts until pick or outside tap.
        if let Some(picker) = &mut self.style_picker {
            let picked = picker.on_gesture(g)?;
            self.style_picker = None;
            cx.redraw();
            return match picked {
                Picked::Mark(m) => Some(FloatDictEvent::HighlightAs(m)),
                Picked::Close => None,
            };
        }

        // 2. Paired small selection menu receives touches inside its own rect.
        if let Some(menu) = &mut self.small_menu {
            let in_menu = menu.rect().contains(g.pos());
            if in_menu || menu.is_tracking() {
                let ev = menu.on_gesture(g);
                cx.redraw();
                if let Some(act) = ev {
                    return self.handle_small_action(act, cx);
                }
                return None;
            }
        }

        // 3. Keyboard input.
        if self.keyboard.visible {
            if let Some(input) = self.keyboard.on_gesture_inside(g, t) {
                if let Some(input) = input {
                    self.on_text_input(&input, cx);
                }
                return None;
            }
            if self.lookup_btn.on_gesture(g) {
                self.on_text_input(&TextInput::Submit, cx);
                return None;
            }
            if self.find_btn.rect().w > 0 && self.find_btn.on_gesture(g) {
                self.find_in_definition();
                self.place(t);
                cx.redraw();
                return None;
            }
            if self.close_btn.rect().w > 0 && self.close_btn.on_gesture(g) {
                return Some(FloatDictEvent::Close);
            }
            if !self.field.on_gesture(g) && matches!(g, Gesture::Tap(_)) {
                self.on_text_input(&TextInput::Dismiss, cx);
            }
            return None;
        }

        // 4. Outside tap closes the card (or closes sub-modal first).
        if let Gesture::Down(p) = *g {
            self.outside_down = !self.card_rect.contains(p);
        }
        if self.outside_down {
            if g.ends_touch() {
                self.outside_down = false;
                if self.modal != ModalView::None {
                    self.modal = ModalView::None;
                    self.place(t);
                    cx.redraw();
                    return None;
                }
                return Some(FloatDictEvent::Close);
            }
            return None;
        }

        // 5. Bidirectional swipe-to-dismiss on near-fullscreen cards (>=85% height).
        if self.config.needs_fullscreen_close()
            && self.modal == ModalView::None
            && matches!(g, Gesture::Swipe { dir: Direction::Up | Direction::Down, .. })
        {
            return Some(FloatDictEvent::Close);
        }

        // 6. Close button.
        if self.close_btn.rect().w > 0 && self.close_btn.on_gesture(g) {
            if self.modal != ModalView::None {
                self.modal = ModalView::None;
                self.place(t);
                cx.redraw();
                return None;
            }
            return Some(FloatDictEvent::Close);
        }

        // 7. Clickable cascade breadcrumb.
        if self.crumb_rect.h > 0
            && matches!(
                self.crumb_press.on_gesture(g, self.crumb_rect),
                Some(PressEvent::Tap | PressEvent::LongPressEnd)
            )
        {
            let p = g.pos();
            if let Some((Some(idx), _, _)) = self.crumbs.iter().find(|(_, r, _)| r.contains(p)) {
                let idx = *idx;
                self.pop_to_history(idx);
                self.place(t);
                cx.redraw();
                return None;
            } else if !self.history.is_empty() {
                let last = self.history.len() - 1;
                self.pop_to_history(last);
                self.place(t);
                cx.redraw();
                return None;
            }
        }

        // 8. Sub-modal list taps (DictPicker / HistoryList).
        match self.modal {
            ModalView::DictPicker => {
                if let Some(ListEvent::Tapped(i)) = self.modal_list.on_gesture(g) {
                    self.modal = ModalView::None;
                    self.switch_dict(i);
                    self.place(t);
                    cx.redraw();
                }
                return None;
            }
            ModalView::HistoryList => {
                if let Some(ListEvent::Tapped(i)) = self.modal_list.on_gesture(g)
                    && let Some(word) = self.history_words.get(i).cloned()
                {
                    self.modal = ModalView::None;
                    self.replace_query(word, None);
                    self.place(t);
                    cx.redraw();
                }
                return None;
            }
            _ => {}
        }

        // 9. Tapping dictionary citation / counter opens dictionary picker (long-press opens Dictionaries).
        if self.tabs.current() == Tab::Dictionary {
            match self.meta_press.on_gesture(g, self.meta_rect) {
                Some(PressEvent::LongPress) => return Some(FloatDictEvent::OpenDictionaries),
                Some(PressEvent::Tap | PressEvent::LongPressEnd) => {
                    self.open_dict_picker(t);
                    cx.redraw();
                    return None;
                }
                None => {}
            }
        }

        // 10. Action buttons (footer or KoboCompact header).
        let mut fired: Option<(FloatAction, bool)> = None;
        for slot in &mut self.action_slots {
            match slot.press.on_gesture(g, slot.rect) {
                Some(PressEvent::LongPress)
                    if matches!(slot.action, FloatAction::Highlight | FloatAction::NavPrev | FloatAction::NavNext) =>
                {
                    slot.press = Press::default();
                    fired = Some((slot.action, true));
                    break;
                }
                Some(PressEvent::Tap | PressEvent::LongPressEnd) => {
                    fired = Some((slot.action, false));
                    break;
                }
                _ => {}
            }
        }
        if let Some((action, long_press)) = fired {
            cx.redraw();
            return self.run_action(action, long_press, cx);
        }

        // 11. Pager controls or horizontal swipe across pages / dictionaries.
        if self.paged
            && let Some(PagerEvent::Changed(page)) = self.pager.on_gesture(g)
        {
            self.pager.set(page, self.pager.pages);
            cx.redraw();
            return None;
        }
        if let Gesture::Swipe { dir, .. } = g {
            match dir {
                Direction::Left => {
                    if self.on_key(KeyAction::PageNext, t) {
                        cx.redraw();
                    }
                    return None;
                }
                Direction::Right => {
                    if self.on_key(KeyAction::PagePrev, t) {
                        cx.redraw();
                    }
                    return None;
                }
                _ => {}
            }
        }

        // 12. Tap any word inside a dictionary definition for cascade lookup!
        if self.tabs.current() == Tab::Dictionary && self.body_rect.contains(g.pos()) {
            match *g {
                Gesture::Down(p) => {
                    self.word_press = Some(WordPress { at: p, hit: None, released: false });
                }
                Gesture::Tap(p) | Gesture::End(p) => {
                    if let Some(wp) = &mut self.word_press {
                        wp.at = p;
                        wp.released = true;
                        cx.redraw();
                    }
                }
                Gesture::Cancel(_) => self.word_press = None,
                _ => {}
            }
        }
        None
    }

    fn run_action(&mut self, action: FloatAction, long_press: bool, cx: &mut EventCx) -> Option<FloatDictEvent> {
        let t = cx.theme;
        match action {
            FloatAction::NavPrev => {
                if self.tabs.current() != Tab::Dictionary {
                    self.tabs.show(Tab::Dictionary);
                    self.pages = None;
                } else if long_press {
                    self.jump_dict_end(true);
                } else {
                    self.cycle_dict(-1);
                }
                self.place(t);
                None
            }
            FloatAction::NavNext => {
                if self.tabs.current() != Tab::Dictionary {
                    self.tabs.show(Tab::Dictionary);
                    self.pages = None;
                } else if long_press {
                    self.jump_dict_end(false);
                } else {
                    self.cycle_dict(1);
                }
                self.place(t);
                None
            }
            FloatAction::Highlight => {
                if long_press {
                    Some(FloatDictEvent::PickStyle)
                } else {
                    Some(FloatDictEvent::Highlight)
                }
            }
            FloatAction::SearchBook => Some(FloatDictEvent::SearchBook(self.shown_query().to_owned())),
            FloatAction::Wikipedia => {
                if self.tabs.current() == Tab::Wikipedia {
                    self.tabs.show(Tab::Dictionary);
                } else {
                    let q = self.shown_query().to_owned();
                    self.tabs.show(Tab::Wikipedia);
                    self.tabs.ask(&q);
                }
                self.pages = None;
                self.place(t);
                None
            }
            FloatAction::Translate => {
                if self.tabs.current() == Tab::Translate {
                    self.tabs.show(Tab::Dictionary);
                } else {
                    let q = self.shown_query().to_owned();
                    self.tabs.show(Tab::Translate);
                    self.tabs.ask(&q);
                }
                self.pages = None;
                self.place(t);
                None
            }
            FloatAction::SaveReview => {
                let word = self.resolved_headword();
                let context = self.context_snippet();
                self.banner = Some(format!("Saved \"{word}\" for Word Review"));
                self.pages = None;
                Some(FloatDictEvent::SaveReview { word, context })
            }
            FloatAction::EditWord => {
                self.open_edit_query(true, true, t);
                None
            }
            FloatAction::SearchDict => {
                self.open_edit_query(false, false, t);
                None
            }
            FloatAction::LookupHistory => {
                self.open_history_list(t);
                None
            }
            FloatAction::OpenVocab => Some(FloatDictEvent::OpenWordReview),
            FloatAction::XRay => Some(FloatDictEvent::OpenXRay(self.shown_query().to_owned())),
            FloatAction::WordPrev | FloatAction::WordNext => {
                let step = if action == FloatAction::WordPrev { -1 } else { 1 };
                let dict_id = self.selected.clone().unwrap_or_default();
                let word = self.resolved_headword();
                self.adjacent_rx = Some(self.worker.adjacent(dict_id, word, step));
                None
            }
        }
    }

    fn handle_small_action(&mut self, action: SmallMenuEvent, cx: &mut EventCx) -> Option<FloatDictEvent> {
        match action {
            SmallMenuEvent::Dismiss => Some(FloatDictEvent::Close),
            SmallMenuEvent::Highlight => Some(FloatDictEvent::Highlight),
            SmallMenuEvent::PickStyle => Some(FloatDictEvent::PickStyle),
            SmallMenuEvent::HighlightAs(m) => Some(FloatDictEvent::HighlightAs(m)),
            SmallMenuEvent::AddNote => Some(FloatDictEvent::Note),
            SmallMenuEvent::SaveReview => {
                let word = self.resolved_headword();
                let context = self.context_snippet();
                self.banner = Some(format!("Saved \"{word}\" for Word Review"));
                self.pages = None;
                Some(FloatDictEvent::SaveReview { word, context })
            }
            SmallMenuEvent::Dictionary => {
                self.tabs.show(Tab::Dictionary);
                self.pages = None;
                self.place(cx.theme);
                None
            }
            SmallMenuEvent::Wikipedia => self.run_action(FloatAction::Wikipedia, false, cx),
            SmallMenuEvent::Translate => self.run_action(FloatAction::Translate, false, cx),
            SmallMenuEvent::SearchBook => Some(FloatDictEvent::SearchBook(self.shown_query().to_owned())),
            SmallMenuEvent::XRay => Some(FloatDictEvent::OpenXRay(self.shown_query().to_owned())),
            SmallMenuEvent::Extend => Some(FloatDictEvent::Extend),
        }
    }
}

/// Events emitted by [`FloatActionMenu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallMenuEvent {
    Dismiss,
    Highlight,
    PickStyle,
    HighlightAs(Mark),
    AddNote,
    SaveReview,
    Dictionary,
    Wikipedia,
    Translate,
    SearchBook,
    XRay,
    Extend,
}

/// Compact configurable selection menu (up to 5 buttons), hugging the
/// selected word/passage without overlapping a paired dictionary card.
pub struct FloatActionMenu {
    rect: Rect,
    items: Vec<(SmallAction, Rect)>,
    border_px: i32,
    border_gray: u8,
    pressed: Option<usize>,
    press: Press,
    outside: bool,
    picker: Option<StylePicker>,
}

impl FloatActionMenu {
    pub fn standalone(
        t: &Theme,
        screen: Rect,
        selection: Rect,
        buttons: &[SmallAction],
        border_px: u8,
        border_gray: u8,
        has_xray: bool,
    ) -> Self {
        Self::placed_avoiding(t, screen, selection, Rect::default(), false, buttons, border_px, border_gray, has_xray)
            .unwrap_or_else(|| Self {
                rect: Rect::default(),
                items: Vec::new(),
                border_px: i32::from(border_px),
                border_gray,
                pressed: None,
                press: Press::default(),
                outside: false,
                picker: None,
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn placed_avoiding(
        t: &Theme,
        screen: Rect,
        selection: Rect,
        avoid: Rect,
        prefer_above: bool,
        buttons: &[SmallAction],
        border_px: u8,
        border_gray: u8,
        has_xray: bool,
    ) -> Option<Self> {
        let filtered: Vec<SmallAction> = buttons
            .iter()
            .copied()
            .filter(|a| *a != SmallAction::XRay || has_xray)
            .take(crate::zen::floatdict::SMALL_MENU_MAX_BUTTONS)
            .collect();
        if filtered.is_empty() {
            return None;
        }
        let m = t.mm(2.0);
        let cell_w = t.mm(18.5);
        let w = (filtered.len() as i32 * cell_w).min(screen.w - 2 * m);
        let h = t.mm(11.0);
        let gap = t.mm(3.5);
        let x = (selection.center().x - w / 2).clamp(screen.x + m, screen.right() - m - w);
        let above = selection.y - gap - h;
        let below = selection.bottom() + gap;

        let fits = |y: i32| {
            let r = Rect::new(x, y, w, h);
            y >= screen.y + m && y + h <= screen.bottom() - m && (avoid.w <= 0 || r.intersect(&avoid).is_none())
        };
        let y = if prefer_above {
            if fits(above) {
                above
            } else if fits(below) {
                below
            } else {
                return None;
            }
        } else if fits(below) {
            below
        } else if fits(above) {
            above
        } else if avoid.w <= 0 {
            screen.bottom() - m - h
        } else {
            return None;
        };

        let rect = Rect::new(x, y, w, h);
        let b = i32::from(border_px);
        let inner = rect.inset(b);
        let n = filtered.len() as i32;
        let cw = (inner.w / n).max(1);
        let items = filtered
            .into_iter()
            .enumerate()
            .map(|(i, act)| {
                let cx = inner.x + i as i32 * cw;
                let width = if i + 1 == n as usize { inner.right() - cx } else { cw };
                (act, Rect::new(cx, inner.y, width, inner.h))
            })
            .collect();
        Some(Self {
            rect,
            items,
            border_px: b,
            border_gray,
            pressed: None,
            press: Press::default(),
            outside: false,
            picker: None,
        })
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn bounds(&self, t: &Theme) -> Rect {
        self.rect.union(&self.rect.moved(t.mm(0.8), t.mm(0.8)))
    }

    pub fn is_tracking(&self) -> bool {
        self.pressed.is_some() || self.picker.is_some()
    }

    pub fn pick_style(&mut self, t: &Theme, mark: Mark, color: bool) {
        let mut p = StylePicker::new(mark, color);
        p.place(t, self.rect.inset(self.border_px + t.mm(0.8)));
        self.picker = Some(p);
    }

    pub fn on_gesture(&mut self, g: &Gesture) -> Option<SmallMenuEvent> {
        if let Some(picker) = &mut self.picker {
            return match picker.on_gesture(g)? {
                Picked::Mark(mark) => {
                    self.picker = None;
                    Some(SmallMenuEvent::HighlightAs(mark))
                }
                Picked::Close => {
                    self.picker = None;
                    None
                }
            };
        }
        if let Gesture::Down(p) = *g {
            self.outside = !self.rect.contains(p);
            self.pressed = self.items.iter().position(|(_, r)| r.contains(p));
        }
        if self.outside {
            return g.ends_touch().then_some(SmallMenuEvent::Dismiss);
        }
        let i = self.pressed?;
        let (action, cell) = self.items[i];
        let ev = match self.press.on_gesture(g, cell) {
            Some(PressEvent::LongPress) if action == SmallAction::Highlight => {
                self.press = Press::default();
                Some(SmallMenuEvent::PickStyle)
            }
            Some(PressEvent::Tap | PressEvent::LongPressEnd) => Some(match action {
                SmallAction::Highlight => SmallMenuEvent::Highlight,
                SmallAction::AddNote => SmallMenuEvent::AddNote,
                SmallAction::SaveReview => SmallMenuEvent::SaveReview,
                SmallAction::Dictionary => SmallMenuEvent::Dictionary,
                SmallAction::Wikipedia => SmallMenuEvent::Wikipedia,
                SmallAction::Translate => SmallMenuEvent::Translate,
                SmallAction::SearchBook => SmallMenuEvent::SearchBook,
                SmallAction::XRay => SmallMenuEvent::XRay,
                SmallAction::Extend => SmallMenuEvent::Extend,
            }),
            _ => None,
        };
        if !self.press.is_down() {
            self.pressed = None;
        }
        ev
    }

    pub fn draw(&self, cx: &mut DrawCx) {
        if self.rect.w <= 0 || self.items.is_empty() {
            return;
        }
        let t = cx.theme;
        let radius = t.mm(2.0) as f32;
        cx.canvas.fill_rounded_rect(self.rect.moved(t.mm(0.8), t.mm(0.8)), radius, cx.shadow_gray());
        cx.canvas.fill_rounded_rect(self.rect, radius, PAPER);
        if let Some(picker) = &self.picker {
            picker.draw(cx);
            if self.border_px > 0 {
                cx.canvas.stroke_rounded_rect(self.rect, radius, self.border_px as f32, self.border_gray);
            }
            return;
        }
        for (i, (act, cell)) in self.items.iter().enumerate() {
            let pressed = self.pressed == Some(i) && self.press.is_down();
            let fg = if pressed {
                cx.fill(*cell, INK_FILL);
                cx.hint(*cell, RefreshMode::Fast);
                PAPER
            } else {
                INK
            };
            if i > 0 {
                cx.fill(Rect::new(cell.x, cell.y + t.mm(1.0), t.hairline, cell.h - t.mm(2.0)), LINE);
            }
            let icon_r = Rect::new(cell.x, cell.y + t.mm(0.9), cell.w, t.icon_small);
            cx.icon(act.icon(), icon_r, t.icon_small, fg);
            let lbl_r = Rect::new(cell.x + 2, icon_r.bottom(), cell.w - 4, (cell.bottom() - icon_r.bottom()).max(1));
            let st = crate::ui::widgets::button::shrink_to_fit(
                cx.text,
                act.short_label(),
                t.caption.weight(Weight::SemiBold),
                lbl_r.w,
            );
            cx.line(act.short_label(), st.gray(fg), lbl_r, HAlign::Center);
        }
        if self.border_px > 0 {
            cx.canvas.stroke_rounded_rect(self.rect, radius, self.border_px as f32, self.border_gray);
        }
    }
}

/// Events emitted by [`WordReviewPopup`] on book open.
pub enum WordReviewPopupEvent {
    Close,
    SeeDefinition(String),
    MarkMastered(String),
    OpenWordReview,
}

/// Compact vocabulary review popup shown when opening a book (matching
/// FloatDict's Word Review on-open card).
pub struct WordReviewPopup {
    rect: Rect,
    entry: WordEntry,
    see_def: Button,
    mastered: Button,
    manage: Button,
    close: IconButton,
    outside_down: bool,
}

impl WordReviewPopup {
    pub fn new(t: &Theme, screen: Rect, entry: WordEntry) -> Self {
        let w = (screen.w - 2 * t.margin).min(t.mm(112.0));
        let h = t.mm(if entry.context.is_some() { 58.0 } else { 42.0 });
        let rect = Rect::centered(screen.center(), w, h);
        let mut this = Self {
            rect,
            entry,
            see_def: Button::new("See Definition", ButtonKind::Primary),
            mastered: Button::new("Mastered", ButtonKind::Secondary),
            manage: Button::new("Word Review", ButtonKind::Secondary),
            close: IconButton::new(Icon::Close),
            outside_down: false,
        };
        let pad = t.mm(3.5);
        let inner = rect.inset(pad);
        let close_s = t.mm(8.0);
        this.close.place(Rect::new(inner.right() - close_s, inner.y, close_s, close_s));
        let gap = t.mm(2.0);
        let btn_y = inner.bottom() - t.button_h;
        if this.entry.book_id.is_empty() {
            let half = (inner.w - gap) / 2;
            this.see_def.place(Rect::new(inner.x, btn_y, half, t.button_h), t);
            this.mastered.place(Rect::default(), t);
            this.manage.place(Rect::new(inner.right() - half, btn_y, half, t.button_h), t);
        } else {
            let third = (inner.w - 2 * gap) / 3;
            this.see_def.place(Rect::new(inner.x, btn_y, third, t.button_h), t);
            this.mastered.place(Rect::new(inner.x + third + gap, btn_y, third, t.button_h), t);
            this.manage.place(Rect::new(inner.right() - third, btn_y, third, t.button_h), t);
        }
        this
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn draw(&self, cx: &mut DrawCx) {
        let t = cx.theme;
        cx.canvas.fill_rounded_rect(self.rect.moved(t.mm(1.0), t.mm(1.0)), t.radius_sheet, cx.shadow_gray());
        cx.canvas.fill_rounded_rect(self.rect, t.radius_sheet, PAPER);
        cx.canvas.stroke_rounded_rect(self.rect, t.radius_sheet, t.border as f32, INK);

        let pad = t.mm(3.5);
        let inner = self.rect.inset(pad);
        let cap_r = Rect::new(inner.x, inner.y, inner.w - t.mm(9.0), t.mm(5.0));
        let heading = if self.entry.uid() == "::" || self.entry.book_id.is_empty() {
            "WORD REVIEW · DICTIONARY PICK"
        } else {
            "WORD REVIEW"
        };
        cx.line(heading, t.caption.gray(INK2), cap_r, HAlign::Left);
        self.close.draw(cx);

        let word_r = Rect::new(inner.x, cap_r.bottom() + t.mm(1.5), inner.w, t.mm(10.0));
        cx.line(&self.entry.word, t.title.weight(Weight::SemiBold), word_r, HAlign::Center);

        if let Some(ctx) = &self.entry.context {
            let ctx_r = Rect::new(
                inner.x,
                word_r.bottom() + t.mm(1.5),
                inner.w,
                (self.see_def.rect().y - word_r.bottom() - t.mm(3.0)).max(1),
            );
            cx.text.draw_lines(cx.canvas, ctx, t.small.gray(INK2), ctx_r, HAlign::Center, 3);
        }

        self.see_def.draw(cx);
        if !self.entry.book_id.is_empty() {
            self.mastered.draw(cx);
        }
        self.manage.draw(cx);
    }

    pub fn on_gesture(&mut self, g: &Gesture) -> Option<WordReviewPopupEvent> {
        if let Gesture::Down(p) = *g {
            self.outside_down = !self.rect.contains(p);
        }
        if self.outside_down {
            if g.ends_touch() {
                self.outside_down = false;
                return Some(WordReviewPopupEvent::Close);
            }
            return None;
        }
        if self.close.on_gesture(g) {
            return Some(WordReviewPopupEvent::Close);
        }
        if self.see_def.on_gesture(g) {
            return Some(WordReviewPopupEvent::SeeDefinition(self.entry.word.clone()));
        }
        if !self.entry.book_id.is_empty() && self.mastered.on_gesture(g) {
            return Some(WordReviewPopupEvent::MarkMastered(self.entry.uid()));
        }
        if self.manage.on_gesture(g) {
            return Some(WordReviewPopupEvent::OpenWordReview);
        }
        None
    }
}

/// Applies `SpanStyle::ITALIC` across `[0..text_len)` while keeping the
/// resulting `StyledSpan` list strictly sorted, disjoint, and nonempty.
fn italicize_spans(text_len: usize, existing: Vec<crate::gfx::StyledSpan>) -> Vec<crate::gfx::StyledSpan> {
    use crate::gfx::{SpanStyle, StyledSpan};
    if text_len == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(existing.len() * 2 + 1);
    let mut cursor = 0usize;
    for span in existing {
        let start = span.bytes.start.min(text_len);
        let end = span.bytes.end.min(text_len);
        if start >= end || start < cursor {
            continue;
        }
        if cursor < start {
            out.push(StyledSpan { bytes: cursor..start, style: SpanStyle::ITALIC });
        }
        out.push(StyledSpan { bytes: start..end, style: span.style.union(SpanStyle::ITALIC) });
        cursor = end;
    }
    if cursor < text_len {
        out.push(StyledSpan { bytes: cursor..text_len, style: SpanStyle::ITALIC });
    }
    out
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Waker;
    use crate::screens::dictionary::Languages;

    #[test]
    fn floatdict_card_supports_all_four_styles_cascade_and_boundary_flow() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let theme = Theme::for_dpi(300);
        let screen = Rect::new(0, 0, 1236, 1648);
        let worker = Rc::new(Worker::new(store.clone(), Waker::new(|| {})));

        for style in PopupStyle::ALL {
            let mut cfg = FloatDictConfig { style, ..FloatDictConfig::default() };
            cfg.fix();
            let tabs = Tabs::new(
                Tab::Dictionary,
                store.online(),
                Waker::new(|| {}),
                Languages::for_test(None, None),
                L10n::default(),
            );
            let mut card = FloatDictCard::new(
                "serendipity",
                None,
                Some("A happy serendipity in the garden.".into()),
                worker.clone(),
                store.clone(),
                cfg,
                &theme,
                screen,
                Some(Rect::new(200, 300, 180, 44)),
                Selection::default(),
                tabs,
                &[],
                false,
                L10n::default(),
            );
            assert!(card.rect().w > 0 && card.rect().h > 0, "style {style:?} must have valid rect");
            if style == PopupStyle::Kindle {
                assert_eq!(card.rect().w, screen.w, "Kindle style spans full screen width");
            }
            if style == PopupStyle::KoboCompact {
                assert_eq!(card.footer_rect.h, 0, "Kobo Compact puts actions in header, no footer");
                assert!(!card.action_slots.is_empty());
            }

            // Cascade depth enforces CASCADE_MAX_DEPTH sliding window and pops back cleanly.
            for w in ["alpha", "beta", "gamma", "delta", "epsilon"] {
                card.cascade_lookup(w.into(), None);
            }
            assert_eq!(card.history.len(), CASCADE_MAX_DEPTH);
            assert!(card.dropped_older);
            assert_eq!(card.query, "epsilon");

            card.pop_to_history(0);
            assert!(card.history.is_empty());
            assert!(!card.dropped_older);
        }
    }

    #[test]
    fn small_menu_avoids_overlapping_dictionary_card() {
        let theme = Theme::for_dpi(300);
        let screen = Rect::new(0, 0, 1236, 1648);
        let word = Rect::new(400, 600, 200, 50);
        let card_below = Rect::new(30, 680, 1176, 520);
        let menu = FloatActionMenu::placed_avoiding(
            &theme,
            screen,
            word,
            card_below,
            true,
            &[SmallAction::Highlight, SmallAction::AddNote, SmallAction::SaveReview],
            2,
            0,
            false,
        )
        .expect("menu should fit above the word");
        assert!(menu.rect().intersect(&card_below).is_none(), "small menu must not overlap dictionary card");
        assert!(menu.rect().bottom() <= word.y, "small menu floats above selected word");
    }

    #[test]
    fn all_four_styles_render_styled_definitions_and_respond_to_taps() {
        use crate::dictionary::{Block, BlockKind, Entry, Span, Style};
        use crate::gfx::{Canvas, IconRenderer, TextRenderer};
        use crate::ui::widget::DrawCx;

        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let theme = Theme::for_dpi(300);
        let screen = Rect::new(0, 0, 1236, 1648);
        let worker = Rc::new(Worker::new(store.clone(), Waker::new(|| {})));
        let l10n = L10n::english();
        let mut text = TextRenderer::new();
        let mut icons = IconRenderer::default();

        // Multi-span rich StarDict definition (headword, italic POS, bold sense, quote, example).
        let body = "n. (literary) the occurrence of finding valuable or agreeable things not sought for; fortunate happenstance. \"A moment of pure serendipity.\"";
        let spans = vec![
            Span { start: 0, end: 2, style: Style::ITALIC },
            Span { start: 3, end: 13, style: Style::BOLD },
            Span { start: 109, end: body.len() as u32, style: Style::ITALIC },
        ];
        let phon = "/ˌsɛrənˈdɪpɪti/";
        let rich_state = State::Definition {
            entries: vec![Entry {
                headword: "serendipity".into(),
                blocks: vec![
                    Block {
                        kind: BlockKind::Text,
                        depth: 0,
                        text: phon.into(),
                        spans: vec![Span { start: 0, end: phon.len() as u32, style: Style::PHONETIC }],
                    },
                    Block { kind: BlockKind::Text, depth: 0, text: body.into(), spans },
                ],
            }],
            base_forms: None,
        };

        for style in PopupStyle::ALL {
            let mut cfg = FloatDictConfig { style, ..FloatDictConfig::default() };
            cfg.fix();
            let tabs =
                Tabs::new(Tab::Dictionary, store.online(), Waker::new(|| {}), Languages::for_test(None, None), l10n);
            let mut card = FloatDictCard::new(
                "serendipity",
                None,
                Some("A happy serendipity in the garden.".into()),
                worker.clone(),
                store.clone(),
                cfg,
                &theme,
                screen,
                Some(Rect::new(200, 300, 180, 44)),
                Selection::default(),
                tabs,
                &[],
                false,
                l10n,
            );
            card.request = 999;
            card.first_frame = false;
            card.pending = false;
            card.complete = true;
            card.catalog = vec![crate::dictionary::Dictionary {
                id: "dict-1".into(),
                name: "Oxford English Dictionary".into(),
                path: std::path::PathBuf::from("/tmp/oed.ifo"),
                relative: std::path::PathBuf::from("oed.ifo"),
                source: 0,
                word_count: Some(50_000),
                error: None,
                disabled: false,
            }];
            card.selected = Some("dict-1".into());
            card.matches = vec![Match {
                dictionary: "dict-1".into(),
                hits: crate::dictionary::Hits {
                    records: vec![("serendipity".into(), 0, 10)],
                    forms: None,
                    parts: false,
                },
                query: "serendipity".into(),
                units: None,
            }];
            card.state = rich_state.clone();
            card.pages = None;

            let mut canvas = Canvas::new(screen.w as u32, screen.h as u32);
            canvas.fill(PAPER);
            let mut hints = Vec::new();
            let mut dcx = DrawCx::english(&mut canvas, &mut text, &mut icons, &theme, &mut hints);
            card.draw(&mut dcx);

            assert!(card.pages.is_some(), "style {style:?} must paginate cleanly");
            assert!(card.body_rect.h > 40, "style {style:?} must have usable body height");
            // Count dark pixels inside body_rect to guarantee the definition actually drew (never blank!).
            let b = card.body_rect;
            let raw = canvas.raw();
            let stride = screen.w as usize;
            let mut dark_pixels = 0usize;
            for y in b.y.max(0)..b.bottom().min(screen.h) {
                for x in b.x.max(0)..b.right().min(screen.w) {
                    if raw[y as usize * stride + x as usize] < 200 {
                        dark_pixels += 1;
                    }
                }
            }
            assert!(dark_pixels > 150, "style {style:?} body_rect drew only {dark_pixels} dark pixels (blank!)");

            // Verify tapping an actionable footer/header button fires FloatDictEvent (Press state survived!).
            let slot = card
                .action_slots
                .iter()
                .find(|s| matches!(s.action, FloatAction::SaveReview | FloatAction::Highlight | FloatAction::Wikipedia))
                .expect("expected an actionable button slot");
            let act = slot.action;
            let pt = slot.rect.center();
            let mut toast = None;
            let mut forced = Vec::new();
            let mut needs_redraw = false;
            let mut swipe = None;
            let mut ecx = EventCx {
                theme: &theme,
                screen,
                now: std::time::Instant::now(),
                battery: None,
                dark: false,
                l10n,
                toast: &mut toast,
                forced: &mut forced,
                needs_redraw: &mut needs_redraw,
                swipe: &mut swipe,
            };
            assert!(card.on_gesture(&Gesture::Down(pt), &mut ecx).is_none());
            let ev = card.on_gesture(&Gesture::Tap(pt), &mut ecx);
            let responded = ev.is_some()
                || card.tabs.current() != Tab::Dictionary
                || card.modal != ModalView::None
                || card.banner.is_some();
            assert!(responded, "style {style:?} action button {act:?} did not respond to tap!");
        }
    }
}
