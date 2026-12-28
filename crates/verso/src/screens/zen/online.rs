//! Get books: unified search over this device, Project Gutenberg, Internet
//! Archive, Z-Library, Anna's Archive, and the reader's own OPDS catalogues.
//! Also provides standalone Z-Library and Anna's Archive entry points opened
//! directly from the top-level drawer.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon, Weight};
use crate::library::{Book, covers::CoverImage};
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::books::{cover_title_style, synopsis_html};
use crate::screens::dictionary::styled_blocks;
use crate::screens::paged_text::PagedText;
use crate::screens::{Action, EventCx, Screen};
use crate::store::{Catalog, Store};
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, INK2, LINE, PAPER, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Button, ButtonKind, Keyboard, ListEvent, Row, Segmented, Sheet, TextField};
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
    Irc,
    Catalogs,
}

impl OnlineTab {
    const ALL_TABS: [OnlineTab; 5] =
        [OnlineTab::All, OnlineTab::ZLibrary, OnlineTab::Annas, OnlineTab::Irc, OnlineTab::Catalogs];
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
    ZLibBook(Box<ZLibItem>),
    ZLibBooklist(ZLibList),
    ZLibBackToBooklists,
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
    OpenBookBasket,
    Note,
}

enum Done {
    Found(u64, Source, anyhow::Result<Vec<Found>>),
    ZLibBooks(u64, ZLibSection, anyhow::Result<Vec<ZLibItem>>),
    ZLibLists(u64, anyhow::Result<Vec<ZLibList>>),
    ZLibLogin(anyhow::Result<ZLibConfig>),
    ZLibDomain(anyhow::Result<String>),
    ZLibDetails(u64, anyhow::Result<ZLibItem>),
    ZLibCover(u64, Option<CoverImage>),
    ZLibDownload(u64, anyhow::Result<(PathBuf, Option<Book>)>),
    ZLibFavorite(u64, anyhow::Result<()>),
    AnnasSearch(u64, anyhow::Result<(Vec<AnnasItem>, String)>),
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
    all_gen: u64,
    // Z-Library state
    zlib: ZLibConfig,
    zlib_section: ZLibSection,
    zlib_account: bool,
    zlib_books: Option<Result<Vec<ZLibItem>, String>>,
    zlib_lists: Option<Result<Vec<ZLibList>, String>>,
    zlib_list_title: Option<String>,
    zlib_searching: bool,
    zlib_gen: u64,
    // Anna's Archive state
    annas: AnnasConfig,
    annas_settings: bool,
    annas_results: Option<Result<Vec<AnnasItem>, String>>,
    annas_last_mirror: Option<String>,
    annas_searching: bool,
    annas_gen: u64,
    // Z-Library detail card overlay
    card: Option<ZLibCard>,
    card_gen: u64,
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
        let mut tabs = Segmented::texts(&["All", "Z-Library", "Anna's", "IRC", "Catalogs"], tab.index());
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
            all_gen: 0,
            zlib,
            zlib_section: ZLibSection::Search,
            zlib_account: false,
            zlib_books: None,
            zlib_lists: None,
            zlib_list_title: None,
            zlib_searching: false,
            zlib_gen: 0,
            annas,
            annas_settings: false,
            annas_results: None,
            annas_last_mirror: None,
            annas_searching: false,
            annas_gen: 0,
            card: None,
            card_gen: 0,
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
        if self.prompt != Prompt::Search {
            self.field.set_value("");
            self.pending_email.clear();
        }
        self.prompt = Prompt::Search;
        self.field.placeholder = "Title or author".into();
        self.field.masked = false;
        self.keyboard.set_submit("Search");
    }

    fn submit_prompt(&mut self, cx: &mut EventCx) {
        let raw_value = self.field.value().to_owned();
        let value = raw_value.trim().to_owned();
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
                self.reset_search_field();
                if email.is_empty() || raw_value.is_empty() {
                    return;
                }
                cx.toast("Signing in to Z-Library…", None);
                self.start_wifi_job("zlibrary login", move || {
                    Done::ZLibLogin(zlibrary::login(&cfg, &email, &raw_value))
                });
            }
            Prompt::ZLibUserId => {
                self.zlib.remix_userid = value;
                self.zlib.koreader_imported = true;
                let _ = self.zlib.save(&self.store);
                self.reset_search_field();
                cx.toast("Saved remix_userid", Some(Icon::Check));
                self.rows(cx.theme);
            }
            Prompt::ZLibUserKey => {
                self.zlib.remix_userkey = value;
                self.zlib.koreader_imported = true;
                let _ = self.zlib.save(&self.store);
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
                self.reset_search_field();
                self.rows(cx.theme);
            }
            Prompt::AnnasKey => {
                self.annas.supporter_key = value;
                self.annas.koreader_imported = true;
                let _ = self.annas.save(&self.store);
                self.reset_search_field();
                cx.toast("Saved Anna's Archive key", Some(Icon::Check));
                self.rows(cx.theme);
            }
            Prompt::AnnasMirror => {
                if !value.is_empty() {
                    let mirror = annas::normalize_mirror(&value);
                    if let Some(pos) = self.annas.mirrors.iter().position(|m| annas::normalize_mirror(m) == mirror) {
                        self.annas.active_mirror = pos;
                    } else {
                        self.annas.mirrors.insert(0, mirror);
                        self.annas.active_mirror = 0;
                    }
                    let _ = self.annas.save(&self.store);
                    cx.toast("Added Anna's Archive mirror", Some(Icon::Check));
                }
                self.reset_search_field();
                self.rows(cx.theme);
            }
        }
    }

    fn run_search(&mut self, words: &str, cx: &mut EventCx) {
        self.page.list.page = 0;
        match self.tab {
            OnlineTab::All => {
                self.all_gen = self.all_gen.wrapping_add(1);
                let all_gen = self.all_gen;
                let folded = crate::library::search::fold(words);
                let matches = |b: &Book| {
                    let text = crate::library::search::fold(&format!("{} {}", b.metadata.title, b.metadata.authors));
                    folded.split_whitespace().all(|w| text.contains(w))
                };
                self.local =
                    self.store.library().books.into_iter().filter(|b| b.available && matches(b)).take(LOCAL).collect();
                self.found = Source::ALL.map(|s| (s, None)).to_vec();
                for source in Source::ALL {
                    let words = words.to_owned();
                    self.start_wifi_job("book search", move || {
                        Done::Found(all_gen, source, sources::search(source, &words))
                    });
                }
                if self.zlib.has_auth() || self.zlib.has_email_password() {
                    self.zlib_gen = self.zlib_gen.wrapping_add(1);
                    let zgen = self.zlib_gen;
                    let (cfg, store, q) = (self.zlib.clone(), self.store.clone(), words.to_owned());
                    self.zlib_section = ZLibSection::Search;
                    self.zlib_books = None;
                    self.zlib_searching = true;
                    self.start_wifi_job("zlibrary search", move || {
                        let res = zlibrary::ensure_session_saved(&cfg, &store)
                            .and_then(|active| zlibrary::search(&active, &q, 1));
                        Done::ZLibBooks(zgen, ZLibSection::Search, res)
                    });
                }
                self.annas_gen = self.annas_gen.wrapping_add(1);
                let agen = self.annas_gen;
                let (annas_cfg, q) = (self.annas.clone(), words.to_owned());
                self.annas_results = None;
                self.annas_searching = true;
                self.start_wifi_job("annas search", move || Done::AnnasSearch(agen, annas::search(&annas_cfg, &q)));
            }
            OnlineTab::ZLibrary => {
                self.zlib_account = false;
                self.zlib_section = ZLibSection::Search;
                self.zlib_list_title = None;
                self.zlib_books = None;
                self.zlib_searching = true;
                self.zlib_gen = self.zlib_gen.wrapping_add(1);
                let zgen = self.zlib_gen;
                cx.toast("Searching Z-Library…", None);
                let (cfg, store, q) = (self.zlib.clone(), self.store.clone(), words.to_owned());
                self.start_wifi_job("zlibrary search", move || {
                    let res = zlibrary::ensure_session_saved(&cfg, &store)
                        .and_then(|active| zlibrary::search(&active, &q, 1));
                    Done::ZLibBooks(zgen, ZLibSection::Search, res)
                });
            }
            OnlineTab::Annas => {
                self.annas_settings = false;
                self.annas_results = None;
                self.annas_searching = true;
                self.annas_gen = self.annas_gen.wrapping_add(1);
                let agen = self.annas_gen;
                cx.toast("Searching Anna's Archive…", None);
                let (cfg, q) = (self.annas.clone(), words.to_owned());
                self.start_wifi_job("annas search", move || Done::AnnasSearch(agen, annas::search(&cfg, &q)));
            }
            OnlineTab::Irc | OnlineTab::Catalogs => {}
        }
        self.rows(cx.theme);
    }

    fn fetch_zlib_section(&mut self, section: ZLibSection, cx: &mut EventCx) {
        self.zlib_section = section;
        self.zlib_account = false;
        self.zlib_list_title = None;
        self.page.list.page = 0;
        self.zlib_gen = self.zlib_gen.wrapping_add(1);
        let zgen = self.zlib_gen;
        let cfg = self.zlib.clone();
        let store = self.store.clone();
        match section {
            ZLibSection::Search => {
                let q = self.field.value().trim().to_owned();
                if !q.is_empty() {
                    self.zlib_books = None;
                    self.zlib_searching = true;
                    self.start_wifi_job("zlibrary search", move || {
                        let res = zlibrary::ensure_session_saved(&cfg, &store)
                            .and_then(|active| zlibrary::search(&active, &q, 1));
                        Done::ZLibBooks(zgen, ZLibSection::Search, res)
                    });
                }
            }
            ZLibSection::Popular => {
                self.zlib_books = None;
                self.zlib_searching = true;
                self.start_wifi_job("zlibrary popular", move || {
                    Done::ZLibBooks(zgen, ZLibSection::Popular, zlibrary::most_popular(&cfg))
                });
            }
            ZLibSection::Recommended => {
                self.zlib_books = None;
                self.zlib_searching = true;
                self.start_wifi_job("zlibrary recommended", move || {
                    let res =
                        zlibrary::ensure_session_saved(&cfg, &store).and_then(|active| zlibrary::recommended(&active));
                    Done::ZLibBooks(zgen, ZLibSection::Recommended, res)
                });
            }
            ZLibSection::Favorites => {
                self.zlib_books = None;
                self.zlib_searching = true;
                self.start_wifi_job("zlibrary saved", move || {
                    let res =
                        zlibrary::ensure_session_saved(&cfg, &store).and_then(|active| zlibrary::favorites(&active, 1));
                    Done::ZLibBooks(zgen, ZLibSection::Favorites, res)
                });
            }
            ZLibSection::Booklists => {
                self.zlib_lists = None;
                self.zlib_searching = true;
                self.start_wifi_job("zlibrary lists", move || {
                    let res =
                        zlibrary::ensure_session_saved(&cfg, &store).and_then(|active| zlibrary::booklists(&active));
                    Done::ZLibLists(zgen, res)
                });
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
            OnlineTab::Irc => self.rows_irc(&mut rows, &mut items),
            OnlineTab::Catalogs => self.rows_catalogs(&mut rows, &mut items),
        }
        self.items = items;
        self.page.set(rows, t);
    }

    fn rows_irc(&self, rows: &mut Vec<Row>, items: &mut Vec<Item>) {
        use crate::zen::bookbasket::{self, IRC_CHANNEL, IRC_HOST, IRC_PORT};
        let cfg = bookbasket::BookBasketConfig::load(&self.store);
        let basket = bookbasket::read_basket(&self.store);
        let last = bookbasket::last_search(&self.store, &cfg).ok();
        rows.push(
            Row::new("Open BookBasket (IRCHighway)")
                .sub(format!("{IRC_HOST}:{IRC_PORT} #{IRC_CHANNEL} · {} in basket", basket.len()))
                .icon(Icon::Globe)
                .chevron(),
        );
        items.push(Item::OpenBookBasket);
        if let Some(cache) = last {
            rows.push(
                Row::new(format!("Last IRC search: {}", cache.query))
                    .sub(format!("{} matching books · tap to open BookBasket", cache.books.len()))
                    .icon(Icon::Search)
                    .chevron(),
            );
            items.push(Item::OpenBookBasket);
        }
        rows.push(
            Row::new("IRCHighway #ebooks (BookBasket)")
                .sub("Direct TLS + DCC search, provider filtering, reading basket, and batch EPUB downloads.")
                .dim(),
        );
        items.push(Item::Note);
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
                        rows.push(
                            Row::new(f.title.clone())
                                .sub(format!("{} · {}", f.author, source.name()))
                                .icon(Icon::Globe),
                        );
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
                        rows.push(
                            Row::new(b.title.clone())
                                .sub(format!("{} · Z-Library", b.subtitle()))
                                .icon(Icon::BookOpen)
                                .chevron(),
                        );
                        items.push(Item::ZLibBook(Box::new(b.clone())));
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
        let lang_label =
            zlibrary::LANGUAGES.iter().find(|(k, _)| *k == self.zlib.language).map_or("Any language", |(_, l)| *l);
        let fmt_label =
            zlibrary::FORMATS.iter().find(|(k, _)| *k == self.zlib.format).map_or("Any format", |(_, l)| *l);
        let sec_label = match self.zlib_section {
            ZLibSection::Search => "Search",
            ZLibSection::Popular => "Most Popular",
            ZLibSection::Recommended => "Recommended",
            ZLibSection::Favorites => "Saved / Favorites",
            ZLibSection::Booklists => "Booklists",
        };
        let auth_short = if self.zlib.has_auth() {
            if self.zlib.email.is_empty() { format!("ID {}", self.zlib.remix_userid) } else { self.zlib.email.clone() }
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
                Row::new("Set remix_userkey").sub("Manual session key").value(if self.zlib.remix_userkey.is_empty() {
                    "Not set"
                } else {
                    "Configured"
                }),
            );
            items.push(Item::ZLibEdit(Prompt::ZLibUserKey));
            rows.push(Row::new("Base URL").sub(self.zlib.normalized_base()).chevron());
            items.push(Item::ZLibEdit(Prompt::ZLibBaseUrl));
            rows.push(
                Row::new("Auto-discover working domain")
                    .sub("Checks /eapi/info/domains/singlelogin & mirrors")
                    .icon(Icon::Globe),
            );
            items.push(Item::ZLibDiscover);
            if self.zlib.has_auth() || self.zlib.has_email_password() {
                rows.push(Row::new("Sign out").sub("Clears saved Z-Library credentials in ZenVerso"));
                items.push(Item::ZLibLogout);
            }
            return;
        }

        if self.zlib_section == ZLibSection::Booklists && self.zlib_list_title.is_none() {
            match &self.zlib_lists {
                None if self.zlib_searching => {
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
            rows.push(Row::new(format!("‹ Booklist: {title}")).sub("Tap to return to booklists").icon(Icon::ArrowLeft));
            items.push(Item::ZLibBackToBooklists);
        }

        match &self.zlib_books {
            None if self.zlib_searching => {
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
                    Row::new("Browse Most Popular").sub("Works even without signing in").icon(Icon::BookOpen).chevron(),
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
                    rows.push(Row::new(b.title.clone()).sub(b.subtitle()).icon(Icon::BookOpen).chevron());
                    items.push(Item::ZLibBook(Box::new(b.clone())));
                }
            }
        }
    }

    fn rows_annas(&self, rows: &mut Vec<Row>, items: &mut Vec<Item>) {
        let mirror = self.annas_last_mirror.clone().unwrap_or_else(|| self.annas.current_mirror());
        let key_note = if self.annas.supporter_key.is_empty() { "no key" } else { "supporter key" };
        let lang_label =
            annas::LANGUAGES.iter().find(|(k, _)| *k == self.annas.language).map_or("Any language", |(_, l)| *l);
        let fmt_label = annas::FORMATS.iter().find(|(k, _)| *k == self.annas.format).map_or("Any format", |(_, l)| *l);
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
            None if self.annas_searching => {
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
    fn open_zlib_card(&mut self, book: ZLibItem, cx: &mut EventCx) {
        self.card_gen = self.card_gen.wrapping_add(1);
        let epoch = self.card_gen;
        let dir = sources::folder(&self.store);
        let expected = zlibrary::expected_download_path(&book, &dir);
        let existing = expected.is_file().then_some(expected);
        let signed_in = self.zlib.has_auth() || self.zlib.has_email_password();
        let card = ZLibCard::new(epoch, cx.theme, self.screen, book.clone(), existing, signed_in, true, cx.l10n);
        let (cw, ch) = (card.cover_rect.w.max(1) as u32, card.cover_rect.h.max(1) as u32);
        self.card = Some(card);
        {
            let (cfg, b) = (self.zlib.clone(), book.clone());
            self.start_wifi_job("zlibrary details", move || Done::ZLibDetails(epoch, zlibrary::book_details(&cfg, &b)));
        }
        if !book.cover.is_empty() {
            let cover_url = book.cover.clone();
            let color = self.store.color_mode();
            self.start_wifi_job("zlibrary cover", move || {
                Done::ZLibCover(epoch, zlibrary::fetch_cover(&cover_url, cw, ch, color))
            });
        }
        cx.redraw();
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
                _ => {
                    "Searches this device, Project Gutenberg, Internet Archive, Z-Library, and Anna's Archive. Tap a tab above to browse or filter one source."
                }
            };
            cx.paragraph(text, t.body.gray(INK2), r, HAlign::Left);
        }
        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
        if let Some(card) = &mut self.card {
            card.draw(cx);
        }
    }

    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if let Some(card) = &mut self.card {
            let event = card.on_gesture(&g);
            match event {
                Some(ZLibCardEvent::Close) => {
                    self.card = None;
                }
                Some(ZLibCardEvent::Download) => {
                    let (epoch, book) = (card.epoch, card.book.clone());
                    let (cfg, dir, store) = (self.zlib.clone(), sources::folder(&self.store), self.store.clone());
                    card.set_downloading(cx.theme);
                    cx.toast(format!("Downloading {}…", book.title), None);
                    self.start_wifi_job("zlibrary download", move || {
                        let res = zlibrary::download(&cfg, &book, &dir).map(|path| {
                            let indexed = sources::register_in_library(&store, &path, &book.title, &book.author);
                            (path, indexed)
                        });
                        Done::ZLibDownload(epoch, res)
                    });
                }
                Some(ZLibCardEvent::Open(path, book)) => {
                    let fallback = card.book.clone();
                    self.card = None;
                    let book = book
                        .map(|b| *b)
                        .or_else(|| sources::find_in_library(&self.store, &path, &fallback.title, &fallback.author));
                    if let Some(book) = book {
                        return Action::OpenBook(Box::new(book));
                    }
                    cx.toast("Couldn't open the downloaded book", None);
                }
                Some(ZLibCardEvent::SaveFavorite) => {
                    let (epoch, book) = (card.epoch, card.book.clone());
                    let cfg = self.zlib.clone();
                    card.set_saving_fav(cx.theme);
                    self.start_wifi_job("zlibrary favorite", move || {
                        Done::ZLibFavorite(epoch, zlibrary::save_favorite(&cfg, &book))
                    });
                }
                None => {}
            }
            return Action::None;
        }
        if self.page.top.on_gesture(&g) {
            if self.tab == OnlineTab::ZLibrary && self.zlib_list_title.is_some() {
                self.zlib_list_title = None;
                self.page.list.page = 0;
                self.rows(cx.theme);
                return Action::None;
            }
            return Action::Pop;
        }
        if !self.standalone
            && let Some(idx) = self.tabs.on_gesture(&g)
        {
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
                self.open_zlib_card(*book, cx);
                Action::None
            }
            Some(Tapped::ZLibBooklist(list)) => {
                let (cfg, store) = (self.zlib.clone(), self.store.clone());
                self.zlib_list_title = Some(list.title.clone());
                self.zlib_books = None;
                self.zlib_searching = true;
                self.zlib_gen = self.zlib_gen.wrapping_add(1);
                let zgen = self.zlib_gen;
                self.start_wifi_job("zlibrary list", move || {
                    let res = zlibrary::ensure_session_saved(&cfg, &store)
                        .and_then(|active| zlibrary::booklist_books(&active, &list));
                    Done::ZLibBooks(zgen, ZLibSection::Booklists, res)
                });
                self.rows(cx.theme);
                Action::None
            }
            Some(Tapped::ZLibBackToBooklists) => {
                self.zlib_list_title = None;
                self.page.list.page = 0;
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
                self.zlib.koreader_imported = true;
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
                    Prompt::AnnasKey => self.begin_prompt(
                        prompt,
                        "Anna's Archive secret key",
                        &self.annas.supporter_key.clone(),
                        "Save",
                    ),
                    Prompt::AnnasMirror => self.begin_prompt(prompt, "https://annas-archive.gd", "", "Add"),
                    _ => {}
                }
                Action::None
            }
            Some(Tapped::OpenBookBasket) => Action::Push(Box::new(super::bookbasket::BookBasketScreen::new(
                cx.theme,
                self.screen,
                self.store.clone(),
                self.waker.clone(),
            ))),
            None => Action::None,
        }
    }

    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if self.card.is_some() {
            if matches!(input, TextInput::Dismiss) {
                self.card = None;
                cx.redraw();
            }
            return true;
        }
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
            self.submit_prompt(cx);
        } else {
            self.field.edit(input);
        }
        cx.redraw();
        true
    }

    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        if let Some(card) = &mut self.card {
            if card.on_key(key) {
                cx.redraw();
            }
            return Action::None;
        }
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
                Done::Found(epoch, source, found) => {
                    if epoch == self.all_gen {
                        if let Some(slot) = self.found.iter_mut().find(|(s, _)| *s == source) {
                            slot.1 = Some(found.map_err(|e| failed(&e)));
                        }
                        self.rows(cx.theme);
                    }
                }
                Done::ZLibBooks(epoch, _sec, res) => {
                    if epoch == self.zlib_gen {
                        self.zlib_searching = false;
                        // Reload config in case ensure_session_saved persisted new remix tokens.
                        let fresh = ZLibConfig::load(&self.store);
                        if fresh.has_auth() && !self.zlib.has_auth() {
                            self.zlib = fresh;
                        }
                        if let Err(e) = &res {
                            cx.toast(failed(e), None);
                        }
                        self.zlib_books = Some(res.map_err(|e| failed(&e)));
                        if self.tab != OnlineTab::All {
                            self.page.list.page = 0;
                        }
                        self.rows(cx.theme);
                    }
                }
                Done::ZLibLists(epoch, res) => {
                    if epoch == self.zlib_gen {
                        self.zlib_searching = false;
                        if let Err(e) = &res {
                            cx.toast(failed(e), None);
                        }
                        self.zlib_lists = Some(res.map_err(|e| failed(&e)));
                        self.page.list.page = 0;
                        self.rows(cx.theme);
                    }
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
                Done::ZLibDetails(epoch, res) => {
                    let mut fetch_new_cover: Option<(String, u32, u32)> = None;
                    if let Some(card) = &mut self.card
                        && card.epoch == epoch
                    {
                        match res {
                            Ok(detailed) => {
                                let prev_cover = card.book.cover.as_str();
                                let need_cover =
                                    card.cover.is_none() && !detailed.cover.is_empty() && detailed.cover != prev_cover;
                                if need_cover {
                                    fetch_new_cover = Some((
                                        detailed.cover.clone(),
                                        card.cover_rect.w.max(1) as u32,
                                        card.cover_rect.h.max(1) as u32,
                                    ));
                                }
                                card.set_details(detailed, cx.theme, cx.l10n);
                            }
                            Err(_) => {
                                card.details_finished(cx.theme, cx.l10n);
                            }
                        }
                    }
                    if let Some((url, cw, ch)) = fetch_new_cover {
                        let color = self.store.color_mode();
                        self.start_wifi_job("zlibrary cover", move || {
                            Done::ZLibCover(epoch, zlibrary::fetch_cover(&url, cw, ch, color))
                        });
                    }
                }
                Done::ZLibCover(epoch, cover) => {
                    if let Some(card) = &mut self.card
                        && card.epoch == epoch
                    {
                        card.cover = cover;
                    }
                }
                Done::ZLibDownload(epoch, res) => match res {
                    Ok((path, indexed)) => {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                        cx.toast(format!("{name} is in your library"), Some(Icon::Check));
                        if let Some(card) = &mut self.card
                            && card.epoch == epoch
                        {
                            card.set_downloaded(path, indexed, cx.theme);
                        }
                    }
                    Err(e) => {
                        let msg = failed(&e);
                        cx.toast(format!("Couldn't download: {msg}"), None);
                        if let Some(card) = &mut self.card
                            && card.epoch == epoch
                        {
                            card.set_download_failed(msg, cx.theme);
                        }
                    }
                },
                Done::ZLibFavorite(epoch, res) => match res {
                    Ok(()) => {
                        cx.toast("Saved to Z-Library Favorites", Some(Icon::Check));
                        if let Some(card) = &mut self.card
                            && card.epoch == epoch
                        {
                            card.set_saved_fav(cx.theme);
                        }
                    }
                    Err(e) => {
                        let msg = failed(&e);
                        cx.toast(format!("Couldn't save: {msg}"), None);
                        if let Some(card) = &mut self.card
                            && card.epoch == epoch
                        {
                            card.set_fav_failed(msg, cx.theme);
                        }
                    }
                },
                Done::AnnasSearch(epoch, Ok((books, mirror))) => {
                    if epoch == self.annas_gen {
                        self.annas_searching = false;
                        self.annas_last_mirror = Some(mirror);
                        self.annas_results = Some(Ok(books));
                        if self.tab != OnlineTab::All {
                            self.page.list.page = 0;
                        }
                        self.rows(cx.theme);
                    }
                }
                Done::AnnasSearch(epoch, Err(e)) => {
                    if epoch == self.annas_gen {
                        self.annas_searching = false;
                        cx.toast(failed(&e), None);
                        self.annas_results = Some(Err(failed(&e)));
                        if self.tab != OnlineTab::All {
                            self.page.list.page = 0;
                        }
                        self.rows(cx.theme);
                    }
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

enum ZLibCardEvent {
    Close,
    Download,
    Open(PathBuf, Option<Box<Book>>),
    SaveFavorite,
}

/// Native Kindle Store-style Book Detail Card opened when tapping a Z-Library
/// title: displays cover + hero header (title, subtitle, author, series, star
/// rating, format/size/pages/year), full-width paged Synopsis ("About this
/// book"), Genres & Categories, and Product details (Publisher, Publication
/// date, Print length, Language, Edition, ISBN-13/10, ASIN, Z-Library scores).
struct ZLibCard {
    epoch: u64,
    book: ZLibItem,
    cover: Option<CoverImage>,
    details_loading: bool,
    signed_in: bool,
    downloading: bool,
    saving_fav: bool,
    saved_fav: bool,
    downloaded_path: Option<PathBuf>,
    downloaded_book: Option<Book>,
    note: Option<String>,
    note_is_error: bool,
    sheet: Sheet,
    text: PagedText,
    primary: Button,
    secondary: Button,
    cover_rect: Rect,
    hero_rect: Rect,
    divider_y: i32,
    text_rect: Rect,
    note_rect: Rect,
}

impl ZLibCard {
    #[allow(clippy::too_many_arguments)]
    fn new(
        epoch: u64,
        t: &Theme,
        screen: Rect,
        book: ZLibItem,
        existing_path: Option<PathBuf>,
        signed_in: bool,
        details_loading: bool,
        l10n: crate::i18n::L10n,
    ) -> Self {
        let height = if screen.w > screen.h { screen.h } else { screen.h * 9 / 10 };
        let sheet = Sheet::open(book.title.clone(), height, screen, t);
        let text = Self::build_text(&book, details_loading, t, l10n);
        let note = existing_path.as_ref().map(|_| "Already in your Books library".to_owned());
        let mut this = Self {
            epoch,
            book,
            cover: None,
            details_loading,
            signed_in,
            downloading: false,
            saving_fav: false,
            saved_fav: false,
            downloaded_path: existing_path,
            downloaded_book: None,
            note,
            note_is_error: false,
            sheet,
            text,
            primary: Button::new("Download", ButtonKind::Primary),
            secondary: Button::new("Close", ButtonKind::Secondary),
            cover_rect: Rect::default(),
            hero_rect: Rect::default(),
            divider_y: 0,
            text_rect: Rect::default(),
            note_rect: Rect::default(),
        };
        this.place(t);
        this
    }

    fn rating_summary(book: &ZLibItem) -> Option<String> {
        if !book.rating_value.is_empty() {
            let val: f32 = book.rating_value.parse().unwrap_or(0.0);
            let filled = val.round().clamp(0.0, 5.0) as usize;
            let stars = format!("{}{}", "★".repeat(filled), "☆".repeat(5 - filled));
            if book.rating_count > 0 {
                return Some(format!("{stars} {} ({} ratings)", book.rating_value, book.rating_count));
            }
            return Some(format!("{stars} {} / 5.0", book.rating_value));
        }
        if !book.rating.is_empty() {
            return Some(format!("Z-Library score: {}", book.rating));
        }
        None
    }

    fn build_text(book: &ZLibItem, loading: bool, t: &Theme, l10n: crate::i18n::L10n) -> PagedText {
        use crate::dictionary::{Block, BlockKind};
        let mut raw_blocks: Vec<Block> = Vec::new();

        // 1. About this book / Synopsis
        raw_blocks.push(Block {
            kind: BlockKind::Heading,
            text: "About this book".into(),
            spans: Vec::new(),
            depth: 0,
        });
        let desc = book.description.trim();
        let mut blocks: Vec<_> = styled_blocks(&raw_blocks, t, l10n).collect();
        raw_blocks.clear();

        if !desc.is_empty() {
            let is_html = desc
                .match_indices('<')
                .any(|(i, _)| desc[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!'));
            let html = if is_html { desc.to_owned() } else { synopsis_html(desc) };
            blocks.extend(styled_blocks(&crate::dictionary::html_blocks(&html), t, l10n));
        } else if loading {
            blocks.extend(styled_blocks(&[Block::plain("Loading synopsis and store details…")], t, l10n));
        } else {
            blocks.extend(styled_blocks(&[Block::plain("No synopsis available for this edition.")], t, l10n));
        }

        // 2. Genres & Categories
        if !book.categories.is_empty() {
            raw_blocks.push(Block { kind: BlockKind::Gap, text: String::new(), spans: Vec::new(), depth: 0 });
            raw_blocks.push(Block {
                kind: BlockKind::Heading,
                text: "Genres & categories".into(),
                spans: Vec::new(),
                depth: 0,
            });
            raw_blocks.push(Block::plain(book.categories.join(" · ")));
        }

        // 3. Product details (Kindle Store-style metadata list)
        let mut details: Vec<String> = Vec::new();
        if !book.publisher.is_empty() {
            details.push(format!("Publisher: {}", book.publisher));
        }
        let pub_date = if !book.published_date.is_empty() {
            book.published_date.as_str()
        } else if !book.year.is_empty() && book.year != "0" {
            book.year.as_str()
        } else {
            ""
        };
        if !pub_date.is_empty() {
            details.push(format!("Publication date: {pub_date}"));
        }
        if !book.pages.is_empty() {
            details.push(format!("Print length: {} pages", book.pages));
        }
        if !book.language.is_empty() {
            details.push(format!("Language: {}", book.language));
        }
        if !book.series.is_empty() {
            details.push(format!("Series: {}", book.series));
        }
        if !book.edition.is_empty() {
            details.push(format!("Edition: {}", book.edition));
        }
        if !book.volume.is_empty() {
            details.push(format!("Volume: {}", book.volume));
        }
        if !book.extension.is_empty() || !book.filesize.is_empty() {
            let mut file_parts = Vec::new();
            if !book.extension.is_empty() {
                file_parts.push(book.extension.to_uppercase());
            }
            if !book.filesize.is_empty() {
                file_parts.push(book.filesize.clone());
            }
            details.push(format!("File: {}", file_parts.join(" · ")));
        }
        if !book.isbn13.is_empty() {
            details.push(format!("ISBN-13: {}", book.isbn13));
        }
        if !book.isbn10.is_empty() {
            details.push(format!("ISBN-10: {}", book.isbn10));
        }
        if !book.asin.is_empty() {
            details.push(format!("ASIN: {}", book.asin));
        }
        if book.isbn13.is_empty() && book.isbn10.is_empty() && !book.isbn.is_empty() {
            details.push(format!("Identifier: {}", book.isbn));
        }
        if !book.interest_score.is_empty() || !book.quality_score.is_empty() {
            let mut scores = Vec::new();
            if !book.interest_score.is_empty() {
                scores.push(format!("Interest {}/5.0", book.interest_score));
            }
            if !book.quality_score.is_empty() {
                scores.push(format!("File quality {}/5.0", book.quality_score));
            }
            details.push(format!("Z-Library: {}", scores.join(" · ")));
        }
        if !details.is_empty() {
            raw_blocks.push(Block { kind: BlockKind::Rule, text: String::new(), spans: Vec::new(), depth: 0 });
            raw_blocks.push(Block {
                kind: BlockKind::Heading,
                text: "Product details".into(),
                spans: Vec::new(),
                depth: 0,
            });
            for line in details {
                raw_blocks.push(Block::plain(line));
            }
        }
        if !raw_blocks.is_empty() {
            blocks.extend(styled_blocks(&raw_blocks, t, l10n));
        }
        PagedText::new(blocks, "zlibrary details")
    }

    fn place(&mut self, t: &Theme) {
        let c = self.sheet.content(t);
        let gap = t.mm(3.0);
        let bottom = t.mm(3.0);
        let btn_y = c.bottom() - bottom - t.button_h;
        let half = (c.w - gap) / 2;

        let primary_label = if self.downloaded_path.is_some() {
            "Open".to_owned()
        } else if self.downloading {
            "Downloading…".to_owned()
        } else if !self.book.extension.is_empty() {
            format!("Download {}", self.book.extension.to_uppercase())
        } else {
            "Download".to_owned()
        };
        self.primary = Button::new(primary_label, ButtonKind::Primary);
        self.primary.enabled = !self.downloading;

        let (secondary_label, secondary_enabled) = if self.signed_in {
            if self.saved_fav {
                ("Saved", false)
            } else if self.saving_fav {
                ("Saving…", false)
            } else {
                ("Save", true)
            }
        } else {
            ("Close", true)
        };
        self.secondary = Button::new(secondary_label, ButtonKind::Secondary);
        self.secondary.enabled = secondary_enabled;

        self.secondary.place(Rect::new(c.x, btn_y, half, t.button_h), t);
        self.primary.place(Rect::new(c.right() - half, btn_y, half, t.button_h), t);
        let floor = if self.note.is_some() {
            self.note_rect = Rect::new(c.x, btn_y - t.mm(1.5) - t.row, c.w, t.row);
            self.note_rect.y - t.mm(1.5)
        } else {
            self.note_rect = Rect::default();
            btn_y - gap
        };

        let max_cover_h = (c.h / 3).min(t.mm(36.0)).max(t.mm(22.0));
        let cover_h = (t.mm(24.0).min(c.w / 4).max(t.mm(18.0)) * 3 / 2).min(max_cover_h);
        let cover_w = (cover_h * 2 / 3).max(t.mm(14.0));
        self.cover_rect = Rect::new(c.x, c.y, cover_w, cover_h);
        let hero_x = self.cover_rect.right() + gap;
        self.hero_rect = Rect::new(hero_x, c.y, (c.right() - hero_x).max(1), cover_h);
        self.divider_y = self.cover_rect.bottom() + t.mm(2.5);
        let body_y = self.divider_y + t.mm(2.5);
        self.text_rect = Rect::new(c.x, body_y, c.w.max(1), (floor - body_y).max(1));
        self.text.place(self.text_rect, t);
    }

    fn set_details(&mut self, book: ZLibItem, t: &Theme, l10n: crate::i18n::L10n) {
        self.book = book;
        self.details_loading = false;
        self.text = Self::build_text(&self.book, false, t, l10n);
        self.place(t);
    }

    fn details_finished(&mut self, t: &Theme, l10n: crate::i18n::L10n) {
        self.details_loading = false;
        self.text = Self::build_text(&self.book, false, t, l10n);
        self.place(t);
    }

    fn set_downloading(&mut self, t: &Theme) {
        self.downloading = true;
        self.note = Some("Downloading to Books…".to_owned());
        self.note_is_error = false;
        self.place(t);
    }

    fn set_downloaded(&mut self, path: PathBuf, book: Option<Book>, t: &Theme) {
        self.downloading = false;
        self.downloaded_path = Some(path);
        self.downloaded_book = book;
        self.note = Some("In your Books library".to_owned());
        self.note_is_error = false;
        self.place(t);
    }

    fn set_download_failed(&mut self, msg: String, t: &Theme) {
        self.downloading = false;
        self.note = Some(msg);
        self.note_is_error = true;
        self.place(t);
    }

    fn set_saving_fav(&mut self, t: &Theme) {
        self.saving_fav = true;
        self.place(t);
    }

    fn set_saved_fav(&mut self, t: &Theme) {
        self.saving_fav = false;
        self.saved_fav = true;
        self.note = Some("Saved to Favorites".to_owned());
        self.note_is_error = false;
        self.place(t);
    }

    fn set_fav_failed(&mut self, msg: String, t: &Theme) {
        self.saving_fav = false;
        self.note = Some(msg);
        self.note_is_error = true;
        self.place(t);
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let t = cx.theme;
        self.sheet.draw(cx);
        if let Some(cover) = &self.cover {
            cover.blit_fitted(cx.canvas, self.cover_rect);
            cx.canvas.stroke_rounded_rect(self.cover_rect, t.radius, t.border as f32, INK);
        } else {
            cx.canvas.fill_rounded_rect(self.cover_rect, t.radius, PAPER);
            cx.canvas.stroke_rounded_rect(self.cover_rect, t.radius, t.border as f32, INK);
            let inset = t.mm(2.0).min(self.cover_rect.w / 12);
            let title_r = Rect::new(
                self.cover_rect.x + inset,
                self.cover_rect.y + self.cover_rect.h / 8,
                self.cover_rect.w - 2 * inset,
                self.cover_rect.h * 3 / 5,
            );
            let style = cover_title_style(cx.text, &self.book.title, title_r.w, t);
            cx.paragraph(&self.book.title, style, title_r, HAlign::Center);
            cx.hline(
                self.cover_rect.y + self.cover_rect.h * 3 / 4,
                self.cover_rect.x + self.cover_rect.w * 2 / 5,
                self.cover_rect.x + self.cover_rect.w * 3 / 5,
                t.hairline,
                INK,
            );
            if !self.book.author.is_empty() {
                cx.line(
                    &self.book.author,
                    t.caption.gray(INK2),
                    Rect::new(
                        self.cover_rect.x + inset,
                        self.cover_rect.bottom() - self.cover_rect.h / 6,
                        self.cover_rect.w - 2 * inset,
                        self.cover_rect.h / 8,
                    ),
                    HAlign::Center,
                );
            }
        }

        // Kindle Store-style hero metadata beside the cover.
        let h = self.hero_rect;
        let mut hy = h.y;
        let title_h = t.mm(10.5).min(h.h / 3).max(t.mm(6.0));
        cx.text.draw_lines(
            cx.canvas,
            &self.book.title,
            t.heading.weight(Weight::SemiBold),
            Rect::new(h.x, hy, h.w, title_h),
            HAlign::Left,
            2,
        );
        hy += title_h + t.mm(0.6);
        let line_h = t.mm(5.0);
        if !self.book.subtitle.is_empty() && hy + line_h <= h.bottom() {
            cx.line(&self.book.subtitle, t.small.gray(INK2), Rect::new(h.x, hy, h.w, line_h), HAlign::Left);
            hy += line_h;
        }
        if !self.book.author.is_empty() && hy + line_h <= h.bottom() {
            cx.line(
                &format!("by {}", self.book.author),
                t.body.weight(Weight::SemiBold),
                Rect::new(h.x, hy, h.w, line_h + t.mm(0.5)),
                HAlign::Left,
            );
            hy += line_h + t.mm(0.8);
        }
        if !self.book.series.is_empty() && hy + line_h <= h.bottom() {
            cx.line(
                &format!("Series: {}", self.book.series),
                t.small.gray(INK2),
                Rect::new(h.x, hy, h.w, line_h),
                HAlign::Left,
            );
            hy += line_h;
        }
        if let Some(rating) = Self::rating_summary(&self.book)
            && hy + line_h <= h.bottom()
        {
            cx.line(&rating, t.small, Rect::new(h.x, hy, h.w, line_h), HAlign::Left);
            hy += line_h;
        }
        let mut specs = Vec::new();
        if !self.book.extension.is_empty() {
            specs.push(self.book.extension.to_uppercase());
        }
        if !self.book.filesize.is_empty() {
            specs.push(self.book.filesize.clone());
        }
        if !self.book.pages.is_empty() {
            specs.push(format!("{} pp", self.book.pages));
        }
        if !self.book.year.is_empty() && self.book.year != "0" {
            specs.push(self.book.year.clone());
        }
        if !specs.is_empty() && hy + line_h <= h.bottom() {
            cx.line(&specs.join(" · "), t.caption.gray(INK2), Rect::new(h.x, hy, h.w, line_h), HAlign::Left);
        }

        let c = self.sheet.content(t);
        cx.hline(self.divider_y, c.x, c.right(), t.hairline, LINE);

        self.text.draw(cx);
        if let Some(note) = &self.note {
            cx.line(note, t.small.gray(if self.note_is_error { INK } else { INK2 }), self.note_rect, HAlign::Left);
        }
        self.secondary.draw(cx);
        self.primary.draw(cx);
    }

    fn on_gesture(&mut self, g: &Gesture) -> Option<ZLibCardEvent> {
        if self.sheet.on_gesture(g) {
            return Some(ZLibCardEvent::Close);
        }
        if self.primary.on_gesture(g) {
            if let Some(path) = self.downloaded_path.clone() {
                return Some(ZLibCardEvent::Open(path, self.downloaded_book.clone().map(Box::new)));
            }
            if !self.downloading {
                return Some(ZLibCardEvent::Download);
            }
        }
        if self.secondary.on_gesture(g) {
            if self.signed_in {
                if !self.saving_fav && !self.saved_fav {
                    return Some(ZLibCardEvent::SaveFavorite);
                }
            } else {
                return Some(ZLibCardEvent::Close);
            }
        }
        self.text.on_gesture(g);
        None
    }

    fn on_key(&mut self, key: KeyAction) -> bool {
        self.text.on_key(key)
    }
}

enum Tapped {
    Local(Box<Book>),
    Online(Found),
    Catalog(Catalog),
    ZLibBook(Box<ZLibItem>),
    ZLibBooklist(ZLibList),
    ZLibBackToBooklists,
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
    OpenBookBasket,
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
            Item::ZLibBackToBooklists => Some(Tapped::ZLibBackToBooklists),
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
            Item::OpenBookBasket => Some(Tapped::OpenBookBasket),
            Item::Note => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zlib_card_shows_details_and_requires_explicit_download_tap() {
        let theme = Theme::for_dpi(300);
        let screen = Rect::new(0, 0, 1236, 1648);
        let book = ZLibItem {
            id: "42".into(),
            hash: "abc123".into(),
            title: "Dune".into(),
            subtitle: "The Classic Science Fiction Masterpiece".into(),
            author: "Frank Herbert".into(),
            extension: "epub".into(),
            filesize: "1.4 MB".into(),
            year: "1965".into(),
            language: "English".into(),
            description: "Set on the desert planet Arrakis, Dune is the story of the boy Paul Atreides, heir to a noble family tasked with ruling an inhospitable world where the only thing of value is the spice melange, a drug capable of extending life and enhancing consciousness.".into(),
            publisher: "Chilton Books".into(),
            pages: "412".into(),
            series: "Dune Chronicles #1".into(),
            isbn13: "9780441172719".into(),
            categories: vec!["Science Fiction".into(), "Space Opera".into(), "Classic".into()],
            rating: "4.6".into(),
            rating_count: 12840,
            interest_score: "4.9".into(),
            quality_score: "4.8".into(),
            ..ZLibItem::default()
        };

        let mut card = ZLibCard::new(1, &theme, screen, book, None, true, false, crate::i18n::L10n::default());
        assert!(!card.downloading, "opening card must not auto-start download");
        assert!(card.downloaded_path.is_none());

        let tap = |card: &mut ZLibCard, p: crate::geom::Point| {
            let _ = card.on_gesture(&Gesture::Down(p));
            card.on_gesture(&Gesture::Tap(p))
        };

        // Tapping primary button triggers Download.
        let primary_center = card.primary.rect().center();
        assert!(matches!(tap(&mut card, primary_center), Some(ZLibCardEvent::Download)));

        // Marking downloaded switches primary action to Open.
        let saved = PathBuf::from("/tmp/Dune - Frank Herbert.epub");
        card.set_downloaded(saved.clone(), None, &theme);
        assert!(matches!(
            tap(&mut card, primary_center),
            Some(ZLibCardEvent::Open(p, None)) if p == saved
        ));

        // Tapping outside the sheet closes the card.
        assert!(matches!(tap(&mut card, crate::geom::Point::new(5, 5)), Some(ZLibCardEvent::Close)));
    }
}
