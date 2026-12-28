//! X-Ray UI:
//! - `XRayPopup`: compact in-reader sheet shown on character/term lookup with
//!   spoiler-free bio, status, evolution arc, tappable linked entities, and a
//!   shortcut to open the full X-Ray browser or fall back to Dictionary.
//! - `XRayScreen`: full browse screen with tabs (Characters, Timeline,
//!   Locations, Terms, History), spoiler-free position lock toggle, search,
//!   detail view, and manual entry creation.
use super::Page;
use crate::dictionary::{Block, BlockKind};
use crate::geom::Rect;
use crate::gfx::{Family, HAlign, Icon, TextStyle, Weight};
use crate::i18n::L10n;
use crate::platform::{KeyAction, TextInput};
use crate::screens::dictionary::styled_blocks;
use crate::screens::paged_text::PagedText;
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, INK2, LINE, PAPER, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Button, ButtonKind, Keyboard, ListEvent, Row, Segmented, Sheet, TextField};
use crate::zen::xray::{self, Entity, Kind, PositionGate, ReadingPosition, ResolvedEntity, XRayCache};

/// What tapping inside the in-reader `XRayPopup` asks the reader to do.
pub enum PopupEvent {
    Close,
    OpenBrowser,
    FallbackDictionary(String),
}

/// Compact in-reader X-Ray lookup popup.
pub struct XRayPopup {
    screen: Rect,
    sheet: Sheet,
    query: String,
    cache: XRayCache,
    pos: Option<ReadingPosition>,
    entity: ResolvedEntity,
    meta_rect: Rect,
    text: PagedText,
    link_rects: Vec<(String, Rect)>,
    dict_btn: Button,
    browse_btn: Button,
}

impl XRayPopup {
    pub fn new(
        t: &Theme,
        screen: Rect,
        query: String,
        cache: XRayCache,
        pos: Option<ReadingPosition>,
        entity: ResolvedEntity,
    ) -> Self {
        let h = (screen.h * 3 / 5).max(t.mm(85.0)).min(screen.h - t.top_bar);
        let sheet = Sheet::open(entity.name.clone(), h, screen, t);
        let text = Self::build_text(&entity, t);
        let mut popup = Self {
            screen,
            sheet,
            query,
            cache,
            pos,
            entity,
            meta_rect: Rect::default(),
            text,
            link_rects: Vec::new(),
            dict_btn: Button::new("Dictionary", ButtonKind::Secondary),
            browse_btn: Button::new("Browse X-Ray", ButtonKind::Primary),
        };
        popup.place(t);
        popup
    }

    fn build_text(entity: &ResolvedEntity, t: &Theme) -> PagedText {
        let mut raw = Vec::new();
        if !entity.aliases.is_empty() {
            raw.push(Block::plain(format!("Also known as: {}", entity.aliases.join(", "))));
        }
        if !entity.description.is_empty() {
            raw.push(Block::plain(entity.description.clone()));
        }
        if !entity.changes.is_empty() {
            raw.push(Block { kind: BlockKind::Heading, text: "Story updates".into(), spans: Vec::new(), depth: 0 });
            for ch in &entity.changes {
                raw.push(Block::plain(format!("• {ch}")));
            }
        }
        let blocks = styled_blocks(&raw, t, L10n::default()).collect();
        PagedText::new(blocks, "xray entity")
    }

    fn meta_line(&self) -> String {
        let mut meta = vec![self.entity.kind.label().to_owned()];
        if !self.entity.role.is_empty() {
            meta.push(self.entity.role.clone());
        }
        if !self.entity.status.is_empty() {
            meta.push(self.entity.status.clone());
        }
        meta.join(" · ")
    }

    fn place(&mut self, t: &Theme) {
        let c = self.sheet.content(t);
        let btn_y = c.bottom() - t.margin - t.button_h;
        let gap = t.mm(3.0);
        let w = (c.w - gap) / 2;
        self.dict_btn.place(Rect::new(c.x, btn_y, w, t.button_h), t);
        self.browse_btn.place(Rect::new(c.right() - w, btn_y, w, t.button_h), t);

        let meta_h = t.mm(5.4);
        self.meta_rect = Rect::new(c.x, c.y, c.w, meta_h);
        let body_top = self.meta_rect.bottom() + t.mm(1.5);

        self.link_rects.clear();
        let min_text_h = t.mm(24.0);
        let avail_above_btns = (btn_y - body_top - t.mm(3.0)).max(0);
        let row_h = t.mm(7.2);
        let max_links = ((avail_above_btns - min_text_h) / row_h).clamp(0, 3) as usize;
        let shown = self.entity.links.len().min(max_links);
        let links_h = if shown > 0 { shown as i32 * row_h + t.mm(1.5) } else { 0 };
        if shown > 0 {
            let start_y = btn_y - links_h - t.mm(1.5);
            for (i, (name, _)) in self.entity.links.iter().take(shown).enumerate() {
                self.link_rects.push((name.clone(), Rect::new(c.x, start_y + i as i32 * row_h, c.w, row_h)));
            }
        }
        let text_bottom = if shown > 0 { btn_y - links_h - t.mm(2.5) } else { btn_y - t.mm(2.5) };
        let text_rect = Rect::new(c.x, body_top, c.w, (text_bottom - body_top).max(1));
        self.text.place(text_rect, t);
    }

    pub fn rect(&self) -> Rect {
        self.sheet.rect()
    }

    pub fn draw(&mut self, cx: &mut DrawCx) {
        self.sheet.draw(cx);
        let t = cx.theme;
        cx.line(&self.meta_line(), t.small.gray(INK2), self.meta_rect, HAlign::Left);
        cx.hline(self.meta_rect.bottom() + t.mm(0.5), self.meta_rect.x, self.meta_rect.right(), t.hairline, LINE);
        self.text.draw(cx);

        for (i, (name, rect)) in self.link_rects.iter().enumerate() {
            let rel = self.entity.links.get(i).map_or("", |(_, r)| r.as_str());
            let label = if rel.is_empty() { format!("→ {name}") } else { format!("→ {name} ({rel})") };
            cx.canvas.stroke_rounded_rect(*rect, t.radius, t.hairline as f32, LINE);
            cx.line(
                &label,
                TextStyle::new(t.small.size, Weight::SemiBold, Family::Sans).gray(INK),
                rect.inset_xy(t.mm(2.0), 0),
                HAlign::Left,
            );
        }
        self.dict_btn.draw(cx);
        self.browse_btn.draw(cx);
    }

    pub fn on_gesture(&mut self, g: &Gesture, t: &Theme) -> Option<PopupEvent> {
        if self.sheet.on_gesture(g) {
            return Some(PopupEvent::Close);
        }
        self.text.on_gesture(g);
        if self.dict_btn.on_gesture(g) {
            return Some(PopupEvent::FallbackDictionary(self.query.clone()));
        }
        if self.browse_btn.on_gesture(g) {
            return Some(PopupEvent::OpenBrowser);
        }
        if let Gesture::Tap(p) = *g {
            for (name, rect) in &self.link_rects {
                if rect.contains(p)
                    && let Some(target) = self.cache.lookup(name, self.pos.as_ref())
                {
                    let h = (self.screen.h * 3 / 5).max(t.mm(85.0)).min(self.screen.h - t.top_bar);
                    self.sheet = Sheet::open(target.name.clone(), h, self.screen, t);
                    self.text = Self::build_text(&target, t);
                    self.entity = target;
                    self.place(t);
                    return None;
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabKind {
    Characters,
    Timeline,
    Locations,
    Terms,
    History,
}

impl TabKind {
    const ALL: [TabKind; 5] =
        [TabKind::Characters, TabKind::Timeline, TabKind::Locations, TabKind::Terms, TabKind::History];
    fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(TabKind::Characters)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryPrompt {
    Filter,
    AddName,
    AddDesc,
}

enum BrowseItem {
    ToggleSpoiler,
    AddEntry,
    Entity(ResolvedEntity),
    Event,
    BackToList,
    Link(String),
    Note,
}

pub struct XRayScreen {
    page: Page,
    store: Store,
    tabs: Segmented,
    tab: TabKind,
    field: TextField,
    keyboard: Keyboard,
    prompt: EntryPrompt,
    pending_name: String,
    pos: Option<ReadingPosition>,
    spoiler_free: bool,
    cache: XRayCache,
    selected: Option<ResolvedEntity>,
    items: Vec<BrowseItem>,
}

impl XRayScreen {
    pub fn new(t: &Theme, screen: Rect, store: Store, pos: Option<ReadingPosition>) -> Self {
        let pos = pos.or_else(xray::reading_position);
        let (cache, title) = match &pos {
            Some(p) => {
                let loaded =
                    xray::load(&store, &p.book_id, p.book_path.as_deref()).map(|(c, _)| c).unwrap_or_else(|| {
                        XRayCache {
                            book_title: p.book_title.clone(),
                            author: p.book_author.clone(),
                            ..XRayCache::default()
                        }
                    });
                let title =
                    if p.book_title.is_empty() { "X-Ray".to_owned() } else { format!("X-Ray · {}", p.book_title) };
                (loaded, title)
            }
            None => (XRayCache::default(), "X-Ray".to_owned()),
        };
        let page = Page::new(t, screen, &title, 2 * t.target + t.mm(7.5));
        let strip = page.strip(t);
        let mut tabs = Segmented::texts(&["People", "Timeline", "Places", "Terms", "History"], 0);
        tabs.place(Rect::new(strip.x, strip.y + t.mm(2.0), strip.w, t.target));
        let mut field = TextField::new("Filter X-Ray…");
        field.place(Rect::new(strip.x, strip.y + t.target + t.mm(4.5), strip.w, t.target));
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.set_submit("Done");
        keyboard.place(screen, t);
        let mut this = Self {
            page,
            store,
            tabs,
            tab: TabKind::Characters,
            field,
            keyboard,
            prompt: EntryPrompt::Filter,
            pending_name: String::new(),
            pos,
            spoiler_free: true,
            cache,
            selected: None,
            items: Vec::new(),
        };
        this.rows(t);
        this
    }

    fn effective_pos(&self) -> Option<&ReadingPosition> {
        if self.spoiler_free { self.pos.as_ref() } else { None }
    }

    fn reset_prompt(&mut self) {
        if self.prompt != EntryPrompt::Filter {
            self.prompt = EntryPrompt::Filter;
            self.pending_name.clear();
            self.field.placeholder = "Filter X-Ray…".into();
            self.field.set_value("");
            self.keyboard.set_submit("Done");
        }
    }

    fn rows(&mut self, t: &Theme) {
        let (mut rows, mut items) = (Vec::new(), Vec::new());

        if let Some(entity) = &self.selected {
            rows.push(Row::new("‹ Back to list").icon(Icon::ArrowLeft));
            items.push(BrowseItem::BackToList);
            let mut sub = Vec::new();
            sub.push(entity.kind.label().to_owned());
            if !entity.role.is_empty() {
                sub.push(entity.role.clone());
            }
            if !entity.status.is_empty() {
                sub.push(entity.status.clone());
            }
            rows.push(Row::new(entity.name.clone()).sub(sub.join(" · ")));
            items.push(BrowseItem::Note);
            if !entity.aliases.is_empty() {
                rows.push(Row::new("Aliases").sub(entity.aliases.join(", ")));
                items.push(BrowseItem::Note);
            }
            if !entity.description.is_empty() {
                rows.push(Row::new("Overview").sub(entity.description.clone()));
                items.push(BrowseItem::Note);
            }
            for ch in &entity.changes {
                rows.push(Row::new("Story update").sub(ch.clone()));
                items.push(BrowseItem::Note);
            }
            for (target, rel) in &entity.links {
                rows.push(
                    Row::new(target.clone())
                        .sub(if rel.is_empty() { "Related entry".to_owned() } else { rel.clone() })
                        .chevron(),
                );
                items.push(BrowseItem::Link(target.clone()));
            }
            self.items = items;
            self.page.set(rows, t);
            return;
        }

        let pos_note = match (&self.pos, self.spoiler_free) {
            (Some(p), true) if p.chapter_index > 0 => format!("Spoiler-free · Ch. {} (p. {})", p.chapter_index, p.page),
            (Some(p), true) if p.page > 0 => format!("Spoiler-free · p. {}", p.page),
            (_, true) => "Spoiler-free · On".to_owned(),
            (_, false) => "Showing all entries (spoilers visible)".to_owned(),
        };
        rows.push(Row::new("Spoiler protection").sub(pos_note).value(if self.spoiler_free { "On" } else { "Off" }));
        items.push(BrowseItem::ToggleSpoiler);

        if self.pos.is_some() && !self.cache.is_read_only() && self.tab != TabKind::Timeline {
            rows.push(Row::new("Add entry").sub("Saved to xray_cache.json at your current chapter").icon(Icon::Pencil));
            items.push(BrowseItem::AddEntry);
        }

        let filter =
            if self.prompt == EntryPrompt::Filter { self.field.value().trim().to_lowercase() } else { String::new() };
        let pos = self.effective_pos();
        let mut data_count = 0usize;

        match self.tab {
            TabKind::Timeline => {
                let events = self.cache.visible_timeline(pos);
                for ev in events {
                    if !filter.is_empty()
                        && !ev.chapter.to_lowercase().contains(&filter)
                        && !ev.event.to_lowercase().contains(&filter)
                    {
                        continue;
                    }
                    let title = if ev.chapter.is_empty() { "Event".to_owned() } else { ev.chapter.clone() };
                    rows.push(Row::new(title).sub(ev.event));
                    items.push(BrowseItem::Event);
                    data_count += 1;
                }
            }
            other => {
                let kind = match other {
                    TabKind::Characters => Kind::Character,
                    TabKind::Locations => Kind::Location,
                    TabKind::Terms => Kind::Term,
                    TabKind::History => Kind::Historical,
                    TabKind::Timeline => unreachable!(),
                };
                for ent in self.cache.visible_entities(kind, pos) {
                    if !filter.is_empty()
                        && !ent.name.to_lowercase().contains(&filter)
                        && !ent.description.to_lowercase().contains(&filter)
                        && !ent.aliases.iter().any(|a| a.to_lowercase().contains(&filter))
                    {
                        continue;
                    }
                    let sub = if !ent.role.is_empty() {
                        format!("{} — {}", ent.role, ent.description)
                    } else {
                        ent.description.clone()
                    };
                    rows.push(Row::new(ent.name.clone()).sub(sub).chevron());
                    items.push(BrowseItem::Entity(ent));
                    data_count += 1;
                }
            }
        }

        if data_count == 0 {
            let note = if self.pos.is_none() {
                "Open a book first to browse its X-Ray guide (compatible with xray_cache.json)."
            } else {
                "No X-Ray entries yet for this section. Drop an xray_cache.json in the book's .sdr folder or tap Add entry."
            };
            rows.push(Row::new("Nothing here yet").sub(note).dim());
            items.push(BrowseItem::Note);
        }

        self.items = items;
        self.page.set(rows, t);
    }

    fn save_new_entry(&mut self, name: String, desc: String, cx: &mut EventCx) {
        let Some(pos) = &self.pos else { return };
        let gate = (pos.chapter_index > 0 || pos.page > 0).then(|| PositionGate {
            chapter_index: (pos.chapter_index > 0).then_some(pos.chapter_index),
            chapter_title: (!pos.chapter_title.is_empty()).then(|| pos.chapter_title.clone()),
            chapter_pct: Some(pos.chapter_pct),
            page_hint: (pos.page > 0).then_some(pos.page),
            ..PositionGate::default()
        });
        let entity = Entity {
            name: name.clone(),
            description: desc,
            visible_from: gate,
            source: "zenverso".into(),
            ..Entity::default()
        };
        match self.tab {
            TabKind::Characters => self.cache.characters.push(entity),
            TabKind::Locations => self.cache.locations.push(entity),
            TabKind::Terms => self.cache.terms.push(entity),
            TabKind::History => self.cache.historical_figures.push(entity),
            TabKind::Timeline => {}
        }
        match xray::save(&self.store, &pos.book_id, pos.book_path.as_deref(), &self.cache) {
            Ok(_) => cx.toast(format!("Added {name} to X-Ray"), Some(Icon::Check)),
            Err(e) => cx.toast(format!("Couldn't save X-Ray: {e:#}"), None),
        }
    }
}

impl Screen for XRayScreen {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        self.tabs.draw(cx);
        self.field.draw(cx);
        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
        let _ = (INK2, PAPER);
    }

    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.page.top.on_gesture(&g) {
            if self.selected.is_some() {
                self.selected = None;
                self.rows(cx.theme);
                return Action::None;
            }
            return Action::Pop;
        }
        if let Some(idx) = self.tabs.on_gesture(&g) {
            self.tab = TabKind::from_index(idx);
            self.selected = None;
            self.keyboard.visible = false;
            self.field.focused = false;
            self.reset_prompt();
            self.page.list.page = 0;
            self.rows(cx.theme);
            return Action::None;
        }
        if self.field.on_gesture(&g) {
            self.keyboard.visible = true;
            self.field.focused = true;
            return Action::None;
        }
        if self.keyboard.visible {
            if let Some(input) = self.keyboard.on_gesture(&g, cx.theme) {
                self.on_text_input(&input, cx);
            }
            return Action::None;
        }
        let Some(ListEvent::Tapped(i)) = self.page.on_gesture(&g, cx) else { return Action::None };
        match self.items.get(i) {
            Some(BrowseItem::ToggleSpoiler) => {
                self.spoiler_free = !self.spoiler_free;
                self.rows(cx.theme);
            }
            Some(BrowseItem::AddEntry) => {
                self.prompt = EntryPrompt::AddName;
                self.field.placeholder = "Entry name".into();
                self.field.set_value("");
                self.field.focused = true;
                self.keyboard.set_submit("Next");
                self.keyboard.visible = true;
            }
            Some(BrowseItem::Entity(ent)) => {
                self.selected = Some(ent.clone());
                self.page.list.page = 0;
                self.rows(cx.theme);
            }
            Some(BrowseItem::BackToList) => {
                self.selected = None;
                self.rows(cx.theme);
            }
            Some(BrowseItem::Link(name)) => {
                if let Some(ent) = self.cache.lookup(name, self.effective_pos()) {
                    self.selected = Some(ent);
                    self.page.list.page = 0;
                    self.rows(cx.theme);
                } else {
                    cx.toast(format!("{name} isn't unlocked yet"), None);
                }
            }
            Some(BrowseItem::Event | BrowseItem::Note) | None => {}
        }
        Action::None
    }

    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if !self.keyboard.visible {
            return false;
        }
        if matches!(input, TextInput::Dismiss) {
            self.keyboard.visible = false;
            self.field.focused = false;
            self.reset_prompt();
            cx.redraw();
            return true;
        }
        if matches!(input, TextInput::Submit) {
            let val = self.field.value().trim().to_owned();
            match self.prompt {
                EntryPrompt::Filter => {
                    self.keyboard.visible = false;
                    self.field.focused = false;
                    self.rows(cx.theme);
                }
                EntryPrompt::AddName => {
                    if val.is_empty() {
                        self.reset_prompt();
                        self.keyboard.visible = false;
                        self.field.focused = false;
                    } else {
                        self.pending_name = val;
                        self.prompt = EntryPrompt::AddDesc;
                        self.field.placeholder = "Short description".into();
                        self.field.set_value("");
                        self.keyboard.set_submit("Save");
                    }
                }
                EntryPrompt::AddDesc => {
                    let name = std::mem::take(&mut self.pending_name);
                    self.reset_prompt();
                    self.keyboard.visible = false;
                    self.field.focused = false;
                    if !name.is_empty() {
                        self.save_new_entry(name, val, cx);
                        self.rows(cx.theme);
                    }
                }
            }
        } else {
            self.field.edit(input);
            if self.prompt == EntryPrompt::Filter {
                self.rows(cx.theme);
            }
        }
        cx.redraw();
        true
    }

    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }
}
