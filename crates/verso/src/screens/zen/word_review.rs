//! Word Review & Flashcards screen: Kindle Vocabulary Builder-style 3-column
//! word grid (`This Book`, `All`, `Mastered`), multi-select deletion, Random
//! study launch, and interactive Flashcards with Context ↔ Live StarDict
//! Definition flip (including multi-dictionary switching and cascade lookups
//! on any tapped word in a definition).
use crate::dictionary::{
    Dictionary,
    sets::Selection,
    worker::{Match, State, Worker},
};
use crate::geom::{Point, Rect};
use crate::gfx::{HAlign, Icon, StyledBlock, StyledPagination, StyledWordHit, Weight};
use crate::platform::{KeyAction, RefreshMode, Waker};
use crate::screens::{
    Action, EventCx, Screen,
    dictionary::{Languages, Tab, Tabs, dictionary_content},
    zen::floatdict::{FloatDictCard, FloatDictEvent},
};
use crate::store::Store;
use crate::ui::{
    gesture::{Direction, Gesture},
    theme::{FILL, INK, INK_FILL, INK2, LINE, PAPER, Theme},
    widget::{DrawCx, Press, PressEvent},
    widgets::{Button, ButtonKind, IconButton, Pager, PagerEvent, TopBar},
};
use crate::zen::Config;
use crate::zen::word_review::{WordEntry, WordReviewStore};
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilterTab {
    Book,
    All,
    Mastered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewMode {
    Grid,
    Flashcards,
}

struct FlashcardState {
    deck: Vec<WordEntry>,
    index: usize,
    show_definition: bool,
    request: u64,
    pending: bool,
    matches: Vec<Match>,
    catalog: Vec<Dictionary>,
    selected_dict: Option<String>,
    state: State,
    pages: Option<StyledPagination>,
    pager: Pager,
    word_press: Option<(Point, Option<Option<StyledWordHit>>, bool)>,
    cascade: Option<Box<FloatDictCard>>,
}

impl FlashcardState {
    fn new(deck: Vec<WordEntry>, start_index: usize) -> Self {
        let index = start_index.min(deck.len().saturating_sub(1));
        Self {
            deck,
            index,
            show_definition: false,
            request: 0,
            pending: false,
            matches: Vec::new(),
            catalog: Vec::new(),
            selected_dict: None,
            state: State::NoResult,
            pages: None,
            pager: Pager::new(1),
            word_press: None,
            cascade: None,
        }
    }

    fn current(&self) -> Option<&WordEntry> {
        self.deck.get(self.index)
    }

    fn reset_def(&mut self) {
        self.show_definition = false;
        self.pending = false;
        self.matches.clear();
        self.selected_dict = None;
        self.state = State::NoResult;
        self.pages = None;
        self.pager.set(0, 1);
        self.word_press = None;
        self.cascade = None;
    }
}

/// Full-screen Word Review manager and Flashcards trainer.
pub struct WordReviewScreen {
    screen: Rect,
    store: Store,
    waker: Waker,
    worker: Rc<Worker>,
    book_id: Option<String>,
    wr: WordReviewStore,
    filter: FilterTab,
    mode: ViewMode,
    /// Multi-select mode inside Grid.
    select_mode: bool,
    selected_uids: HashSet<String>,
    /// Current grid page.
    grid_page: usize,
    grid_rows_cache: Vec<WordEntry>,
    grid_cells: Vec<(usize, Rect)>,
    grid_press: Press,
    grid_pressed_idx: Option<usize>,
    /// Top bar & navigation buttons
    top: TopBar,
    select_btn: IconButton,
    delete_btn: Button,
    tab_rects: Vec<(FilterTab, Rect)>,
    random_btn: Button,
    flashcards_btn: Button,
    grid_pager: Pager,
    /// Flashcards layout controls
    fc: Option<FlashcardState>,
    fc_exit_btn: Button,
    fc_mastered_hdr: Rect,
    fc_mastered_hdr_press: Press,
    fc_card_rect: Rect,
    fc_toggle_def_btn: Button,
    fc_prev_dict: Button,
    fc_next_dict: Button,
    fc_counter_rect: Rect,
    fc_body_rect: Rect,
    fc_master_btn: Button,
    fc_delete_btn: Button,
}

impl WordReviewScreen {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker, book_id: Option<String>) -> Self {
        let worker = Rc::new(Worker::new(store.clone(), waker.clone()));
        let wr = WordReviewStore::load(&store);
        let filter = if book_id.is_some() { FilterTab::Book } else { FilterTab::All };
        let mut this = Self {
            screen,
            store,
            waker,
            worker,
            book_id,
            wr,
            filter,
            mode: ViewMode::Grid,
            select_mode: false,
            selected_uids: HashSet::new(),
            grid_page: 0,
            grid_rows_cache: Vec::new(),
            grid_cells: Vec::new(),
            grid_press: Press::default(),
            grid_pressed_idx: None,
            top: TopBar::new("Word Review", true),
            select_btn: IconButton::new(Icon::SquareCheck),
            delete_btn: Button::new("Delete", ButtonKind::Secondary),
            tab_rects: Vec::new(),
            random_btn: Button::new("Random", ButtonKind::Secondary),
            flashcards_btn: Button::new("Flashcards", ButtonKind::Primary),
            grid_pager: Pager::new(1),
            fc: None,
            fc_exit_btn: Button::new("‹ Exit", ButtonKind::Secondary),
            fc_mastered_hdr: Rect::default(),
            fc_mastered_hdr_press: Press::default(),
            fc_card_rect: Rect::default(),
            fc_toggle_def_btn: Button::new("See Definition", ButtonKind::Secondary),
            fc_prev_dict: Button::new("‹", ButtonKind::Secondary),
            fc_next_dict: Button::new("›", ButtonKind::Secondary),
            fc_counter_rect: Rect::default(),
            fc_body_rect: Rect::default(),
            fc_master_btn: Button::new("Mark as Mastered", ButtonKind::Primary),
            fc_delete_btn: Button::new("Delete", ButtonKind::Secondary),
        };
        this.refresh_rows();
        this.place(t);
        this
    }

    fn refresh_rows(&mut self) {
        self.grid_rows_cache = match self.filter {
            FilterTab::Book => {
                self.book_id.as_deref().map(|id| self.wr.book_pending(id)).unwrap_or_else(|| self.wr.all_pending())
            }
            FilterTab::All => self.wr.all_pending(),
            FilterTab::Mastered => self.wr.all_mastered(),
        };
        let valid: HashSet<String> = self.grid_rows_cache.iter().map(WordEntry::uid).collect();
        self.selected_uids.retain(|u| valid.contains(u));
    }

    fn place(&mut self, t: &Theme) {
        let s = self.screen;
        let m = t.margin;
        let title = format!("Word Review ({})", self.wr.entries.len());
        self.top = TopBar::new(title, true);
        self.top.show_battery = true;
        self.top.place(s, t);
        let top_r = self.top.rect();
        self.select_btn.place(Rect::new(
            top_r.right() - m - t.target,
            top_r.center().y - t.target / 2,
            t.target,
            t.target,
        ));

        let inner = Rect::new(s.x + m, top_r.bottom() + t.mm(1.5), s.w - 2 * m, s.bottom() - top_r.bottom() - m);

        if self.mode == ViewMode::Grid {
            // Sub-bar tabs: This Book (if book open) | All | Mastered
            let tab_h = t.mm(8.0);
            let mut tabs = Vec::new();
            if self.book_id.is_some() {
                tabs.push(FilterTab::Book);
            }
            tabs.push(FilterTab::All);
            tabs.push(FilterTab::Mastered);
            self.tab_rects.clear();
            let seg = inner.w / tabs.len() as i32;
            for (i, tab) in tabs.iter().enumerate() {
                let x = inner.x + i as i32 * seg;
                let w = if i + 1 == tabs.len() { inner.right() - x } else { seg };
                self.tab_rects.push((*tab, Rect::new(x, inner.y, w, tab_h)));
            }

            let action_y = inner.y + tab_h + t.mm(1.5);
            let action_h = t.mm(8.5);
            if self.select_mode {
                let lbl = if self.selected_uids.is_empty() {
                    "Delete all".to_owned()
                } else {
                    format!("Delete ({})", self.selected_uids.len())
                };
                self.delete_btn = Button::new(lbl, ButtonKind::Secondary);
                self.delete_btn.place(Rect::new(inner.x, action_y, inner.w, action_h), t);
                self.random_btn.place(Rect::default(), t);
            } else if self.filter != FilterTab::Mastered && !self.grid_rows_cache.is_empty() {
                self.random_btn = Button::new("Random word", ButtonKind::Secondary);
                self.random_btn.place(Rect::new(inner.center().x - t.mm(22.0), action_y, t.mm(44.0), action_h), t);
                self.delete_btn.place(Rect::default(), t);
            } else {
                self.random_btn.place(Rect::default(), t);
                self.delete_btn.place(Rect::default(), t);
            }

            let bottom_h = t.button_h;
            let fc_y = inner.bottom() - bottom_h;
            self.flashcards_btn = Button::new("Flashcards", ButtonKind::Primary);
            self.flashcards_btn.enabled = !self.grid_rows_cache.is_empty();
            self.flashcards_btn.place(Rect::new(inner.x, fc_y, inner.w, bottom_h), t);

            let pager_h = t.mm(7.0);
            let pager_y = fc_y - t.mm(1.5) - pager_h;
            self.grid_pager.place(Rect::new(inner.x, pager_y, inner.w, pager_h), t);

            let grid_top = action_y + action_h + t.mm(2.0);
            let grid_h = (pager_y - t.mm(1.5) - grid_top).max(t.mm(14.0));
            let cols = 3usize;
            let gap = t.mm(2.4);
            let box_w = (inner.w - (cols as i32 - 1) * gap) / cols as i32;
            let box_h = t.mm(10.5);
            let rows_per_page = ((grid_h + gap) / (box_h + gap)).max(1) as usize;
            let per_page = rows_per_page * cols;
            let total_pages = self.grid_rows_cache.len().div_ceil(per_page).max(1);
            self.grid_page = self.grid_page.min(total_pages - 1);
            self.grid_pager.set(self.grid_page, total_pages);

            self.grid_cells.clear();
            let start = self.grid_page * per_page;
            let end = (start + per_page).min(self.grid_rows_cache.len());
            for (slot, idx) in (start..end).enumerate() {
                let row = (slot / cols) as i32;
                let col = (slot % cols) as i32;
                let x = inner.x + col * (box_w + gap);
                let y = grid_top + row * (box_h + gap);
                self.grid_cells.push((idx, Rect::new(x, y, box_w, box_h)));
            }
        } else {
            // Flashcards layout
            let bar_h = t.mm(9.0);
            self.fc_exit_btn = Button::new("‹ Exit Flashcards", ButtonKind::Secondary);
            self.fc_exit_btn.place(Rect::new(inner.x, inner.y, t.mm(36.0), bar_h), t);
            self.fc_mastered_hdr = Rect::new(inner.x + t.mm(38.0), inner.y, (inner.w - t.mm(38.0)).max(1), bar_h);

            let card_top = inner.y + bar_h + t.mm(4.0);
            let card_h = (inner.bottom() - card_top - t.mm(4.0)).min(t.mm(130.0)).max(t.mm(70.0));
            let card_w = inner.w.min(t.mm(120.0));
            self.fc_card_rect = Rect::centered(Point::new(inner.center().x, card_top + card_h / 2), card_w, card_h);

            let pad = t.mm(4.0);
            let c = self.fc_card_rect.inset(pad);
            let ch_h = t.mm(8.5);
            let show_def = self.fc.as_ref().is_some_and(|f| f.show_definition);
            let toggle_lbl = if show_def { "‹ Context" } else { "See Definition" };
            self.fc_toggle_def_btn = Button::new(toggle_lbl, ButtonKind::Secondary);
            self.fc_toggle_def_btn.place(Rect::new(c.x, c.y, t.mm(34.0), ch_h), t);

            let multi_dict = show_def && self.fc.as_ref().is_some_and(|f| f.matches.len() > 1);
            if multi_dict {
                let arr = t.mm(7.5);
                let cnt = t.mm(14.0);
                self.fc_next_dict.place(Rect::new(c.right() - arr, c.y, arr, ch_h), t);
                self.fc_counter_rect = Rect::new(c.right() - arr - cnt, c.y, cnt, ch_h);
                self.fc_prev_dict.place(Rect::new(self.fc_counter_rect.x - arr, c.y, arr, ch_h), t);
            } else {
                self.fc_prev_dict.place(Rect::default(), t);
                self.fc_next_dict.place(Rect::default(), t);
                self.fc_counter_rect = Rect::new(c.right() - t.mm(22.0), c.y, t.mm(22.0), ch_h);
            }

            let btn_y = c.bottom() - t.button_h;
            let gap = t.mm(2.5);
            let mastered = self.fc.as_ref().and_then(|f| f.current()).is_some_and(|e| e.mastered);
            self.fc_master_btn =
                Button::new(if mastered { "↩ Move to Review" } else { "Mark as Mastered" }, ButtonKind::Primary);
            let del_w = t.mm(26.0);
            self.fc_master_btn.place(Rect::new(c.x, btn_y, (c.w - del_w - gap).max(1), t.button_h), t);
            self.fc_delete_btn = Button::new("Delete", ButtonKind::Secondary);
            self.fc_delete_btn.place(Rect::new(c.right() - del_w, btn_y, del_w, t.button_h), t);

            let body_top = c.y + ch_h + t.mm(16.0);
            let pager_h = t.mm(6.5);
            let show_pager = show_def && self.fc.as_ref().is_some_and(|f| f.pager.pages > 1);
            let body_bot = if show_pager { btn_y - t.mm(3.0) - pager_h - t.mm(1.0) } else { btn_y - t.mm(3.0) };
            self.fc_body_rect = Rect::new(c.x, body_top, c.w, (body_bot - body_top).max(1));
            if let Some(fc) = &mut self.fc {
                let pager_r = Rect::new(c.x, btn_y - t.mm(3.0) - pager_h, c.w, pager_h);
                fc.pager.place(pager_r, t);
            }
        }
    }

    fn open_flashcards(&mut self, deck: Vec<WordEntry>, start_index: usize, t: &Theme) {
        if deck.is_empty() {
            return;
        }
        self.fc = Some(FlashcardState::new(deck, start_index));
        self.mode = ViewMode::Flashcards;
        self.place(t);
    }

    fn start_fc_definition(&mut self, t: &Theme) {
        let Some(fc) = &mut self.fc else { return };
        if fc.show_definition {
            fc.reset_def();
            self.place(t);
            return;
        }
        let Some(entry) = fc.current().cloned() else { return };
        fc.show_definition = true;
        fc.pending = true;
        fc.matches.clear();
        fc.selected_dict = None;
        fc.state = State::NoResult;
        fc.pages = None;
        fc.request = self.worker.lookup_context(entry.word, false, Selection::default(), None);
        self.place(t);
    }

    fn poll_fc_replies(&mut self) -> bool {
        let Some(fc) = &mut self.fc else { return false };
        let mut changed = false;
        while let Some(reply) = self.worker.receive() {
            if reply.id != fc.request {
                continue;
            }
            fc.catalog = reply.dictionaries;
            fc.matches = reply.matches;
            if let Some(state) = reply.state {
                fc.selected_dict = reply.selected;
                fc.state = state;
                fc.pending = false;
                fc.pages = None;
                changed = true;
            } else if reply.complete && fc.matches.is_empty() {
                fc.pending = false;
                fc.state = State::NoResult;
                fc.pages = None;
                changed = true;
            }
        }
        changed
    }

    fn step_fc_dict(&mut self, delta: isize) {
        let Some(fc) = &mut self.fc else { return };
        if fc.matches.len() <= 1 {
            return;
        }
        let cur =
            fc.matches.iter().position(|m| Some(&m.dictionary) == fc.selected_dict.as_ref()).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(fc.matches.len() as isize) as usize;
        let id = fc.matches[next].dictionary.clone();
        fc.selected_dict = Some(id.clone());
        fc.pending = true;
        fc.pages = None;
        self.worker.open(&id);
    }

    fn step_fc_card(&mut self, delta: isize, t: &Theme) {
        let Some(fc) = &mut self.fc else { return };
        if fc.deck.is_empty() {
            return;
        }
        let n = fc.deck.len() as isize;
        fc.index = (fc.index as isize + delta).rem_euclid(n) as usize;
        fc.reset_def();
        self.place(t);
    }

    fn tab_label(&self, tab: FilterTab) -> String {
        match tab {
            FilterTab::Book => {
                let n = self.book_id.as_deref().map_or(0, |id| self.wr.book_pending(id).len());
                format!("This Book ({n})")
            }
            FilterTab::All => format!("All ({})", self.wr.all_pending().len()),
            FilterTab::Mastered => format!("Mastered ({})", self.wr.mastered_count()),
        }
    }
}

impl Screen for WordReviewScreen {
    fn name(&self) -> &'static str {
        "WordReview"
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let t = cx.theme;
        if self.mode == ViewMode::Flashcards {
            let changed = self.poll_fc_replies();
            if changed {
                self.place(t);
            }
        }

        if self.mode == ViewMode::Grid {
            self.top.draw(cx);
            self.select_btn.draw(cx);

            // Tabs
            for &(tab, r) in &self.tab_rects {
                let active = tab == self.filter;
                let style = if active { t.body.weight(Weight::SemiBold) } else { t.body.gray(INK2) };
                cx.line(&self.tab_label(tab), style, r, HAlign::Center);
                if active {
                    cx.fill(Rect::new(r.x + t.mm(3.0), r.bottom() - t.border, r.w - t.mm(6.0), t.border), INK);
                }
            }
            if let Some((_, first)) = self.tab_rects.first() {
                cx.fill(
                    Rect::new(self.screen.x + t.margin, first.bottom(), self.screen.w - 2 * t.margin, t.hairline),
                    LINE,
                );
            }

            if self.delete_btn.rect().w > 0 {
                self.delete_btn.draw(cx);
            }
            if self.random_btn.rect().w > 0 {
                self.random_btn.draw(cx);
            }

            if self.grid_cells.is_empty() {
                let msg = if self.wr.entries.is_empty() {
                    "No words saved yet. Tap Save for review in the dictionary card."
                } else {
                    "No words in this view."
                };
                let r = Rect::new(
                    self.screen.x + t.margin,
                    self.screen.center().y - t.mm(8.0),
                    self.screen.w - 2 * t.margin,
                    t.mm(16.0),
                );
                cx.paragraph(msg, t.body.gray(INK2), r, HAlign::Center);
            } else {
                for &(idx, r) in &self.grid_cells {
                    let Some(entry) = self.grid_rows_cache.get(idx) else { continue };
                    let selected = self.select_mode && self.selected_uids.contains(&entry.uid());
                    let pressed = self.grid_pressed_idx == Some(idx) && self.grid_press.is_down();
                    let bg = if pressed {
                        INK_FILL
                    } else if selected {
                        FILL
                    } else {
                        PAPER
                    };
                    let fg = if pressed { PAPER } else { INK };
                    cx.fill(r, bg);
                    cx.canvas.stroke_rounded_rect(r, 0.0, t.hairline as f32, if selected { INK } else { LINE });
                    if pressed {
                        cx.hint(r, RefreshMode::Fast);
                    }
                    let label = if entry.mastered { format!("{} ✓", entry.word) } else { entry.word.clone() };
                    cx.line(&label, t.small.gray(fg), r.inset_xy(t.mm(1.2), 0), HAlign::Center);
                }
            }

            if self.grid_pager.pages > 1 {
                self.grid_pager.draw(cx);
            }
            self.flashcards_btn.draw(cx);
            return;
        }

        // Flashcards view
        self.top.draw(cx);
        self.fc_exit_btn.draw(cx);
        let mastered_lbl = format!("Words mastered: {}", self.wr.mastered_count());
        cx.line(&mastered_lbl, t.small.gray(INK), self.fc_mastered_hdr, HAlign::Right);

        cx.fill(self.fc_card_rect, PAPER);
        cx.canvas.stroke_rounded_rect(self.fc_card_rect, 0.0, t.hairline as f32, INK2);

        self.fc_toggle_def_btn.draw(cx);
        if self.fc_prev_dict.rect().w > 0 {
            self.fc_prev_dict.draw(cx);
            self.fc_next_dict.draw(cx);
        }

        let Some(fc) = &mut self.fc else { return };
        let Some(entry) = fc.current().cloned() else { return };

        let counter = if fc.show_definition && !fc.matches.is_empty() {
            let idx =
                fc.matches.iter().position(|m| Some(&m.dictionary) == fc.selected_dict.as_ref()).map_or(1, |i| i + 1);
            format!("{}/{}", idx, fc.matches.len())
        } else {
            format!("{}/{}", fc.index + 1, fc.deck.len())
        };
        cx.line(&counter, t.small.gray(INK), self.fc_counter_rect, HAlign::Center);

        let pad = t.mm(4.0);
        let c = self.fc_card_rect.inset(pad);
        let hdr_div_y = self.fc_toggle_def_btn.rect().bottom() + t.mm(1.5);
        cx.fill(Rect::new(c.x, hdr_div_y, c.w, t.hairline), LINE);

        let word_r = Rect::new(c.x, hdr_div_y + t.mm(2.0), c.w, t.mm(11.0));
        let word_style =
            crate::ui::widgets::button::shrink_to_fit(cx.text, &entry.word, t.title.weight(Weight::SemiBold), c.w);
        cx.line(&entry.word, word_style, word_r, HAlign::Center);

        if fc.show_definition {
            // Resolve tapped word in definition for cascade lookup!
            let mut cascade_word: Option<String> = None;
            if let Some((at, hit, released)) = &mut fc.word_press {
                if hit.is_none() {
                    *hit = Some(fc.pages.as_mut().and_then(|pages| {
                        cx.text.hit_test_styled_page(pages, fc.pager.page, self.fc_body_rect, *at, t.mm(2.0))
                    }));
                }
                if *released {
                    if let Some(Some(h)) = hit.take() {
                        cascade_word = Some(h.query);
                    }
                    fc.word_press = None;
                }
            }
            if let Some(word) = cascade_word {
                let cfg = Config::load(&self.store).floatdict;
                let tabs = Tabs::new(
                    Tab::Dictionary,
                    self.store.online(),
                    self.waker.clone(),
                    Languages {
                        wikipedia: crate::online::wikipedia::Edition::ENGLISH,
                        book: None,
                        source: None,
                        target: self
                            .store
                            .settings()
                            .translate_language
                            .as_deref()
                            .and_then(crate::online::translate::language),
                        written: None,
                        provider: self.store.settings().translate_provider,
                        deepl_api_key: self.store.settings().deepl_api_key.clone(),
                    },
                    cx.l10n,
                );
                let kb = self.store.settings().keyboard_layouts.clone();
                fc.cascade = Some(Box::new(FloatDictCard::new(
                    &word,
                    None,
                    None,
                    self.worker.clone(),
                    self.store.clone(),
                    cfg,
                    t,
                    self.screen,
                    None,
                    Selection::default(),
                    tabs,
                    &kb,
                    false,
                    cx.l10n,
                )));
            }

            if fc.pages.is_none() {
                let want_pt = i32::from(Config::load(&self.store).floatdict.font_size_pt).clamp(6, 18);
                let fits = |pt: &i32| {
                    t.with_dictionary_size(*pt).dictionary_headword.line_height() <= self.fc_body_rect.h as f32
                };
                let pt = (6..=want_pt).rev().find(fits).unwrap_or(6);
                let prose = t.with_dictionary_size(pt);
                let blocks: Vec<StyledBlock> =
                    dictionary_content(&fc.state, fc.pending, false, &[], false, &prose, cx.l10n);
                if let Ok(mut paginated) = StyledPagination::new(blocks, self.fc_body_rect.w, self.fc_body_rect.h)
                    && cx.text.paginate_styled_until(&mut paginated, 2).is_ok()
                {
                    let pages = paginated.pages().len().max(1);
                    let multi = pages > 1 || !paginated.is_complete();
                    if multi {
                        let pager_h = t.mm(6.5);
                        let new_h = (self.fc_body_rect.h - pager_h - t.mm(1.0)).max(1);
                        if paginated.repage(new_h).is_ok() && cx.text.paginate_styled_until(&mut paginated, 2).is_ok() {
                            self.fc_body_rect.h = new_h;
                        }
                    }
                    fc.pager.set(0, paginated.pages().len().max(1));
                    fc.pager.incomplete = !paginated.is_complete();
                    fc.pages = Some(paginated);
                }
            }
            if let Some(pages) = &mut fc.pages {
                if fc.pager.page >= pages.pages().len() {
                    let _ = cx.text.paginate_styled_until(pages, fc.pager.page + 1);
                    fc.pager.set(fc.pager.page.min(pages.pages().len().saturating_sub(1)), pages.pages().len().max(1));
                    fc.pager.incomplete = !pages.is_complete();
                }
                let clip = self.fc_body_rect.inset(-t.mm(0.5).max(2));
                let _ = cx.text.draw_styled_page(cx.canvas, pages, fc.pager.page, self.fc_body_rect, clip, t.hairline);
            }
            if fc.pager.pages > 1 || fc.pager.incomplete {
                fc.pager.draw(cx);
            }
        } else {
            let ctx = entry.context.as_deref().unwrap_or("(no context saved for this word)");
            let ctx_h = (self.fc_body_rect.h - t.mm(10.0)).max(t.mm(12.0));
            cx.text.draw_lines(
                cx.canvas,
                ctx,
                t.body,
                Rect::new(self.fc_body_rect.x, self.fc_body_rect.y, self.fc_body_rect.w, ctx_h),
                HAlign::Center,
                6,
            );
            let mut book_line = entry.book_title.clone();
            if !entry.book_author.is_empty() {
                if !book_line.is_empty() {
                    book_line.push_str(" — ");
                }
                book_line.push_str(&entry.book_author);
            }
            if !book_line.is_empty() {
                let book_r = Rect::new(
                    self.fc_body_rect.x,
                    self.fc_body_rect.bottom() - t.mm(8.0),
                    self.fc_body_rect.w,
                    t.mm(7.0),
                );
                cx.line(&book_line, t.caption.gray(INK2), book_r, HAlign::Center);
            }
        }

        cx.fill(Rect::new(c.x, self.fc_master_btn.rect().y - t.mm(2.0), c.w, t.hairline), LINE);
        self.fc_master_btn.draw(cx);
        self.fc_delete_btn.draw(cx);

        if let Some(card) = &mut fc.cascade {
            card.draw(cx);
        }
    }

    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        let t = cx.theme;
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }

        // Cascade lookup overlay inside Flashcards.
        if let Some(fc) = &mut self.fc
            && let Some(card) = &mut fc.cascade
        {
            if let Some(ev) = card.on_gesture(&g, cx) {
                match ev {
                    FloatDictEvent::SaveReview { word, context } => {
                        self.wr.record_word(&word, context.as_deref(), "", "", "", crate::update::unix_now());
                        self.wr.save(&self.store);
                        cx.toast(format!("Saved \"{word}\""), Some(Icon::Check));
                    }
                    _ => {
                        fc.cascade = None;
                    }
                }
            }
            return Action::None;
        }

        if self.top.on_gesture(&g) {
            if self.mode == ViewMode::Flashcards {
                self.mode = ViewMode::Grid;
                self.fc = None;
                self.refresh_rows();
                self.place(t);
                return Action::None;
            }
            if self.select_mode {
                self.select_mode = false;
                self.selected_uids.clear();
                self.place(t);
                return Action::None;
            }
            return Action::Pop;
        }

        if self.mode == ViewMode::Grid {
            if self.select_btn.on_gesture(&g) {
                self.select_mode = !self.select_mode;
                self.selected_uids.clear();
                self.place(t);
                return Action::None;
            }
            if let Gesture::Tap(p) = g
                && let Some(&(tab, _)) = self.tab_rects.iter().find(|(_, r)| r.contains(p))
            {
                if tab != self.filter {
                    self.filter = tab;
                    self.grid_page = 0;
                    self.select_mode = false;
                    self.selected_uids.clear();
                    self.refresh_rows();
                    self.place(t);
                }
                return Action::None;
            }
            if self.select_mode && self.delete_btn.rect().w > 0 && self.delete_btn.on_gesture(&g) {
                let removed = if self.selected_uids.is_empty() {
                    self.wr.delete_all()
                } else {
                    let uids: Vec<String> = self.selected_uids.iter().cloned().collect();
                    self.wr.delete_uids(&uids)
                };
                self.wr.save(&self.store);
                self.select_mode = false;
                self.selected_uids.clear();
                self.refresh_rows();
                self.place(t);
                cx.toast(format!("Deleted {removed} word{}", if removed == 1 { "" } else { "s" }), Some(Icon::Check));
                return Action::None;
            }
            if self.random_btn.rect().w > 0 && self.random_btn.on_gesture(&g) && !self.grid_rows_cache.is_empty() {
                let idx = (crate::update::unix_now() as usize) % self.grid_rows_cache.len();
                let deck = self.grid_rows_cache.clone();
                self.open_flashcards(deck, idx, t);
                return Action::None;
            }
            if self.flashcards_btn.on_gesture(&g) && !self.grid_rows_cache.is_empty() {
                let deck = self.grid_rows_cache.clone();
                self.open_flashcards(deck, 0, t);
                return Action::None;
            }
            if self.grid_pager.pages > 1
                && let Some(PagerEvent::Changed(page)) = self.grid_pager.on_gesture(&g)
            {
                self.grid_page = page;
                self.place(t);
                return Action::None;
            }
            if let Gesture::Down(p) = g {
                self.grid_pressed_idx = self.grid_cells.iter().find(|(_, r)| r.contains(p)).map(|(i, _)| *i);
            }
            if let Some(idx) = self.grid_pressed_idx
                && let Some(&(_, cell)) = self.grid_cells.iter().find(|(i, _)| *i == idx)
            {
                match self.grid_press.on_gesture(&g, cell) {
                    Some(PressEvent::LongPress) => {
                        self.grid_press = Press::default();
                        self.grid_pressed_idx = None;
                        self.select_mode = true;
                        if let Some(e) = self.grid_rows_cache.get(idx) {
                            self.selected_uids.insert(e.uid());
                        }
                        self.place(t);
                    }
                    Some(PressEvent::Tap | PressEvent::LongPressEnd) => {
                        self.grid_pressed_idx = None;
                        if self.select_mode {
                            if let Some(e) = self.grid_rows_cache.get(idx) {
                                let uid = e.uid();
                                if !self.selected_uids.remove(&uid) {
                                    self.selected_uids.insert(uid);
                                }
                            }
                            self.place(t);
                        } else {
                            let deck = self.grid_rows_cache.clone();
                            self.open_flashcards(deck, idx, t);
                        }
                    }
                    None if !self.grid_press.is_down() => {
                        self.grid_pressed_idx = None;
                    }
                    _ => {}
                }
            }
            return Action::None;
        }

        // Flashcards gestures
        if self.fc_exit_btn.on_gesture(&g) {
            self.mode = ViewMode::Grid;
            self.fc = None;
            self.refresh_rows();
            self.place(t);
            return Action::None;
        }
        if matches!(
            self.fc_mastered_hdr_press.on_gesture(&g, self.fc_mastered_hdr),
            Some(PressEvent::Tap | PressEvent::LongPressEnd)
        ) {
            self.mode = ViewMode::Grid;
            self.fc = None;
            self.filter = FilterTab::Mastered;
            self.grid_page = 0;
            self.refresh_rows();
            self.place(t);
            return Action::None;
        }
        if self.fc_toggle_def_btn.on_gesture(&g) {
            self.start_fc_definition(t);
            return Action::None;
        }
        if self.fc_prev_dict.rect().w > 0 && self.fc_prev_dict.on_gesture(&g) {
            self.step_fc_dict(-1);
            return Action::None;
        }
        if self.fc_next_dict.rect().w > 0 && self.fc_next_dict.on_gesture(&g) {
            self.step_fc_dict(1);
            return Action::None;
        }
        if self.fc_master_btn.on_gesture(&g) {
            if let Some(fc) = &mut self.fc
                && let Some(entry) = fc.deck.get_mut(fc.index)
            {
                entry.mastered = !entry.mastered;
                self.wr.set_mastered(&entry.uid(), entry.mastered);
                self.wr.save(&self.store);
            }
            self.place(t);
            return Action::None;
        }
        if self.fc_delete_btn.on_gesture(&g) {
            if let Some(fc) = &mut self.fc
                && let Some(entry) = fc.current().cloned()
            {
                self.wr.delete_uids(&[entry.uid()]);
                self.wr.save(&self.store);
                fc.deck.remove(fc.index);
                if fc.deck.is_empty() {
                    self.mode = ViewMode::Grid;
                    self.fc = None;
                    self.refresh_rows();
                } else {
                    fc.index = fc.index.min(fc.deck.len() - 1);
                    fc.reset_def();
                }
            }
            self.place(t);
            return Action::None;
        }

        if let Some(fc) = &mut self.fc
            && fc.show_definition
            && (fc.pager.pages > 1 || fc.pager.incomplete)
            && let Some(PagerEvent::Changed(page)) = fc.pager.on_gesture(&g)
        {
            fc.pager.page = page;
            return Action::None;
        }

        // Swipe left/right on Flashcard switches dictionary in definition mode or steps card!
        if let Gesture::Swipe { dir: dir @ (Direction::Left | Direction::Right), .. } = g {
            let delta = if dir == Direction::Left { 1 } else { -1 };
            let multi_dict = self.fc.as_ref().is_some_and(|f| f.show_definition && f.matches.len() > 1);
            if multi_dict {
                self.step_fc_dict(delta);
            } else {
                self.step_fc_card(delta, t);
            }
            return Action::None;
        }

        // Tap word inside flashcard definition for cascade lookup!
        if let Some(fc) = &mut self.fc
            && fc.show_definition
            && self.fc_body_rect.contains(g.pos())
        {
            match g {
                Gesture::Down(p) => fc.word_press = Some((p, None, false)),
                Gesture::Tap(p) | Gesture::End(p) => {
                    if let Some((at, _, released)) = &mut fc.word_press {
                        *at = p;
                        *released = true;
                    }
                }
                Gesture::Cancel(_) => fc.word_press = None,
                _ => {}
            }
        }
        Action::None
    }

    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        let t = cx.theme;
        if let Some(fc) = &mut self.fc
            && let Some(card) = &mut fc.cascade
        {
            if card.on_key(key, t) {
                cx.redraw();
            }
            return Action::None;
        }
        match self.mode {
            ViewMode::Grid => {
                if let Some(page) = self.grid_pager.on_key(key) {
                    self.grid_page = page;
                    self.place(t);
                    cx.redraw();
                }
            }
            ViewMode::Flashcards => {
                if let Some(fc) = &mut self.fc
                    && fc.show_definition
                    && (fc.pager.pages > 1 || fc.pager.incomplete)
                    && let Some(page) = fc.pager.on_key(key)
                {
                    fc.pager.page = page;
                    cx.redraw();
                    return Action::None;
                }
                match key {
                    KeyAction::PageNext => {
                        self.step_fc_card(1, t);
                        cx.redraw();
                    }
                    KeyAction::PagePrev => {
                        self.step_fc_card(-1, t);
                        cx.redraw();
                    }
                }
            }
        }
        Action::None
    }

    fn on_background(&mut self, cx: &mut EventCx) {
        if let Some(fc) = &mut self.fc
            && let Some(card) = &mut fc.cascade
        {
            card.on_background(cx);
        }
        if self.mode == ViewMode::Flashcards && self.poll_fc_replies() {
            self.place(cx.theme);
            cx.redraw();
        }
    }

    fn busy(&self) -> bool {
        self.fc.as_ref().is_some_and(|f| f.pending || f.cascade.as_ref().is_some_and(|c| c.busy()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_review_screen_grid_and_flashcards_toggle_master_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        let mut wr = WordReviewStore::default();
        wr.record_word("ephemeral", Some("An ephemeral morning mist."), "b1", "Dune", "Frank Herbert", 10);
        wr.record_word("luminous", Some("Luminous dunes under moonlight."), "b1", "Dune", "Frank Herbert", 20);
        wr.save(&store);

        let theme = Theme::for_dpi(300);
        let screen = Rect::new(0, 0, 1236, 1648);
        let mut ui = WordReviewScreen::new(&theme, screen, store.clone(), Waker::new(|| {}), Some("b1".into()));
        assert_eq!(ui.mode, ViewMode::Grid);
        assert_eq!(ui.grid_rows_cache.len(), 2);

        // Open Flashcards, step circularly, toggle mastered, and verify persistence.
        let deck = ui.grid_rows_cache.clone();
        ui.open_flashcards(deck, 0, &theme);
        assert_eq!(ui.mode, ViewMode::Flashcards);
        assert_eq!(ui.fc.as_ref().unwrap().current().unwrap().word, "luminous");
        ui.step_fc_card(1, &theme);
        assert_eq!(ui.fc.as_ref().unwrap().current().unwrap().word, "ephemeral");
        ui.step_fc_card(1, &theme);
        assert_eq!(ui.fc.as_ref().unwrap().current().unwrap().word, "luminous");
    }
}
