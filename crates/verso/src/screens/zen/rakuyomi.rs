//! Rakuyomi screen: native manga catalog browser, search, library, and CBZ
//! chapter downloader opening chapters directly in Verso's comic reader.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK2, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Keyboard, ListEvent, Row, Segmented, TextField};
use crate::zen::rakuyomi::{self, Chapter, Manga, RakuyomiConfig};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MangaTab {
    Library,
    Popular,
    Search,
    Settings,
}

impl MangaTab {
    const ALL: [MangaTab; 4] = [MangaTab::Library, MangaTab::Popular, MangaTab::Search, MangaTab::Settings];
    fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(MangaTab::Library)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputMode {
    Search,
    SuwayomiUrl,
}

enum Item {
    Manga(Manga),
    BackToList,
    ToggleSaved,
    Chapter(Chapter),
    RetryPopular,
    CycleLang,
    ToggleDataSaver,
    EditSuwayomi,
    Note,
}

enum Done {
    Popular(anyhow::Result<Vec<Manga>>),
    Search(u64, anyhow::Result<Vec<Manga>>),
    Chapters(String, anyhow::Result<Vec<Chapter>>),
    Downloaded(Box<(Manga, Chapter)>, anyhow::Result<(PathBuf, Option<Box<crate::library::Book>>)>),
}

pub struct RakuyomiScreen {
    page: Page,
    tabs: Segmented,
    tab: MangaTab,
    field: TextField,
    keyboard: Keyboard,
    input_mode: InputMode,
    store: Store,
    waker: Waker,
    cfg: RakuyomiConfig,
    popular: Option<Result<Vec<Manga>, String>>,
    search_results: Option<Result<Vec<Manga>, String>>,
    searching: bool,
    search_gen: u64,
    downloading: std::collections::HashSet<String>,
    selected: Option<Manga>,
    chapters: Option<Result<Vec<Chapter>, String>>,
    items: Vec<Item>,
    jobs: Vec<Job<Done>>,
    open_next: Option<crate::library::Book>,
}

impl RakuyomiScreen {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let cfg = RakuyomiConfig::load(&store);
        let start_tab = if cfg.library.is_empty() { MangaTab::Popular } else { MangaTab::Library };
        let start_idx = if start_tab == MangaTab::Popular { 1 } else { 0 };
        let page = Page::new(t, screen, "Manga", 2 * t.target + t.mm(7.5));
        let strip = page.strip(t);
        let mut tabs = Segmented::texts(&["Library", "Popular", "Search", "Settings"], start_idx);
        tabs.place(Rect::new(strip.x, strip.y + t.mm(2.0), strip.w, t.target));
        let mut field = TextField::new("Search manga…");
        field.place(Rect::new(strip.x, strip.y + t.target + t.mm(4.5), strip.w, t.target));
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.set_submit("Search");
        keyboard.place(screen, t);
        let mut this = Self {
            page,
            tabs,
            tab: start_tab,
            field,
            keyboard,
            input_mode: InputMode::Search,
            store,
            waker,
            cfg,
            popular: None,
            search_results: None,
            searching: false,
            search_gen: 0,
            downloading: std::collections::HashSet::new(),
            selected: None,
            chapters: None,
            items: Vec::new(),
            jobs: Vec::new(),
            open_next: None,
        };
        if start_tab == MangaTab::Popular {
            this.load_popular();
        }
        this.rows(t);
        this
    }

    fn reset_search_field(&mut self) {
        if self.input_mode != InputMode::Search {
            self.input_mode = InputMode::Search;
            self.field.placeholder = "Search manga…".into();
            self.field.set_value("");
            self.keyboard.set_submit("Search");
        }
    }

    fn start_wifi_job(&mut self, tag: &'static str, work: impl FnOnce() -> Done + Send + 'static) {
        let wifi = self.store.wifi();
        self.jobs.push(Job::start(&self.waker, move || {
            let hold = wifi.hold(tag);
            let _ = hold.wait_connected(std::time::Duration::from_secs(25));
            work()
        }));
    }

    fn load_popular(&mut self) {
        let cfg = self.cfg.clone();
        self.popular = None;
        self.start_wifi_job("rakuyomi popular", move || Done::Popular(rakuyomi::popular(&cfg)));
    }

    fn open_manga(&mut self, manga: Manga, t: &Theme) {
        let cfg = self.cfg.clone();
        let m_clone = manga.clone();
        self.selected = Some(manga);
        self.chapters = None;
        self.page.list.page = 0;
        self.start_wifi_job("rakuyomi chapters", move || {
            let id = m_clone.id.clone();
            Done::Chapters(id, rakuyomi::chapters(&cfg, &m_clone))
        });
        self.rows(t);
    }

    fn rows(&mut self, t: &Theme) {
        let (mut rows, mut items) = (Vec::new(), Vec::new());

        if let Some(manga) = &self.selected {
            rows.push(Row::new("‹ Back to manga").icon(Icon::ArrowLeft));
            items.push(Item::BackToList);
            let saved = self.cfg.in_library(&manga.id);
            let meta_sub = match (manga.author.trim(), manga.status.trim()) {
                ("", "") => String::new(),
                (a, "") => a.to_owned(),
                ("", s) => s.to_owned(),
                (a, s) => format!("{a} · {s}"),
            };
            rows.push(Row::new(manga.title.clone()).sub(meta_sub).value(if saved {
                "In Library ✓"
            } else {
                "+ Library"
            }));
            items.push(Item::ToggleSaved);

            match &self.chapters {
                None => {
                    rows.push(Row::new("Loading chapters…").dim());
                    items.push(Item::Note);
                }
                Some(Err(e)) => {
                    rows.push(Row::new("Couldn't load chapters").sub(e.clone()).dim());
                    items.push(Item::Note);
                }
                Some(Ok(list)) if list.is_empty() => {
                    rows.push(Row::new("No chapters in this language").sub("Try changing language in Settings").dim());
                    items.push(Item::Note);
                }
                Some(Ok(list)) => {
                    for ch in list {
                        let cached = rakuyomi::chapter_cbz_path(&self.store, manga, ch).is_file();
                        let dl_key = format!("{}|{}", manga.id, ch.id);
                        let status = if cached {
                            "Downloaded"
                        } else if self.downloading.contains(&dl_key) {
                            "Downloading…"
                        } else {
                            "Tap to download & read"
                        };
                        let sub =
                            if ch.pages > 0 { format!("{} pages · {status}", ch.pages) } else { status.to_owned() };
                        rows.push(Row::new(ch.display_title()).sub(sub).icon(if cached {
                            Icon::BookOpen
                        } else {
                            Icon::Globe
                        }));
                        items.push(Item::Chapter(ch.clone()));
                    }
                }
            }
            self.items = items;
            self.page.set(rows, t);
            return;
        }

        match self.tab {
            MangaTab::Library => {
                if self.cfg.library.is_empty() {
                    rows.push(
                        Row::new("No saved manga yet")
                            .sub("Browse Popular or Search and add manga to your library")
                            .dim(),
                    );
                    items.push(Item::Note);
                } else {
                    for m in &self.cfg.library {
                        rows.push(Row::new(m.title.clone()).sub(m.author.clone()).icon(Icon::BookOpen).chevron());
                        items.push(Item::Manga(m.clone()));
                    }
                }
            }
            MangaTab::Popular => match &self.popular {
                None => {
                    rows.push(Row::new("Loading popular manga…").dim());
                    items.push(Item::Note);
                }
                Some(Err(e)) => {
                    rows.push(Row::new("Couldn't load catalog — tap to retry").sub(e.clone()).icon(Icon::Globe));
                    items.push(Item::RetryPopular);
                }
                Some(Ok(list)) => {
                    for m in list {
                        rows.push(Row::new(m.title.clone()).sub(m.author.clone()).icon(Icon::Globe).chevron());
                        items.push(Item::Manga(m.clone()));
                    }
                }
            },
            MangaTab::Search => match &self.search_results {
                None if self.searching => {
                    rows.push(Row::new("Searching manga…").dim());
                    items.push(Item::Note);
                }
                None => {
                    rows.push(
                        Row::new("Tap the search box above").sub("Searches MangaDex (or your Suwayomi server)").dim(),
                    );
                    items.push(Item::Note);
                }
                Some(Err(e)) => {
                    rows.push(Row::new("Search failed").sub(e.clone()).dim());
                    items.push(Item::Note);
                }
                Some(Ok(list)) if list.is_empty() => {
                    rows.push(Row::new("No manga found").dim());
                    items.push(Item::Note);
                }
                Some(Ok(list)) => {
                    for m in list {
                        rows.push(Row::new(m.title.clone()).sub(m.author.clone()).icon(Icon::Globe).chevron());
                        items.push(Item::Manga(m.clone()));
                    }
                }
            },
            MangaTab::Settings => {
                let lang = rakuyomi::LANGUAGES
                    .iter()
                    .find(|(k, _)| *k == self.cfg.language)
                    .map_or(self.cfg.language.as_str(), |(_, l)| *l);
                rows.push(Row::new("Chapter language").value(lang));
                items.push(Item::CycleLang);
                rows.push(
                    Row::new("Data-saver pages")
                        .sub("Smaller chapter images, faster on e-ink")
                        .value(if self.cfg.data_saver { "On" } else { "Off" }),
                );
                items.push(Item::ToggleDataSaver);
                rows.push(
                    Row::new("Suwayomi server URL (optional)")
                        .sub(if self.cfg.suwayomi_url.is_empty() {
                            "Leave blank to use MangaDex directly"
                        } else {
                            &self.cfg.suwayomi_url
                        })
                        .chevron(),
                );
                items.push(Item::EditSuwayomi);
            }
        }

        self.items = items;
        self.page.set(rows, t);
    }
}

impl Screen for RakuyomiScreen {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        self.tabs.draw(cx);
        self.field.draw(cx);
        if self.items.is_empty() {
            let t = cx.theme;
            let b = self.page.body();
            cx.paragraph(
                "Browse and download manga chapters as CBZ files straight into Verso's comic reader.",
                t.body.gray(INK2),
                Rect::new(b.x + t.margin, b.y + t.mm(6.0), b.w - 2 * t.margin, t.mm(24.0)),
                HAlign::Left,
            );
        }
        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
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
            self.tab = MangaTab::from_index(idx);
            self.selected = None;
            self.keyboard.visible = false;
            self.field.focused = false;
            self.reset_search_field();
            self.page.list.page = 0;
            if self.tab == MangaTab::Popular && matches!(self.popular, None | Some(Err(_))) {
                self.load_popular();
            }
            if self.tab == MangaTab::Search {
                self.field.focused = true;
                self.keyboard.visible = true;
            }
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
            Some(Item::Manga(m)) => {
                let m = m.clone();
                self.open_manga(m, cx.theme);
            }
            Some(Item::BackToList) => {
                self.selected = None;
                self.rows(cx.theme);
            }
            Some(Item::RetryPopular) => {
                self.load_popular();
                self.rows(cx.theme);
            }
            Some(Item::ToggleSaved) => {
                if let Some(m) = self.selected.clone() {
                    let added = self.cfg.toggle_library(&m);
                    let _ = self.cfg.save(&self.store);
                    cx.toast(
                        if added { "Added to Manga library" } else { "Removed from Manga library" },
                        Some(Icon::Check),
                    );
                    self.rows(cx.theme);
                }
            }
            Some(Item::Chapter(ch)) => {
                if let Some(manga) = self.selected.clone() {
                    let ch = ch.clone();
                    let cbz = rakuyomi::chapter_cbz_path(&self.store, &manga, &ch);
                    let display_title = format!("{} — {}", manga.title, ch.display_title());
                    if cbz.is_file() {
                        let book =
                            crate::zen::sources::find_in_library(&self.store, &cbz, &display_title, &manga.author)
                                .unwrap_or_else(|| rakuyomi::book_for_cbz(cbz, &manga, &ch));
                        return Action::OpenBook(Box::new(book));
                    }
                    let dl_key = format!("{}|{}", manga.id, ch.id);
                    if !self.downloading.insert(dl_key) {
                        cx.toast("Already downloading this chapter…", None);
                        return Action::None;
                    }
                    let (store, cfg) = (self.store.clone(), self.cfg.clone());
                    cx.toast(format!("Downloading {}…", ch.display_title()), None);
                    self.rows(cx.theme);
                    self.start_wifi_job("rakuyomi download", move || {
                        let res = rakuyomi::download_chapter(&store, &cfg, &manga, &ch).map(|path| {
                            let indexed =
                                crate::zen::sources::register_in_library(&store, &path, &display_title, &manga.author)
                                    .map(Box::new);
                            (path, indexed)
                        });
                        Done::Downloaded(Box::new((manga, ch)), res)
                    });
                }
            }
            Some(Item::CycleLang) => {
                let idx = rakuyomi::LANGUAGES.iter().position(|(k, _)| *k == self.cfg.language).unwrap_or(0);
                self.cfg.language = rakuyomi::LANGUAGES[(idx + 1) % rakuyomi::LANGUAGES.len()].0.to_owned();
                let _ = self.cfg.save(&self.store);
                self.popular = None;
                self.rows(cx.theme);
            }
            Some(Item::ToggleDataSaver) => {
                self.cfg.data_saver = !self.cfg.data_saver;
                let _ = self.cfg.save(&self.store);
                self.rows(cx.theme);
            }
            Some(Item::EditSuwayomi) => {
                self.input_mode = InputMode::SuwayomiUrl;
                self.field.placeholder = "http://192.168.1.100:4567".into();
                self.field.set_value(self.cfg.suwayomi_url.clone());
                self.field.focused = true;
                self.keyboard.set_submit("Save");
                self.keyboard.visible = true;
            }
            Some(Item::Note) | None => {}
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
            self.reset_search_field();
            cx.redraw();
            return true;
        }
        if matches!(input, TextInput::Submit) {
            let val = self.field.value().trim().to_owned();
            self.keyboard.visible = false;
            self.field.focused = false;
            match self.input_mode {
                InputMode::Search => {
                    if !val.is_empty() {
                        self.tab = MangaTab::Search;
                        self.tabs.selected = 2;
                        self.selected = None;
                        self.page.list.page = 0;
                        self.search_results = None;
                        self.searching = true;
                        self.search_gen = self.search_gen.wrapping_add(1);
                        let epoch = self.search_gen;
                        let cfg = self.cfg.clone();
                        self.start_wifi_job("rakuyomi search", move || {
                            Done::Search(epoch, rakuyomi::search(&cfg, &val))
                        });
                        self.rows(cx.theme);
                    }
                }
                InputMode::SuwayomiUrl => {
                    self.cfg.suwayomi_url = val;
                    let _ = self.cfg.save(&self.store);
                    self.reset_search_field();
                    self.popular = None;
                    cx.toast("Saved Suwayomi URL", Some(Icon::Check));
                    self.rows(cx.theme);
                }
            }
        } else {
            self.field.edit(input);
        }
        cx.redraw();
        true
    }

    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }

    fn on_background(&mut self, cx: &mut EventCx) {
        let mut done = Vec::new();
        self.jobs.retain(|job| match job.take() {
            Some(res) => {
                done.push(res);
                false
            }
            None => true,
        });
        for result in done {
            match result {
                Done::Popular(res) => {
                    self.popular = Some(res.map_err(|e| failed(&e)));
                    self.rows(cx.theme);
                }
                Done::Search(epoch, res) => {
                    if epoch == self.search_gen {
                        self.searching = false;
                        self.search_results = Some(res.map_err(|e| failed(&e)));
                        self.rows(cx.theme);
                    }
                }
                Done::Chapters(id, res) => {
                    if self.selected.as_ref().is_some_and(|m| m.id == id) {
                        self.chapters = Some(res.map_err(|e| failed(&e)));
                        self.rows(cx.theme);
                    }
                }
                Done::Downloaded(pair, Ok((path, indexed))) => {
                    let (manga, ch) = *pair;
                    self.downloading.remove(&format!("{}|{}", manga.id, ch.id));
                    cx.toast(format!("Opening {}…", ch.display_title()), Some(Icon::Check));
                    self.open_next =
                        Some(indexed.map(|b| *b).unwrap_or_else(|| rakuyomi::book_for_cbz(path, &manga, &ch)));
                    self.rows(cx.theme);
                }
                Done::Downloaded(pair, Err(e)) => {
                    let (manga, ch) = *pair;
                    self.downloading.remove(&format!("{}|{}", manga.id, ch.id));
                    cx.toast(format!("Download failed: {}", failed(&e)), None);
                    self.rows(cx.theme);
                }
            }
            cx.redraw();
        }
    }

    fn deadline(&self) -> Option<std::time::Instant> {
        self.open_next.as_ref().map(|_| std::time::Instant::now())
    }

    fn on_tick(&mut self, _cx: &mut EventCx) -> Action {
        if let Some(book) = self.open_next.take() {
            return Action::OpenBook(Box::new(book));
        }
        Action::None
    }

    fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }
}
