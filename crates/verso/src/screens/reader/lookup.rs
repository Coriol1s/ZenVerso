//! Selection and lookup glue: `selection_context`, `selected_rect`,
//! `handle_cover`, `selection_released` and `open_passage_actions` for the
//! selection; `lookup` opens the card and `fit_selection` resizes the
//! selection to its match, with `dictionary_service`,
//! `dictionary_selection`, `online_languages` and `save_choice`.
use super::*;

impl Reader {
    pub(super) fn dictionary_service(&mut self) -> &Rc<crate::dictionary::worker::Worker> {
        self.dictionary.get_or_insert_with(|| {
            Rc::new(crate::dictionary::worker::Worker::new(self.store.clone(), self.worker.waker()))
        })
    }
    /// The book's dictionary set choice and language, for lookups and the
    /// warm-up.
    pub(super) fn dictionary_selection(&self, state: &crate::store::BookState) -> crate::dictionary::sets::Selection {
        crate::dictionary::sets::Selection { book_set: state.dictionary_set.clone(), language: self.book_language() }
    }
    /// Saves something chosen in the lookup card with the book, through the
    /// position FIFO like every write about it, and waits so a failure can
    /// be shown and the next card reads it back.
    pub(super) fn save_choice(&mut self, choice: crate::store::position::Choice) -> anyhow::Result<()> {
        self.persistence.save_choice(choice)
    }
    /// The overlay drawn over the selection, which hides the handles of lines
    /// under it.
    pub(super) fn handle_cover(&self, t: &Theme) -> Option<Rect> {
        match &self.overlay {
            Overlay::Lookup(lookup) => Some(lookup.rect(t)),
            Overlay::FloatDict(card) => Some(card.bounds(t)),
            Overlay::FloatMenu(menu) => Some(menu.bounds(t)),
            Overlay::SelectionActions(bar) => Some(bar.bounds(t)),
            Overlay::XRay(popup) => Some(popup.rect()),
            Overlay::WordReview(popup) => Some(popup.rect()),
            _ => None,
        }
    }

    /// Where the selection is on the page: the box around its rectangles.
    fn selected_rect(&self) -> Option<Rect> {
        self.selection.selected.as_ref().and_then(|s| s.rects.iter().copied().reduce(|a, b| a.union(&b)))
    }
    /// What the lookup card's online tabs look things up in.
    pub(super) fn online_languages(&self, state: &crate::store::BookState, settings: &Settings) -> Languages {
        use crate::online::{translate, wikipedia::Edition};
        let chosen = state.wikipedia_language.as_deref();
        let language = self.book_language();
        let book = Edition::for_language(&language);
        let wikipedia = chosen.and_then(Edition::for_language).or(book);
        Languages {
            wikipedia: wikipedia.unwrap_or(Edition::ENGLISH),
            book,
            source: None,
            target: settings.translate_language.as_deref().and_then(translate::language),
            written: translate::language(&language),
            provider: settings.translate_provider,
            deepl_api_key: settings.deepl_api_key.clone(),
        }
    }
    /// The lookup card's text size, for `settings` as saved.
    pub(super) fn lookup_text_size(&self, settings: &Settings) -> TextSize {
        TextSize { fixed: settings.dictionary_size_pt, automatic: self.settings.typography.companion_pt() }
    }
    /// Applies a size saved in Dictionaries, opened over the card.
    pub(super) fn sync_lookup_size(&mut self, saved: &Settings, cx: &mut EventCx) {
        let size = self.lookup_text_size(saved);
        if let Overlay::Lookup(lookup) = &mut self.overlay
            && lookup.set_text_size(size)
        {
            cx.redraw();
        }
    }
    pub(super) fn save_lookup_size(&self, pt: Option<i32>, cx: &mut EventCx) {
        if let Err(error) = self.store.update_settings(|settings| settings.dictionary_size_pt = pt) {
            log::error!("saving the lookup text size: {error:#}");
            cx.toast(cx.l10n.t("reader-save-lookup-text-size-error"), None);
        }
    }
    pub(super) fn has_xray_cache(&self) -> bool {
        if cfg!(test) {
            return false;
        }
        let pos = self.xray_position();
        crate::zen::xray::load(&self.store, &pos.book_id, pos.book_path.as_deref()).is_some()
    }
    pub(super) fn save_word_for_review(&self, word: &str, context: Option<&str>, cx: &mut EventCx) {
        let mut wr = crate::zen::word_review::WordReviewStore::load(&self.store);
        let fallback_ctx = self.selection.selected.as_ref().and_then(|s| s.context.as_ref()).map(|c| c.text.as_str());
        let ctx = context.or(fallback_ctx);
        if wr
            .record_word(
                word,
                ctx,
                &self.id,
                &self.metadata.title,
                &self.metadata.authors,
                crate::update::unix_now(),
            )
            .is_some()
        {
            wr.save(&self.store);
            cx.toast(format!("Saved \"{word}\" for Word Review"), Some(crate::gfx::Icon::Check));
        }
    }
    /// Triggers the FloatDict on-book-open Word Review card once per open.
    pub(super) fn maybe_show_word_review(&mut self, cx: &mut EventCx) {
        if cfg!(test) || self.word_review_shown || self.pdf.is_some() || !matches!(self.overlay, Overlay::None) {
            return;
        }
        self.word_review_shown = true;
        let fd = crate::zen::Config::load(&self.store).floatdict;
        if !fd.enabled || !fd.word_review_on_open {
            return;
        }
        let mut wr = crate::zen::word_review::WordReviewStore::load(&self.store);
        if let Some(path) = self.book_path.as_deref()
            && wr.import_koreader_sidecar(path, &self.id, &self.metadata.title, &self.metadata.authors) > 0
        {
            wr.save(&self.store);
        }
        let seed = crate::update::unix_now();
        use crate::zen::floatdict::ReviewSource;
        if fd.word_review_source != ReviewSource::Random
            && let Some(entry) = wr.pick_weighted_for_book(&self.id, seed)
        {
            self.overlay = Overlay::WordReview(Box::new(crate::screens::zen::floatdict::WordReviewPopup::new(
                cx.theme,
                self.screen,
                entry,
            )));
            cx.redraw();
            return;
        }
        if fd.word_review_source != ReviewSource::OnlySaved {
            let state = self.store.book(&self.id);
            let selection = self.dictionary_selection(&state);
            let rx = self.dictionary_service().random_word(selection, seed);
            self.word_review_random_rx = Some(rx);
        }
    }
    pub(super) fn poll_word_review_random(&mut self, cx: &mut EventCx) {
        let Some(rx) = &self.word_review_random_rx else { return };
        let Ok(picked) = rx.try_recv() else { return };
        self.word_review_random_rx = None;
        if !matches!(self.overlay, Overlay::None) {
            return;
        }
        if let Some(word) = picked {
            let entry = crate::zen::word_review::WordEntry {
                key: crate::zen::word_review::normalize_key(&word),
                word,
                count: 1,
                last_ts: crate::update::unix_now(),
                context: None,
                book_id: String::new(),
                book_title: self.metadata.title.clone(),
                book_author: self.metadata.authors.clone(),
                mastered: false,
            };
            self.overlay = Overlay::WordReview(Box::new(crate::screens::zen::floatdict::WordReviewPopup::new(
                cx.theme,
                self.screen,
                entry,
            )));
            cx.redraw();
        }
    }
    pub(in crate::screens) fn lookup(&mut self, query: &str, tab: Tab, cx: &mut EventCx) {
        self.dictionary_prepare_at = None;
        let service = self.dictionary_service().clone();
        let settings = self.store.settings();
        let state = self.store.book(&self.id);
        let selection = self.dictionary_selection(&state);
        let languages = self.online_languages(&state, &settings);
        let tabs = Tabs::new(tab, self.store.online(), self.worker.waker(), languages, cx.l10n);
        let context: Option<crate::dictionary::ContextWindow> =
            self.selection.selected.as_ref().and_then(|s| s.context.as_ref()).map(Into::into);
        let context_text = context.as_ref().map(|c| c.text.clone());

        if !cfg!(test) {
            let fd = crate::zen::Config::load(&self.store).floatdict;
            if fd.enabled {
                let word_rect = self.selected_rect();
                let has_xray = self.has_xray_cache();
                let card = crate::screens::zen::floatdict::FloatDictCard::new(
                    query,
                    context,
                    context_text,
                    service,
                    self.store.clone(),
                    fd,
                    cx.theme,
                    self.screen,
                    word_rect,
                    selection,
                    tabs,
                    &settings.keyboard_layouts,
                    has_xray,
                    cx.l10n,
                );
                self.overlay = Overlay::FloatDict(Box::new(card));
                cx.redraw();
                return;
            }
        }

        // Without the word, the card takes its place at the bottom.
        let word = if settings.dictionary_at_bottom { None } else { self.selected_rect() };
        let offer = self.store.updates().offer("wordforms-ru");
        let mut lookup =
            Lookup::in_context(query, context, service, cx.theme, self.screen, word, selection, tabs, cx.l10n)
                .with_keyboard_layouts(&settings.keyboard_layouts, cx.theme)
                .with_forms_offer(offer, cx.theme)
                .with_text_size(self.lookup_text_size(&settings));
        if settings.dictionary_expanded {
            lookup = lookup.expanded(cx.theme);
        }
        self.overlay = Overlay::Lookup(Box::new(lookup));
        cx.redraw();
    }
    /// Resizes the book's selection to the span the card's shown dictionary
    /// matched, which may be longer or shorter than the long-pressed word.
    pub(super) fn fit_selection(&mut self) {
        let Overlay::Lookup(lookup) = &self.overlay else { return };
        if let Some(units) = lookup.book_units()
            && let Some(context) = self.selection_context()
        {
            self.selection.fit(units, context, &self.worker);
        }
    }
    pub(super) fn xray_position(&self) -> crate::zen::xray::ReadingPosition {
        let page = self.shown.as_ref().map_or(self.target, |p| p.number);
        let mut chapter_index = 0usize;
        let mut chapter_title = String::new();
        let mut ch_start = 0usize;
        let mut ch_end = self.pages.max(1);
        for (i, entry) in self.toc.iter().enumerate() {
            if entry.page <= page {
                chapter_index = i + 1;
                chapter_title = entry.title.clone();
                ch_start = entry.page;
            } else {
                ch_end = entry.page;
                break;
            }
        }
        let span = ch_end.saturating_sub(ch_start).max(1);
        let chapter_pct = (page.saturating_sub(ch_start) as f32 / span as f32).clamp(0.0, 1.0);
        crate::zen::xray::ReadingPosition {
            book_id: self.id.clone(),
            book_path: self.book_path.clone(),
            book_title: self.metadata.title.clone(),
            book_author: self.metadata.authors.clone(),
            chapter_index,
            chapter_title,
            chapter_pct,
            page: page + 1,
            pages: self.pages,
        }
    }

    pub(super) fn publish_xray_position(&self) {
        if !cfg!(test) {
            crate::zen::xray::set_reading_position(Some(self.xray_position()));
        }
    }

    pub(super) fn try_xray_lookup(&mut self, query: &str, cx: &mut EventCx) -> bool {
        if cfg!(test) {
            return false;
        }
        let pos = self.xray_position();
        let Some((cache, _)) = crate::zen::xray::load(&self.store, &pos.book_id, pos.book_path.as_deref()) else {
            return false;
        };
        let Some(entity) = cache.lookup(query, Some(&pos)) else { return false };
        let popup = crate::screens::zen::xray::XRayPopup::new(
            cx.theme,
            self.screen,
            query.to_owned(),
            cache,
            Some(pos),
            entity,
        );
        self.overlay = Overlay::XRay(Box::new(popup));
        cx.redraw();
        true
    }

    pub(super) fn selection_released(&mut self, cx: &mut EventCx) {
        if let Some(text) = self.selection.take_released() {
            if self.selection.extending {
                return;
            }
            let word_count = text.split_whitespace().count();
            // FloatDict Smart Highlight: turn any 2+ word selection into an instant highlight.
            if !cfg!(test) && word_count >= 2 && crate::zen::Config::load(&self.store).floatdict.smart_highlight {
                self.save_highlight(None, cx);
                return;
            }
            if word_count <= 3
                && text.trim().chars().count() <= LONGEST_WORD
                && self.try_xray_lookup(&text, cx)
            {
                return;
            }
            if word_count == 1 && text.trim().chars().count() <= LONGEST_WORD {
                self.lookup(&text, Tab::Dictionary, cx);
            } else {
                self.open_passage_actions(cx);
            }
        }
    }
    /// The floating bar beside the selected passage; centred when its
    /// rectangles are unknown.
    pub(super) fn open_passage_actions(&mut self, cx: &mut EventCx) {
        let passage = self.selected_rect().unwrap_or_else(|| Rect::centered(self.screen.center(), 0, 0));
        if !cfg!(test) {
            let fd = crate::zen::Config::load(&self.store).floatdict;
            if fd.enabled && fd.small_menu_enabled && !fd.small_menu_buttons.is_empty() {
                let menu = crate::screens::zen::floatdict::FloatActionMenu::standalone(
                    cx.theme,
                    self.screen,
                    passage,
                    &fd.small_menu_buttons,
                    fd.border_thickness,
                    fd.border_gray(),
                    self.has_xray_cache(),
                );
                self.overlay = Overlay::FloatMenu(Box::new(menu));
                cx.redraw();
                return;
            }
        }
        let text = self.selection.selected.as_ref().map_or("", |s| s.text.as_str());
        let bar = SelectionActions::new(cx.theme, self.screen, passage, text, cx.l10n);
        self.overlay = Overlay::SelectionActions(Box::new(bar));
        cx.redraw();
    }
    /// The page text can be selected on; PDFs have no selection (or lookup).
    pub(super) fn selection_context(&self) -> Option<SelectionRequest> {
        if self.layout.busy() || self.pdf.is_some() {
            return None;
        }
        self.shown.as_ref().filter(|p| p.generation == self.cache.generation).map(|p| SelectionRequest {
            generation: p.generation,
            page: p.number,
            id: 0,
        })
    }
}
