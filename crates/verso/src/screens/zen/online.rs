//! Get books: unified search over this device, Project Gutenberg, Internet
//! Archive, Z-Library, Anna's Archive, and the reader's own OPDS catalogues.
//! Also provides standalone Z-Library and Anna's Archive entry points opened
//! directly from the top-level drawer.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::library::Book;
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::{Catalog, Store};
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK2, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Keyboard, ListEvent, Row, Segmented, TextField};
use crate::zen::annas::{self, AnnasConfig, SearchResult as AnnasItem};
use crate::zen::sources::{self, Found, Source};
use crate::zen::zlibrary::{self, BookItem as ZLibItem, Booklist as ZLibList, Section as ZLibSection, ZLibConfig};
use std::path::PathBuf;

/// Books shown from this device before the online ones in All mode.
const LOCAL: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnlineTab {
    All,
    ZLibrary,
    Annas,
    Catalogs,
}

impl OnlineTab {
    const ALL_TABS: [OnlineTab; 4] = [OnlineTab::All, OnlineTab::ZLibrary, OnlineTab::Annas, OnlineTab::Catalogs];
    fn index(self) -> usize {
        Self::ALL_TABS.iter().position(|t| *t == self).unwrap_or(0)
    }
    fn from_index(i: usize) -> Self {
        Self::ALL_TABS.get(i).copied().unwrap_or(OnlineTab::All)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prompt {
    Search,
    ZLibEmail,
    ZLibPassword,
    ZLibUserId,
    ZLibUserKey,
    ZLibBaseUrl,
    AnnasKey,
    AnnasMirror,
}

enum Item {
    Local(Box<Book>),
    Online(Found),
    Catalog(Catalog),
    ZLibBook(ZLibItem),
    ZLibBooklist(ZLibList),
    ZLibSectionPick(ZLibSection),
    ZLibCycleLang,
    ZLibCycleFormat,
    ZLibAccountToggle,
    ZLibEdit(Prompt),
    ZLibDiscover,
    ZLibLogout,
    AnnasBook(AnnasItem),
    AnnasCycleLang,
    AnnasCycleFormat,
    AnnasCycleSort,
    AnnasNextMirror,
    AnnasSettingsToggle,
    AnnasEdit(Prompt),
    Note,
}

enum Done {
    Found(Source, anyhow::Result<Vec<Found>>),
    ZLibBooks(ZLibSection, anyhow::Result<Vec<ZLibItem>>),
    ZLibLists(anyhow::Result<Vec<ZLibList>>),
    ZLibLogin(anyhow::Result<ZLibConfig>),
    ZLibDomain(anyhow::Result<String>),
    AnnasSearch(anyhow::Result<(Vec<AnnasItem>, String)>),
    Saved(anyhow::Result<PathBuf>),
}

type Answer = Option<Result<Vec<Found>, String>>;

pub struct Online {
    page: Page,
    screen: Rect,
    standalone: bool,
    tab: OnlineTab,
    tabs: Segmented,
    field: TextField,
    keyboard: Keyboard,
    prompt: Prompt,
    pending_email: String,
    store: Store,
    waker: Waker,
    local: Vec<Book>,
    found: Vec<(Source, Answer)>,
    // Z-Library state
    zlib: ZLibConfig,
    zlib_section: ZLibSection,
    zlib_account: bool,
    zlib_books: Option<Result<Vec<ZLibItem>, String>>,
    zlib_lists: Option<Result<Vec<ZLibList>, String>>,
    zlib_list_title: Option<String>,
    // Anna's Archive state
    annas: AnnasConfig,
    annas_settings: bool,
    annas_results: Option<Result<Vec<AnnasItem>, String>>,
    annas_last_mirror: Option<String>,
    // Shared list state
    items: Vec<Item>,
    jobs: Vec<Job<Done>>,
}

impl Online {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        Self::build(t, screen, store, waker, OnlineTab::All, false)
    }

    pub fn zlibrary(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        Self::build(t, screen, store, waker, OnlineTab::ZLibrary, true)
    }

    pub fn annas(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        Self::build(t, screen, store, waker, OnlineTab::Annas, true)
    }

    fn build(t: &Theme, screen: Rect, store: Store, waker: Waker, tab: OnlineTab, standalone: bool) -> Self {
        let title = match (standalone, tab) {
            (true, OnlineTab::ZLibrary) => "Z-Library",
            (true, OnlineTab::Annas) => "Anna's Archive",
            _ => "Get books",
        };
        let reserved = if standalone { t.target + t.mm(5.0) } else { 2 * t.target + t.mm(7.5) };
        let page = Page::new(t, screen, title, reserved);
        let strip = page.strip(t);
        let mut tabs = Segmented::texts(&["All", "Z-Library", "Anna's", "Catalogs"], tab.index());
        let field_y = if standalone {
            strip.y + t.mm(2.5)
        } else {
            tabs.place(Rect::new(strip.x, strip.y + t.mm(2.0), strip.w, t.target));
            strip.y + t.target + t.mm(4.5)
        };
        let mut field = TextField::new("Title or author");
        field.place(Rect::new(strip.x, field_y, strip.w, t.target));
        field.focused = !standalone && tab == OnlineTab::All;
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.set_submit("Search");
        keyboard.visible = field.focused;
        keyboard.place(screen, t);
        let zlib = ZLibConfig::load(&store);
        let annas = AnnasConfig::load(&store);
        let mut this = Self {
            page,
            screen,
            standalone,
            tab,
            tabs,
            field,
            keyboard,
            prompt: Prompt::Search,
            pending_email: String::new(),
            store,
            waker,
            local: Vec::new(),
            found: Vec::new(),
            zlib,
            zlib_section: ZLibSection::Search,
            zlib_account: false,
            zlib_books: None,
            zlib_lists: None,
            zlib_list_title: None,
            annas,
            annas_settings: false,
            annas_results: None,
            annas_last_mirror: None,
            items: Vec::new(),
            jobs: Vec::new(),
        };
        this.rows(t);
        this
    }

    fn start_wifi_job(&mut self, tag: &'static str, work: impl FnOnce() -> Done + Send + 'static) {
        let wifi = self.store.wifi();
        self.jobs.push(Job::start(&self.waker, move || {
            let hold = wifi.hold(tag);
            let _ = hold.wait_connected(std::time::Duration::from_secs(25));
            work()
        }));
    }

    fn begin_prompt(&mut self, prompt: Prompt, placeholder: &'static str, initial: &str, submit: &'static str) {
        self.prompt = prompt;
        self.field.placeholder = placeholder.into();
        self.field.masked = matches!(prompt, Prompt::ZLibPassword | Prompt::ZLibUserKey | Prompt::AnnasKey);
        self.field.set_value(initial);
        self.field.focused = true;
        self.keyboard.set_submit(submit);
        self.keyboard.visible = true;
    }

    fn reset_search_field(&mut self) {
        self.prompt = Prompt::Search;
        self.field.placeholder = "Title or author".into();
        self.field.masked = false;
        self.keyboard.set_submit("Search");
    }

    fn submit_prompt(&mut self, cx: &mut EventCx) {
        let value = self.field.value().trim().to_owned();
        self.keyboard.visible = false;
        self.field.focused = false;
        match self.prompt {
            Prompt::Search => {
                if !value.is_empty() {
                    self.run_search(&value, cx);
                }
            }
            Prompt::ZLibEmail => {
                if value.is_empty() {
                    self.reset_search_field();
                    return;
                }
                self.pending_email = value;
                self.begin_prompt(Prompt::ZLibPassword, "Z-Library password", "", "Sign in");
            }
            Prompt::ZLibPassword => {
                let email = std::mem::take(&mut self.pending_email);
                let cfg = self.zlib.clone();
                self.field.set_value("");
                self.reset_search_field();
                if email.is_empty() || value.is_empty() {
                    return;
                }
                cx.toast("Signing in to Z-Library…", None);
                self.start_wifi_job("zlibrary login", move || Done::ZLibLogin(zlibrary::login(&cfg, &email, &value)));
            }
            Prompt::ZLibUserId => {
                self.zlib.remix_userid = value;
                let _ = self.zlib.save(&self.store);
                self.field.set_value("");
                self.reset_search_field();
                cx.toast("Saved remix_userid", Some(Icon::Check));
                self.rows(cx.theme);
            }
            Prompt::ZLibUserKey => {
                self.zlib.remix_userkey = value;
                let _ = self.zlib.save(&self.store);
                self.field.set_value("");
                self.reset_search_field();
                cx.toast("Saved remix_userkey", Some(Icon::Check));
                self.rows(cx.theme);
            }
            Prompt::ZLibBaseUrl => {
                if !value.is_empty() {
                    self.zlib.base_url = value;
                    let _ = self.zlib.save(&self.store);
                    cx.toast("Updated Z-Library base URL", Some(Icon::Check));
                }
                self.field.set_value("");
                self.reset_search_field();
                self.rows(cx.theme);
            }
            Prompt::AnnasKey => {
                self.annas.supporter_key = value;
                let _ = self.annas.save(&self.store);
                self.field.set_value("");
                self.reset_search_field();
                cx.toast("Saved Anna's Archive key", Some(Icon::Check));
                self.rows(cx.theme);
            }
            Prompt::AnnasMirror => {
                if !value.is_empty() {
                    let mirror = if value.starts_with("http") { value } else { format!("https://{value}") };
                    if let Some(pos) = self.annas.mirrors.iter().position(|m| m == &mirror) {
                        self.annas.active_mirror = pos;
                    } else {
                        self.annas.mirrors.insert(0, mirror);
                        self.annas.active_mirror = 0;
                    }
                    let _ = self.annas.save(&self.store);
                    cx.toast("Added Anna's Archive mirror", Some(Icon::Check));
                }
                self.field.set_value("");
                self.reset_search_field();
                self.rows(cx.theme);
            }
        }
    }

    fn run_search(&mut self, words: &str, cx: &mut EventCx) {
        self.page.list.page = 0;
        match self.tab {
            OnlineTab::All => {
                let folded = crate::library::search::fold(words);
                let matches = |b: &Book| {
                    let text = crate::library::search::fold(&format!("{} {}", b.metadata.title, b.metadata.authors));
                    folded.split_whitespace().all(|w| text.contains(w))
                };
                self.local =
                    self.store.library().books.into_iter().filter(|b| b.available && matches(b)).take(LOCAL).collect();
                self.found = Source::ALL.map(|s| (s, None)).to_vec();
                self.jobs.clear();
                for source in Source::ALL {
                    let words = words.to_owned();
                    self.start_wifi_job("book search", move || Done::Found(source, sources::search(source, &words)));
                }
                if self.zlib.has_auth() {
                    let (cfg, q) = (self.zlib.clone(), words.to_owned());
                    self.zlib_section = ZLibSection::Search;
                    self.zlib_books = None;
                    self.start_wifi_job("zlibrary search", move || {
                        Done::ZLibBooks(ZLibSection::Search, zlibrary::search(&cfg, &q, 1))
                    });
                }
                let (annas_cfg, q) = (self.annas.clone(), words.to_owned());
                self.annas_results = None;
                self.start_wifi_job("annas search", move || Done::AnnasSearch(annas::search(&annas_cfg, &q)));
            }
            OnlineTab::ZLibrary => {
                self.zlib_account = false;
                self.zlib_section = ZLibSection::Search;
                self.zlib_list_title = None;
                self.zlib_books = None;
                cx.toast("Searching Z-Library…", None);
                let (cfg, q) = (self.zlib.clone(), words.to_owned());
                self.start_wifi_job("zlibrary search", move || {
                    Done::ZLibBooks(ZLibSection::Search, zlibrary::search(&cfg, &q, 1))
                });
            }
            OnlineTab::Annas => {
                self.annas_settings = false;
                self.annas_results = None;
                cx.toast("Searching Anna's Archive…", None);
                let (cfg, q) = (self.annas.clone(), words.to_owned());
                self.start_wifi_job("annas search", move || Done::AnnasSearch(annas::search(&cfg, &q)));
            }
            OnlineTab::Catalogs => {}
        }
        self.rows(cx.theme);
    }

    fn fetch_zlib_section(&mut self, section: ZLibSection, cx: &mut EventCx) {
        self.zlib_section = section;
        self.zlib_account = false;
        self.zlib_list_title = None;
        self.page.list.page = 0;
        let cfg = self.zlib.clone();
        match section {
            ZLibSection::Search => {
                let q = self.field.value().trim().to_owned();
                if !q.is_empty() {
                    self.zlib_books = None;
                    self.start_wifi_job("zlibrary search", move || {
                        Done::ZLibBooks(ZLibSection::Search, zlibrary::search(&cfg, &q, 1))
                    });
                }
            }
            ZLibSection::Popular => {
                self.zlib_books = None;
                self.start_wifi_job("zlibrary popular", move || {
                    Done::ZLibBooks(ZLibSection::Popular, zlibrary::most_popular(&cfg))
                });
            }
            ZLibSection::Recommended => {
                self.zlib_books = None;
                self.start_wifi_job("zlibrary recommended", move || {
                    Done::ZLibBooks(ZLibSection::Recommended, zlibrary::recommended(&cfg))
                });
            }
            ZLibSection::Favorites => {
                self.zlib_books = None;
                self.start_wifi_job("zlibrary saved", move || {
                    Done::ZLibBooks(ZLibSection::Favorites, zlibrary::favorites(&cfg, 1))
                });
            }
            ZLibSection::Booklists => {
                self.zlib_lists = None;
                self.start_wifi_job("zlibrary lists", move || Done::ZLibLists(zlibrary::booklists(&cfg)));
            }
        }
        self.rows(cx.theme);
    }

    fn rows(&mut self, t: &Theme) {
        let (mut rows, mut items) = (Vec::new(), Vec::new());
        match self.tab {
            OnlineTab::All => self.rows_all(&mut rows, &mut items),
            OnlineTab::ZLibrary => self.rows_zlib(&mut rows, &mut items),
            OnlineTab::Annas => self.rows_annas(&mut rows, &mut items),
            OnlineTab::Catalogs => self.rows_catalogs(&mut rows, &mut items),
        }
        self.items = items;
        self.page.set(rows, t);
    }

    fn rows_all(&self, rows: &mut Vec<Row>, items: &mut Vec<Item>) {
        for book in &self.local {
            rows.push(Row::new(book.metadata.title.clone()).sub(book.metadata.authors.clone()).value("On this device"));
            items.push(Item::Local(Box::new(book.clone())));
        }
        for (source, state) in &self.found {
            let note = match state {
                None => "Searching…".to_owned(),
                Some(Err(e)) => format!("Not available: {e}"),
                Some(Ok(found)) if found.is_empty() => "Nothing found".to_owned(),
                Some(Ok(found)) => {
                    for f in found {
                        rows.push(Row::new(f.title.clone()).sub(format!("{} · {}", f.author, source.name())).icon(Icon::Globe));
                        items.push(Item::Online(f.clone()));
                    }
                    continue;
                }
            };
            rows.push(Row::new(source.name()).sub(note).dim());
            items.push(Item::Note);
        }
        if let Some(res) = &self.zlib_books {
            match res {
                Ok(list) => {
                    for b in list.iter().take(10) {
                        rows.push(Row::new(b.title.clone()).sub(format!("{} · Z-Library", b.subtitle())).icon(Icon::BookOpen));
                        items.push(Item::ZLibBook(b.clone()));
                    }
                }
                Err(e) => {
                    rows.push(Row::new("Z-Library").sub(e.clone()).dim());
                    items.push(Item::Note);
                }
            }
        }
        if let Some(res) = &self.annas_results {
            match res {
                Ok(list) => {
                    for b in list.iter().take(10) {
                        rows.push(
                            Row::new(b.title.clone())
                                .sub(format!("{} · Anna's Archive", b.subtitle()))
                                .icon(Icon::Globe),
                        );
                        items.push(Item::AnnasBook(b.clone()));
                    }
                }
                Err(e) => {
                    rows.push(Row::new("Anna's Archive").sub(e.clone()).dim());
                    items.push(Item::Note);
                }
            }
        }
        self.rows_catalogs(rows, items);
    }

    fn rows_catalogs(&self, rows: &mut Vec<Row>, items: &mut Vec<Item>) {
        for catalog in self.store.catalogs() {
            let name = if catalog.name.trim().is_empty() { catalog.url.clone() } else { catalog.name.clone() };
            rows.push(Row::new(name).sub("Your OPDS catalogue: tap to browse or search").icon(Icon::Library).chevron());
            items.push(Item::Catalog(catalog));
        }
    }

    fn rows_zlib(&self, rows: &mut Vec<Row>, items: &mut Vec<Item>) {
        let lang_label = zlibrary::LANGUAGES
            .iter()
            .find(|(k, _)| *k == self.zlib.language)
            .map_or("Any language", |(_, l)| *l);
        let fmt_label = zlibrary::FORMATS
            .iter()
            .find(|(k, _)| *k == self.zlib.format)
            .map_or("Any format", |(_, l)| *l);
        let sec_label = match self.zlib_section {
            ZLibSection::Search => "Search",
            ZLibSection::Popular => "Most Popular",
            ZLibSection::Recommended => "Recommended",
            ZLibSection::Favorites => "Saved / Favorites",
            ZLibSection::Booklists => "Booklists",
        };
        let auth_short = if self.zlib.has_auth() {
            if self.zlib.email.is_empty() {
                format!("ID {}", self.zlib.remix_userid)
            } else {
                self.zlib.email.clone()
            }
        } else if self.zlib.has_email_password() {
            format!("{} (auto-login)", self.zlib.email)
        } else {
            "Not signed in".to_owned()
        };

        rows.push(
            Row::new(if self.zlib_account {
                "‹ Back to Z-Library results".to_owned()
            } else {
                format!("{sec_label} · {fmt_label} · {lang_label}")
            })
            .sub(if self.zlib_account {
                format!("{auth_short} · {}", self.zlib.normalized_base())
            } else {
                format!("{auth_short} · Tap for sections, filters & account")
            })
            .icon(Icon::ZenGear)
            .chevron(),
        );
        items.push(Item::ZLibAccountToggle);

        if self.zlib_account {
            for sec in ZLibSection::ALL {
                let label = format!(
                    "{}{}",
                    if sec == self.zlib_section { "● " } else { "" },
                    match sec {
                        ZLibSection::Search => "Search results",
                        ZLibSection::Popular => "Most Popular",
                        ZLibSection::Recommended => "Recommended for you",
                        ZLibSection::Favorites => "My Books — Saved / Favorites",
                        ZLibSection::Booklists => "My Books — Booklists",
                    }
                );
                rows.push(Row::new(label).chevron());
                items.push(Item::ZLibSectionPick(sec));
            }
            rows.push(Row::new("Language filter").value(lang_label));
            items.push(Item::ZLibCycleLang);
            rows.push(Row::new("Format filter").value(fmt_label));
            items.push(Item::ZLibCycleFormat);
            rows.push(Row::new("Sign in with email & password").sub("POST /eapi/user/login").chevron());
            items.push(Item::ZLibEdit(Prompt::ZLibEmail));
            rows.push(
                Row::new("Set remix_userid")
                    .sub("Manual session token (auto-imported from KOReader)")
                    .value(if self.zlib.remix_userid.is_empty() { "Not set" } else { &self.zlib.remix_userid }),
            );
            items.push(Item::ZLibEdit(Prompt::ZLibUserId));
            rows.push(
                Row::new("Set remix_userkey")
                    .sub("Manual session key")
                    .value(if self.zlib.remix_userkey.is_empty() { "Not set" } else { "Configured" }),
            );
            items.push(Item::ZLibEdit(Prompt::ZLibUserKey));
            rows.push(Row::new("Base URL").sub(self.zlib.normalized_base()).chevron());
            items.push(Item::ZLibEdit(Prompt::ZLibBaseUrl));
            rows.push(Row::new("Auto-discover working domain").sub("Checks /eapi/info/domains/singlelogin & mirrors").icon(Icon::Globe));
            items.push(Item::ZLibDiscover);
            if self.zlib.has_auth() || self.zlib.has_email_password() {
                rows.push(Row::new("Sign out").sub("Clears saved Z-Library credentials in ZenVerso"));
                items.push(Item::ZLibLogout);
            }
            return;
        }

        if self.zlib_section == ZLibSection::Booklists && self.zlib_list_title.is_none() {
            match &self.zlib_lists {
                None if !self.jobs.is_empty() => {
                    rows.push(Row::new("Loading booklists…").dim());
                    items.push(Item::Note);
                }
                None => {}
                Some(Err(e)) => {
                    rows.push(Row::new("Booklists unavailable").sub(e.clone()).dim());
                    items.push(Item::Note);
                }
                Some(Ok(lists)) if lists.is_empty() => {
                    rows.push(Row::new("No booklists found").dim());
                    items.push(Item::Note);
                }
                Some(Ok(lists)) => {
                    for list in lists {
                        rows.push(
                            Row::new(list.title.clone())
                                .sub(format!("{} books", list.count))
                                .icon(Icon::Library)
                                .chevron(),
                        );
                        items.push(Item::ZLibBooklist(list.clone()));
                    }
                }
            }
            return;
        }

        if let Some(title) = &self.zlib_list_title {
            rows.push(Row::new(format!("Booklist: {title}")).dim());
            items.push(Item::Note);
        }

        match &self.zlib_books {
            None if !self.jobs.is_empty() => {
                rows.push(Row::new("Searching Z-Library…").dim());
                items.push(Item::Note);
            }
            None => {
                if !self.zlib.has_auth() && !self.zlib.has_email_password() {
                    rows.push(
                        Row::new("Sign in to search & download")
                            .sub("Tap here to sign in with email/password or set remix_userid/key")
                            .icon(Icon::ZenGear)
                            .chevron(),
                    );
                    items.push(Item::ZLibAccountToggle);
                }
                rows.push(
                    Row::new("Browse Most Popular")
                        .sub("Works even without signing in")
                        .icon(Icon::BookOpen)
                        .chevron(),
                );
                items.push(Item::ZLibSectionPick(ZLibSection::Popular));
            }
            Some(Err(e)) => {
                rows.push(Row::new("Z-Library error").sub(e.clone()).dim());
                items.push(Item::Note);
                if !self.zlib.has_auth() {
                    rows.push(
                        Row::new("Open Account & domain settings")
                            .sub("Sign in or auto-discover a working domain")
                            .icon(Icon::ZenGear)
                            .chevron(),
                    );
                    items.push(Item::ZLibAccountToggle);
                }
            }
            Some(Ok(books)) if books.is_empty() => {
                rows.push(Row::new("No books found").sub("Try another search term or change filters above").dim());
                items.push(Item::Note);
            }
            Some(Ok(books)) => {
                for b in books {
                    rows.push(Row::new(b.title.clone()).sub(b.subtitle()).icon(Icon::BookOpen));
                    items.push(Item::ZLibBook(b.clone()));
                }
            }
        }
    }

    fn rows_annas(&self, rows: &mut Vec<Row>, items: &mut Vec<Item>) {
        let mirror = self.annas_last_mirror.clone().unwrap_or_else(|| self.annas.current_mirror());
        let key_note = if self.annas.supporter_key.is_empty() { "no key" } else { "supporter key" };
        let lang_label = annas::LANGUAGES
            .iter()
            .find(|(k, _)| *k == self.annas.language)
            .map_or("Any language", |(_, l)| *l);
        let fmt_label = annas::FORMATS
            .iter()
            .find(|(k, _)| *k == self.annas.format)
            .map_or("Any format", |(_, l)| *l);
        rows.push(
            Row::new(if self.annas_settings {
                "‹ Back to Anna's results".to_owned()
            } else {
                format!("Filters & mirrors · {fmt_label} · {lang_label}")
            })
            .sub(format!("{} · {mirror} · {key_note}", self.annas.sort.label()))
            .icon(Icon::ZenGear)
            .chevron(),
        );
        items.push(Item::AnnasSettingsToggle);

        if self.annas_settings {
            rows.push(Row::new("Language").value(lang_label));
            items.push(Item::AnnasCycleLang);
            rows.push(Row::new("Format").value(fmt_label));
            items.push(Item::AnnasCycleFormat);
            rows.push(Row::new("Sort").value(self.annas.sort.label()));
            items.push(Item::AnnasCycleSort);
            rows.push(
                Row::new("Switch active mirror")
                    .sub(format!(
                        "{} ({}/{})",
                        self.annas.current_mirror(),
                        self.annas.active_mirror + 1,
                        self.annas.mirrors.len().max(1)
                    ))
                    .icon(Icon::Globe),
            );
            items.push(Item::AnnasNextMirror);
            rows.push(Row::new("Add custom mirror").sub("e.g. annas-archive.gd").chevron());
            items.push(Item::AnnasEdit(Prompt::AnnasMirror));
            rows.push(
                Row::new("Supporter API key (optional)")
                    .sub("Enables /dyn/api/fast_download.json")
                    .value(if self.annas.supporter_key.is_empty() { "Not set" } else { "Configured" }),
            );
            items.push(Item::AnnasEdit(Prompt::AnnasKey));
            return;
        }

        match &self.annas_results {
            None if !self.jobs.is_empty() => {
                rows.push(Row::new("Searching Anna's Archive…").dim());
                items.push(Item::Note);
            }
            None => {
                rows.push(Row::new("Enter a title or author above to search").dim());
                items.push(Item::Note);
            }
            Some(Err(e)) => {
                rows.push(Row::new("Anna's Archive error").sub(e.clone()).dim());
                items.push(Item::Note);
            }
            Some(Ok(books)) if books.is_empty() => {
                rows.push(Row::new("No matching books found").dim());
                items.push(Item::Note);
            }
            Some(Ok(books)) => {
                for b in books {
                    rows.push(Row::new(b.title.clone()).sub(b.subtitle()).icon(Icon::Globe));
                    items.push(Item::AnnasBook(b.clone()));
                }
            }
        }
    }
}

fn cycle_option(list: &[(&str, &str)], current: &str) -> String {
    let i = list.iter().position(|(k, _)| *k == current).unwrap_or(0);
    list[(i + 1) % list.len()].0.to_owned()
}

impl Screen for Online {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if !self.standalone {
            self.tabs.draw(cx);
        }
        self.field.draw(cx);
        if self.items.is_empty() {
            let t = cx.theme;
            let b = self.page.body();
            let r = Rect::new(b.x + t.margin, b.y + t.mm(6.0), b.w - 2 * t.margin, t.mm(28.0));
            let text = match self.tab {
                OnlineTab::Catalogs => "No OPDS catalogues added yet. Add yours in Settings, Library.",
                _ => "Searches this device, Project Gutenberg, Internet Archive, Z-Library, and Anna's Archive. Tap a tab above to browse or filter one source.",
            };
            cx.paragraph(text, t.body.gray(INK2), r, HAlign::Left);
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
            return Action::Pop;
        }
        if !self.standalone && let Some(idx) = self.tabs.on_gesture(&g) {
            self.tab = OnlineTab::from_index(idx);
            self.keyboard.visible = false;
            self.field.focused = false;
            self.reset_search_field();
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
        match self.items.get(i).cloned_action() {
            Some(Tapped::Local(book)) => Action::OpenBook(book),
            Some(Tapped::Online(found)) => {
                let dir = sources::folder(&self.store);
                cx.toast(format!("Downloading {}…", found.title), None);
                self.start_wifi_job("book download", move || Done::Saved(sources::download(&found, &dir)));
                Action::None
            }
            Some(Tapped::Catalog(catalog)) => Action::Push(Box::new(crate::screens::catalog::Catalog::new(
                cx.theme,
                self.screen,
                self.store.clone(),
                self.waker.clone(),
                catalog,
            ))),
            Some(Tapped::ZLibBook(book)) => {
                let (cfg, dir) = (self.zlib.clone(), sources::folder(&self.store));
                cx.toast(format!("Downloading {}…", book.title), None);
                self.start_wifi_job("zlibrary download", move || Done::Saved(zlibrary::download(&cfg, &book, &dir)));
                Action::None
            }
            Some(Tapped::ZLibBooklist(list)) => {
                let cfg = self.zlib.clone();
                self.zlib_list_title = Some(list.title.clone());
                self.zlib_books = None;
                self.start_wifi_job("zlibrary list", move || {
                    Done::ZLibBooks(ZLibSection::Booklists, zlibrary::booklist_books(&cfg, &list))
                });
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::ZLibSectionPick(sec)) => {
                self.fetch_zlib_section(sec, cx);
                Action::None
            }
            Some(Tapped::ZLibCycleLang) => {
                self.zlib.language = cycle_option(&zlibrary::LANGUAGES, &self.zlib.language);
                let _ = self.zlib.save(&self.store);
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::ZLibCycleFormat) => {
                self.zlib.format = cycle_option(&zlibrary::FORMATS, &self.zlib.format);
                let _ = self.zlib.save(&self.store);
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::ZLibAccountToggle) => {
                self.zlib_account = !self.zlib_account;
                self.page.list.page = 0;
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::ZLibEdit(prompt)) => {
                match prompt {
                    Prompt::ZLibEmail => self.begin_prompt(prompt, "Z-Library email", &self.zlib.email.clone(), "Next"),
                    Prompt::ZLibUserId => {
                        self.begin_prompt(prompt, "remix_userid", &self.zlib.remix_userid.clone(), "Save")
                    }
                    Prompt::ZLibUserKey => {
                        self.begin_prompt(prompt, "remix_userkey", &self.zlib.remix_userkey.clone(), "Save")
                    }
                    Prompt::ZLibBaseUrl => {
                        self.begin_prompt(prompt, "https://z-library.sk", &self.zlib.base_url.clone(), "Save")
                    }
                    _ => {}
                }
                Action::None
            }
            Some(Tapped::ZLibDiscover) => {
                let cfg = self.zlib.clone();
                cx.toast("Checking Z-Library domains…", None);
                self.start_wifi_job("zlibrary domain", move || Done::ZLibDomain(zlibrary::discover_domain(&cfg)));
                Action::None
            }
            Some(Tapped::ZLibLogout) => {
                self.zlib.remix_userid.clear();
                self.zlib.remix_userkey.clear();
                self.zlib.password.clear();
                let _ = self.zlib.save(&self.store);
                cx.toast("Signed out of Z-Library", None);
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::AnnasBook(book)) => {
                let (cfg, dir) = (self.annas.clone(), sources::folder(&self.store));
                cx.toast(format!("Downloading {}…", book.title), None);
                self.start_wifi_job("annas download", move || Done::Saved(annas::download(&cfg, &book, &dir)));
                Action::None
            }
            Some(Tapped::AnnasCycleLang) => {
                self.annas.language = cycle_option(&annas::LANGUAGES, &self.annas.language);
                let _ = self.annas.save(&self.store);
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::AnnasCycleFormat) => {
                self.annas.format = cycle_option(&annas::FORMATS, &self.annas.format);
                let _ = self.annas.save(&self.store);
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::AnnasCycleSort) => {
                self.annas.sort = self.annas.sort.next();
                let _ = self.annas.save(&self.store);
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::AnnasNextMirror) => {
                if !self.annas.mirrors.is_empty() {
                    self.annas.active_mirror = (self.annas.active_mirror + 1) % self.annas.mirrors.len();
                    let _ = self.annas.save(&self.store);
                }
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::AnnasSettingsToggle) => {
                self.annas_settings = !self.annas_settings;
                self.page.list.page = 0;
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::AnnasEdit(prompt)) => {
                match prompt {
                    Prompt::AnnasKey => {
                        self.begin_prompt(prompt, "Anna's Archive secret key", &self.annas.supporter_key.clone(), "Save")
                    }
                    Prompt::AnnasMirror => self.begin_prompt(prompt, "https://annas-archive.gd", "", "Add"),
                    _ => {}
                }
                Action::None
            }
            None => Action::None,
        }
    }

    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if !self.keyboard.visible {
            return false;
        }
        if matches!(input, TextInput::Submit) {
            self.submit_prompt(cx);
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
            Some(result) => {
                done.push(result);
                false
            }
            None => true,
        });
        for result in done {
            match result {
                Done::Found(source, found) => {
                    if let Some(slot) = self.found.iter_mut().find(|(s, _)| *s == source) {
                        slot.1 = Some(found.map_err(|e| failed(&e)));
                    }
                    self.rows(cx.theme);
                }
                Done::ZLibBooks(_sec, res) => {
                    if let Err(e) = &res {
                        cx.toast(failed(e), None);
                    }
                    self.zlib_books = Some(res.map_err(|e| failed(&e)));
                    self.page.list.page = 0;
                    self.rows(cx.theme);
                }
                Done::ZLibLists(res) => {
                    if let Err(e) = &res {
                        cx.toast(failed(e), None);
                    }
                    self.zlib_lists = Some(res.map_err(|e| failed(&e)));
                    self.page.list.page = 0;
                    self.rows(cx.theme);
                }
                Done::ZLibLogin(Ok(cfg)) => {
                    self.zlib = cfg;
                    let _ = self.zlib.save(&self.store);
                    self.zlib_account = false;
                    self.page.list.page = 0;
                    cx.toast("Signed in to Z-Library", Some(Icon::Check));
                    self.rows(cx.theme);
                }
                Done::ZLibLogin(Err(e)) => cx.toast(format!("Z-Library login failed: {}", failed(&e)), None),
                Done::ZLibDomain(Ok(domain)) => {
                    self.zlib.base_url = domain.clone();
                    let _ = self.zlib.save(&self.store);
                    cx.toast(format!("Using {domain}"), Some(Icon::Check));
                    self.rows(cx.theme);
                }
                Done::ZLibDomain(Err(e)) => cx.toast(failed(&e), None),
                Done::AnnasSearch(Ok((books, mirror))) => {
                    self.annas_last_mirror = Some(mirror);
                    self.annas_results = Some(Ok(books));
                    self.page.list.page = 0;
                    self.rows(cx.theme);
                }
                Done::AnnasSearch(Err(e)) => {
                    cx.toast(failed(&e), None);
                    self.annas_results = Some(Err(failed(&e)));
                    self.page.list.page = 0;
                    self.rows(cx.theme);
                }
                Done::Saved(Ok(path)) => {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    cx.toast(format!("{name} is in your library"), Some(Icon::Check));
                }
                Done::Saved(Err(e)) => cx.toast(format!("Couldn't download: {}", failed(&e)), None),
            }
            cx.redraw();
        }
    }

    fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }
}

enum Tapped {
    Local(Box<Book>),
    Online(Found),
    Catalog(Catalog),
    ZLibBook(ZLibItem),
    ZLibBooklist(ZLibList),
    ZLibSectionPick(ZLibSection),
    ZLibCycleLang,
    ZLibCycleFormat,
    ZLibAccountToggle,
    ZLibEdit(Prompt),
    ZLibDiscover,
    ZLibLogout,
    AnnasBook(AnnasItem),
    AnnasCycleLang,
    AnnasCycleFormat,
    AnnasCycleSort,
    AnnasNextMirror,
    AnnasSettingsToggle,
    AnnasEdit(Prompt),
}

trait CloneTap {
    fn cloned_action(&self) -> Option<Tapped>;
}

impl CloneTap for Option<&Item> {
    fn cloned_action(&self) -> Option<Tapped> {
        match (*self)? {
            Item::Local(b) => Some(Tapped::Local(b.clone())),
            Item::Online(f) => Some(Tapped::Online(f.clone())),
            Item::Catalog(c) => Some(Tapped::Catalog(c.clone())),
            Item::ZLibBook(b) => Some(Tapped::ZLibBook(b.clone())),
            Item::ZLibBooklist(l) => Some(Tapped::ZLibBooklist(l.clone())),
            Item::ZLibSectionPick(s) => Some(Tapped::ZLibSectionPick(*s)),
            Item::ZLibCycleLang => Some(Tapped::ZLibCycleLang),
            Item::ZLibCycleFormat => Some(Tapped::ZLibCycleFormat),
            Item::ZLibAccountToggle => Some(Tapped::ZLibAccountToggle),
            Item::ZLibEdit(p) => Some(Tapped::ZLibEdit(*p)),
            Item::ZLibDiscover => Some(Tapped::ZLibDiscover),
            Item::ZLibLogout => Some(Tapped::ZLibLogout),
            Item::AnnasBook(b) => Some(Tapped::AnnasBook(b.clone())),
            Item::AnnasCycleLang => Some(Tapped::AnnasCycleLang),
            Item::AnnasCycleFormat => Some(Tapped::AnnasCycleFormat),
            Item::AnnasCycleSort => Some(Tapped::AnnasCycleSort),
            Item::AnnasNextMirror => Some(Tapped::AnnasNextMirror),
            Item::AnnasSettingsToggle => Some(Tapped::AnnasSettingsToggle),
            Item::AnnasEdit(p) => Some(Tapped::AnnasEdit(*p)),
            Item::Note => None,
        }
    }
}
