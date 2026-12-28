//! Native Rust UI for BookBasket (IRCHighway `#ebooks`), faithfully mirroring
//! `ericthebanana0612/bookbasket-koreader`:
//! - Home hub (Search IRC, Last search results, Manage providers, My basket,
//!   Downloaded books, Clean filenames, Download history, Settings, Connection &
//!   diagnostics)
//! - Search results + multi-select batch add to basket + direct or basket download
//! - Sequential basket download queue with live phase/percentage + Cancel button
//! - Provider filtering (local toggle, Select all/none, Refresh from `#ebooks`)
//! - TLS strict & SPKI public-key pinning, including first-time certificate
//!   inspection (`Inspect legacy server key`) and explicit approval confirmation
//! - Downloaded books manager (Open in Verso, Move to Books, Clean/Rename, Delete)
//! - Batch filename cleaner (`Title - Author.epub`) and Download history.

use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon, Weight};
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, INK2, LINE, PAPER, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Button, ButtonKind, Keyboard, ListEvent, Row, Sheet, TextField};
use crate::zen::bookbasket::{
    self, BookBasketConfig, Catalog, CheckResult, DownloadResult, DownloadedBook, HistoryRecord, IrcBook, JobControl,
    KeyObservation, ProviderMode, ProviderState, RenameItem, TlsMode,
};
use crate::zen::sources;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
enum View {
    Home,
    SearchResults,
    BookDetail { book: IrcBook, from_basket: bool },
    Providers,
    Basket,
    Downloads,
    DownloadedDetail(DownloadedBook),
    RenamePlan,
    History,
    Settings,
    Tools,
    ConnectionSetup,
    TrustOptions,
    KeyInspectConfirm(KeyObservation),
    DeleteConfirm(DownloadedBook),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKind {
    Search,
    Nickname,
    SearchBot,
    DownloadDir,
    MoveDest,
    SearchTimeout,
    DownloadTimeout,
    ManualPin,
    RenameFile,
}

#[derive(Clone)]
enum Item {
    Go(View),
    StartPrompt(PromptKind),
    OpenLastSearch,
    TapResult(IrcBook),
    ToggleSelectResult(String),
    ToggleResultSelectMode,
    SelectResultPage,
    ClearSelection,
    AddSelectedToBasket,
    AddBookToBasket(IrcBook),
    DownloadBook(IrcBook),
    RemoveFromBasket(String),
    ToggleBasketSelectMode,
    ToggleSelectBasket(String),
    DownloadSelectedBasket,
    ToggleProvider(String),
    ProvidersAll(bool),
    RefreshProviders,
    TestConnection,
    InspectServerKey,
    ApproveObservedKey(KeyObservation),
    SetStrictTls,
    ToggleEpubOnly,
    ShowDiagnostics,
    OpenLocalBook(PathBuf, String, String),
    MoveDownloadedBook(DownloadedBook),
    CleanDownloadedBook(DownloadedBook),
    DeleteDownloadedBook(DownloadedBook),
    ToggleRenameSelect(String),
    SelectSafeRenames,
    ApplySelectedRenames,
    Back,
    Note,
}

enum Done {
    Check(anyhow::Result<CheckResult>),
    Probe(anyhow::Result<KeyObservation>),
    Approve(anyhow::Result<BookBasketConfig>),
    Search(anyhow::Result<Catalog>),
    Providers(anyhow::Result<ProviderState>),
    DownloadOne(IrcBook, anyhow::Result<DownloadResult>),
    QueueStep {
        result: anyhow::Result<DownloadResult>,
        remaining: Vec<IrcBook>,
        completed: usize,
        existing: usize,
        total: usize,
    },
}

pub struct BookBasketScreen {
    page: Page,
    screen: Rect,
    store: Store,
    waker: Waker,
    cfg: BookBasketConfig,
    stack: Vec<View>,
    items: Vec<Item>,
    // Cached state
    last_query: String,
    catalog: Option<Catalog>,
    providers: ProviderState,
    basket: Vec<IrcBook>,
    downloads: Vec<DownloadedBook>,
    rename_items: Vec<RenameItem>,
    history: Vec<HistoryRecord>,
    // Multi-select state
    select_mode: bool,
    selected_keys: HashSet<String>,
    selected_renames: HashSet<String>,
    // Input prompt state
    prompt: Option<PromptKind>,
    rename_target: Option<DownloadedBook>,
    field: TextField,
    keyboard: Keyboard,
    // Background job overlay
    job: Option<Job<Done>>,
    job_ctrl: Option<JobControl>,
    cancel_btn: Button,
    job_sheet: Option<Sheet>,
    last_drawn_phase: String,
    last_drawn_pct: u64,
    last_report: Option<String>,
}

impl BookBasketScreen {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let cfg = BookBasketConfig::load(&store);
        let catalog = bookbasket::last_search(&store, &cfg).ok();
        let last_query = catalog.as_ref().map(|c| c.query.clone()).unwrap_or_default();
        let providers = bookbasket::provider_state(&store, &cfg);
        let basket = bookbasket::read_basket(&store);
        let history = bookbasket::read_history(&store);
        let page = Page::new(t, screen, "BookBasket (IRCHighway)", 0);
        let mut field = TextField::new("");
        field.place(Rect::new(t.margin, page.top.rect().bottom() + t.mm(2.0), screen.w - 2 * t.margin, t.target));
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.place(screen, t);
        let mut this = Self {
            page,
            screen,
            store,
            waker,
            cfg,
            stack: vec![View::Home],
            items: Vec::new(),
            last_query,
            catalog,
            providers,
            basket,
            downloads: Vec::new(),
            rename_items: Vec::new(),
            history,
            select_mode: false,
            selected_keys: HashSet::new(),
            selected_renames: HashSet::new(),
            prompt: None,
            rename_target: None,
            field,
            keyboard,
            job: None,
            job_ctrl: None,
            cancel_btn: Button::new("Cancel", ButtonKind::Secondary),
            job_sheet: None,
            last_drawn_phase: String::new(),
            last_drawn_pct: 0,
            last_report: None,
        };
        this.rebuild(t);
        this
    }

    fn view(&self) -> &View {
        self.stack.last().unwrap_or(&View::Home)
    }

    fn push_view(&mut self, view: View, t: &Theme) {
        self.select_mode = false;
        self.selected_keys.clear();
        self.selected_renames.clear();
        self.last_report = None;
        self.stack.push(view);
        self.page.list.page = 0;
        self.rebuild(t);
    }

    fn pop_view(&mut self, t: &Theme) -> bool {
        if self.prompt.take().is_some() {
            self.keyboard.visible = false;
            self.field.focused = false;
            self.rebuild(t);
            return true;
        }
        if self.stack.len() > 1 {
            self.stack.pop();
            self.select_mode = false;
            self.selected_keys.clear();
            self.selected_renames.clear();
            self.page.list.page = 0;
            self.rebuild(t);
            return true;
        }
        false
    }

    fn begin_prompt(
        &mut self,
        kind: PromptKind,
        placeholder: &'static str,
        initial: &str,
        submit: &'static str,
        t: &Theme,
    ) {
        self.prompt = Some(kind);
        self.field = TextField::new(placeholder);
        self.field.set_value(initial);
        self.field.focused = true;
        self.keyboard.set_submit(submit);
        self.keyboard.visible = true;
        self.rebuild(t);
    }

    fn start_job(
        &mut self,
        title: impl Into<String>,
        initial_phase: &str,
        t: &Theme,
        work: impl FnOnce(JobControl) -> Done + Send + 'static,
    ) {
        if let Some(prev) = self.job_ctrl.take() {
            prev.cancel();
        }
        let title = title.into();
        let waker = self.waker.clone();
        let ctrl = JobControl::with_waker(initial_phase, waker.clone());
        let worker_ctrl = ctrl.clone();
        let wifi = self.store.wifi();
        self.job_ctrl = Some(ctrl);
        self.last_drawn_phase = initial_phase.to_owned();
        self.last_drawn_pct = 0;
        let sheet = Sheet::open(title, t.mm(64.0).min(self.screen.h * 2 / 3), self.screen, t);
        let c = sheet.content(t);
        let btn_w = (c.w / 2).max(t.mm(34.0)).min(c.w);
        self.cancel_btn = Button::new("Cancel", ButtonKind::Secondary);
        self.cancel_btn
            .place(Rect::new(c.center().x - btn_w / 2, c.bottom() - t.mm(3.0) - t.button_h, btn_w, t.button_h), t);
        self.job_sheet = Some(sheet);
        self.job = Some(Job::start(&waker, move || {
            let hold = wifi.hold("bookbasket");
            let _ = hold.wait_connected(std::time::Duration::from_secs(25));
            let _ = crate::platform::awake::postpone_sleep();
            work(worker_ctrl)
        }));
    }

    fn title_for_view(&self) -> String {
        match self.view() {
            View::Home => "BookBasket (IRCHighway)".into(),
            View::SearchResults => match &self.catalog {
                Some(c) if !c.query.is_empty() => format!("IRC: {}", c.query),
                _ => "Search results".into(),
            },
            View::BookDetail { book, .. } => book.title.clone(),
            View::Providers => "Manage providers".into(),
            View::Basket => format!("My basket ({})", self.basket.len()),
            View::Downloads => format!("Downloaded books ({})", self.downloads.len()),
            View::DownloadedDetail(b) => b.name.clone(),
            View::RenamePlan => "Clean filenames".into(),
            View::History => "Download history".into(),
            View::Settings => "BookBasket settings".into(),
            View::Tools => "Connection & diagnostics".into(),
            View::ConnectionSetup => "Connection setup".into(),
            View::TrustOptions => "IRC TLS trust".into(),
            View::KeyInspectConfirm(_) => "First-time IRC connection".into(),
            View::DeleteConfirm(_) => "Delete local book".into(),
        }
    }

    fn rebuild(&mut self, t: &Theme) {
        let title = self.title_for_view();
        let reserved = if self.prompt.is_some() { t.target + t.mm(4.5) } else { 0 };
        let keep_page = self.page.list.page;
        self.page = Page::new(t, self.screen, &title, reserved);
        if self.prompt.is_some() {
            let strip = self.page.strip(t);
            self.field.place(Rect::new(strip.x, strip.y + t.mm(2.0), strip.w, t.target));
        }
        let (mut rows, mut items) = (Vec::new(), Vec::new());

        match self.view().clone() {
            View::Home => {
                let tls_note = format!(
                    "TLS: {} · Nick: {} · Bot: @{}",
                    self.cfg.tls_mode.label(),
                    self.cfg.nickname,
                    self.cfg.search_bot
                );
                rows.push(
                    Row::new("Search books (IRC)")
                        .sub(format!("Search #ebooks on irc.irchighway.net · {tls_note}"))
                        .icon(Icon::Search)
                        .chevron(),
                );
                items.push(Item::StartPrompt(PromptKind::Search));

                let last_sub = match &self.catalog {
                    Some(c) => format!("{} — {} shown / {} total", c.query, c.books.len(), c.all_total),
                    None => "No saved search yet".into(),
                };
                rows.push(Row::new("Last search results").sub(last_sub).icon(Icon::List).chevron());
                items.push(Item::OpenLastSearch);

                let enabled = self.providers.providers.iter().filter(|p| p.enabled).count();
                let prov_sub = if self.providers.providers.is_empty() {
                    "All providers enabled (refresh to discover live #ebooks providers)".into()
                } else {
                    format!("{enabled}/{} enabled", self.providers.providers.len())
                };
                rows.push(Row::new("Manage providers").sub(prov_sub).icon(Icon::Globe).chevron());
                items.push(Item::Go(View::Providers));

                rows.push(
                    Row::new("My basket")
                        .sub(format!("{} book(s) queued for download", self.basket.len()))
                        .icon(Icon::Bookmark)
                        .chevron(),
                );
                items.push(Item::Go(View::Basket));

                let dl_count = bookbasket::list_downloaded(&self.store, &self.cfg).len();
                rows.push(
                    Row::new("Downloaded books")
                        .sub(format!("{dl_count} file(s) in {}", self.cfg.resolved_download_dir(&self.store).display()))
                        .icon(Icon::BookOpen)
                        .chevron(),
                );
                items.push(Item::Go(View::Downloads));

                rows.push(
                    Row::new("Clean filenames")
                        .sub("Preview and apply clean Title - Author.epub names")
                        .icon(Icon::Pencil)
                        .chevron(),
                );
                items.push(Item::Go(View::RenamePlan));

                rows.push(
                    Row::new("Download history")
                        .sub(format!("{} recorded transfer(s)", self.history.len()))
                        .icon(Icon::List)
                        .chevron(),
                );
                items.push(Item::Go(View::History));

                rows.push(Row::new("Settings").sub(tls_note).icon(Icon::ZenGear).chevron());
                items.push(Item::Go(View::Settings));

                rows.push(
                    Row::new("Connection & diagnostics")
                        .sub("Test IRC, inspect/approve legacy TLS key, diagnostics")
                        .icon(Icon::Wifi)
                        .chevron(),
                );
                items.push(Item::Go(View::Tools));
            }

            View::SearchResults => {
                if let Some(cat) = &self.catalog {
                    let summary = format!(
                        "{} shown · {} enabled · {} total{}",
                        cat.books.len(),
                        cat.total,
                        cat.all_total,
                        if cat.truncated { " (capped at 600)" } else { "" }
                    );
                    rows.push(Row::new("New IRC search").sub(summary).icon(Icon::Search).chevron());
                    items.push(Item::StartPrompt(PromptKind::Search));

                    if !cat.books.is_empty() {
                        if self.select_mode {
                            rows.push(
                                Row::new(format!("Add {} selected to basket", self.selected_keys.len()))
                                    .sub("Tap books below to toggle (up to 30)")
                                    .icon(Icon::Check),
                            );
                            items.push(Item::AddSelectedToBasket);
                            rows.push(Row::new("Select all on this page (max 30)").icon(Icon::SquareCheck));
                            items.push(Item::SelectResultPage);
                            rows.push(Row::new("Clear selection & exit multi-select"));
                            items.push(Item::ClearSelection);
                        } else {
                            rows.push(
                                Row::new("Multi-select for basket")
                                    .sub("Pick up to 30 results at once")
                                    .icon(Icon::SquareCheck),
                            );
                            items.push(Item::ToggleResultSelectMode);
                        }
                    }

                    rows.push(
                        Row::new("Filter providers")
                            .sub("Applied locally with no new IRC search")
                            .icon(Icon::Globe)
                            .chevron(),
                    );
                    items.push(Item::Go(View::Providers));

                    rows.push(Row::new(format!("My basket ({})", self.basket.len())).icon(Icon::Bookmark).chevron());
                    items.push(Item::Go(View::Basket));

                    if cat.books.is_empty() {
                        rows.push(
                            Row::new("No matching books shown")
                                .sub("Check provider filters or EPUB-only setting")
                                .dim(),
                        );
                        items.push(Item::Note);
                    } else {
                        for book in &cat.books {
                            if self.select_mode {
                                let checked = self.selected_keys.contains(&book.key);
                                rows.push(
                                    Row::new(format!("{} {}", if checked { "[x]" } else { "[ ]" }, book.title))
                                        .sub(book.subtitle()),
                                );
                                items.push(Item::ToggleSelectResult(book.key.clone()));
                            } else {
                                rows.push(
                                    Row::new(book.title.clone()).sub(book.subtitle()).icon(Icon::BookOpen).chevron(),
                                );
                                items.push(Item::TapResult(book.clone()));
                            }
                        }
                    }
                } else {
                    rows.push(Row::new("No search results yet").sub("Tap below to search #ebooks on IRCHighway").dim());
                    items.push(Item::Note);
                    rows.push(Row::new("Search books (IRC)").icon(Icon::Search).chevron());
                    items.push(Item::StartPrompt(PromptKind::Search));
                }
            }

            View::BookDetail { book, from_basket } => {
                let author = if book.author.is_empty() { "Unknown author" } else { book.author.as_str() };
                rows.push(Row::new(book.title.clone()).sub(format!("by {author}")).dim());
                items.push(Item::Note);
                rows.push(
                    Row::new(format!("{} · {}", book.format.to_uppercase(), book.size))
                        .sub(format!("Provider: {}", book.server))
                        .dim(),
                );
                items.push(Item::Note);

                if !from_basket {
                    let in_basket = self.basket.iter().any(|b| b.key == book.key);
                    rows.push(
                        Row::new(if in_basket { "Already in basket" } else { "Add to basket" })
                            .sub("Queue for single or sequential batch download")
                            .icon(Icon::Bookmark),
                    );
                    items.push(if in_basket { Item::Note } else { Item::AddBookToBasket(book.clone()) });
                }
                rows.push(
                    Row::new(format!("Download {}", book.format.to_uppercase()))
                        .sub("Connects to #ebooks, requests DCC transfer, validates & adds to Books")
                        .icon(Icon::Check),
                );
                items.push(Item::DownloadBook(book.clone()));

                if from_basket {
                    rows.push(Row::new("Remove from basket").icon(Icon::Trash));
                    items.push(Item::RemoveFromBasket(book.key.clone()));
                }
                rows.push(Row::new("Back").icon(Icon::ArrowLeft));
                items.push(Item::Back);
            }

            View::Providers => {
                let enabled = self.providers.providers.iter().filter(|p| p.enabled).count();
                let mode_desc = match self.providers.mode {
                    ProviderMode::All => "All providers enabled (including newly discovered ones)",
                    ProviderMode::Selected if enabled == 0 => "No providers selected",
                    ProviderMode::Selected => "Selected providers only",
                };
                rows.push(
                    Row::new(format!("{enabled}/{} providers enabled", self.providers.providers.len()))
                        .sub(mode_desc)
                        .dim(),
                );
                items.push(Item::Note);

                rows.push(
                    Row::new("Refresh provider list from #ebooks")
                        .sub("Joins channel to read live provider bots")
                        .icon(Icon::Refresh),
                );
                items.push(Item::RefreshProviders);
                rows.push(Row::new("Select all providers").icon(Icon::Check));
                items.push(Item::ProvidersAll(true));
                rows.push(Row::new("Select none"));
                items.push(Item::ProvidersAll(false));

                if self.providers.providers.is_empty() {
                    rows.push(
                        Row::new("No providers discovered yet")
                            .sub("Tap Refresh provider list above or run a search")
                            .dim(),
                    );
                    items.push(Item::Note);
                } else {
                    for p in &self.providers.providers {
                        let sub = if !self.providers.query.is_empty() {
                            format!("{} match(es) for \"{}\"", p.count, self.providers.query)
                        } else {
                            "IRC #ebooks provider".into()
                        };
                        rows.push(Row::new(p.name.clone()).sub(sub).toggle(p.enabled));
                        items.push(Item::ToggleProvider(p.name.clone()));
                    }
                }
            }

            View::Basket => {
                if let Some(report) = &self.last_report {
                    rows.push(Row::new("Last queue result").sub(report.clone()).dim());
                    items.push(Item::Note);
                }
                if self.basket.is_empty() {
                    rows.push(Row::new("Your basket is empty").sub("Search IRC and add books to your basket").dim());
                    items.push(Item::Note);
                    rows.push(Row::new("Search books (IRC)").icon(Icon::Search).chevron());
                    items.push(Item::StartPrompt(PromptKind::Search));
                } else {
                    if self.select_mode {
                        rows.push(
                            Row::new(format!("Download {} selected sequentially", self.selected_keys.len()))
                                .sub("Downloads one book at a time; stops on error or cancel")
                                .icon(Icon::Check),
                        );
                        items.push(Item::DownloadSelectedBasket);
                        rows.push(Row::new("Clear selection & exit multi-select"));
                        items.push(Item::ClearSelection);
                    } else {
                        rows.push(
                            Row::new("Multi-select to download sequentially")
                                .sub("Queue up to 30 books for sequential transfer")
                                .icon(Icon::SquareCheck),
                        );
                        items.push(Item::ToggleBasketSelectMode);
                    }
                    for book in &self.basket {
                        if self.select_mode {
                            let checked = self.selected_keys.contains(&book.key);
                            rows.push(
                                Row::new(format!("{} {}", if checked { "[x]" } else { "[ ]" }, book.title))
                                    .sub(book.subtitle()),
                            );
                            items.push(Item::ToggleSelectBasket(book.key.clone()));
                        } else {
                            rows.push(Row::new(book.title.clone()).sub(book.subtitle()).icon(Icon::BookOpen).chevron());
                            items.push(Item::Go(View::BookDetail { book: book.clone(), from_basket: true }));
                        }
                    }
                }
            }

            View::Downloads => {
                let dl_dir = self.cfg.resolved_download_dir(&self.store);
                let move_dir = self.cfg.resolved_move_dir(&self.store);
                rows.push(
                    Row::new("Move destination")
                        .sub(move_dir.to_string_lossy().into_owned())
                        .icon(Icon::Folder)
                        .chevron(),
                );
                items.push(Item::StartPrompt(PromptKind::MoveDest));
                if self.downloads.is_empty() {
                    rows.push(Row::new("No downloaded books yet").sub(format!("Folder: {}", dl_dir.display())).dim());
                    items.push(Item::Note);
                } else {
                    for b in &self.downloads {
                        let kb = (b.size + 512) / 1024;
                        let sub = if b.clean_name != b.name {
                            format!("{kb} KB · Suggested: {}", b.clean_name)
                        } else {
                            format!("{kb} KB · Clean filename")
                        };
                        rows.push(Row::new(b.name.clone()).sub(sub).icon(Icon::BookOpen).chevron());
                        items.push(Item::Go(View::DownloadedDetail(b.clone())));
                    }
                }
            }

            View::DownloadedDetail(b) => {
                rows.push(Row::new("Open book in reader").icon(Icon::BookOpen));
                items.push(Item::OpenLocalBook(b.path.clone(), b.name.clone(), String::new()));

                let dest = self.cfg.resolved_move_dir(&self.store);
                rows.push(
                    Row::new("Move to Books folder")
                        .sub(format!("Verified SHA-256 copy into {}", dest.display()))
                        .icon(Icon::FolderInput),
                );
                items.push(Item::MoveDownloadedBook(b.clone()));

                if b.clean_name != b.name {
                    rows.push(Row::new("Clean filename").sub(format!("→ {}", b.clean_name)).icon(Icon::Pencil));
                    items.push(Item::CleanDownloadedBook(b.clone()));
                }

                rows.push(Row::new("Rename file…").icon(Icon::Pencil));
                items.push(Item::StartPrompt(PromptKind::RenameFile));

                rows.push(Row::new("Permanently delete book").icon(Icon::Trash));
                items.push(Item::Go(View::DeleteConfirm(b)));
            }

            View::DeleteConfirm(b) => {
                rows.push(
                    Row::new(format!("Delete \"{}\" permanently?", b.name))
                        .sub("Removes the book file from disk. This cannot be undone.")
                        .dim(),
                );
                items.push(Item::Note);
                rows.push(Row::new("Delete permanently").icon(Icon::Trash));
                items.push(Item::DeleteDownloadedBook(b));
                rows.push(Row::new("Cancel").icon(Icon::ArrowLeft));
                items.push(Item::Back);
            }

            View::RenamePlan => {
                if self.rename_items.is_empty() {
                    rows.push(Row::new("All filenames are already clean").dim());
                    items.push(Item::Note);
                } else {
                    rows.push(
                        Row::new(format!("Apply {} selected rename(s)", self.selected_renames.len()))
                            .sub("Existing files are never overwritten")
                            .icon(Icon::Check),
                    );
                    items.push(Item::ApplySelectedRenames);
                    rows.push(Row::new("Select safe files (max 30)").icon(Icon::SquareCheck));
                    items.push(Item::SelectSafeRenames);
                    for item in &self.rename_items {
                        if let Some(reason) = &item.reason {
                            rows.push(Row::new(format!("[-] {}", item.from)).sub(format!("Skipped: {reason}")).dim());
                            items.push(Item::Note);
                        } else {
                            let checked = self.selected_renames.contains(&item.from);
                            rows.push(
                                Row::new(format!("{} {}", if checked { "[x]" } else { "[ ]" }, item.from))
                                    .sub(format!("→ {}", item.to)),
                            );
                            items.push(Item::ToggleRenameSelect(item.from.clone()));
                        }
                    }
                }
            }

            View::History => {
                if self.history.is_empty() {
                    rows.push(Row::new("No download history yet").dim());
                    items.push(Item::Note);
                } else {
                    for rec in self.history.iter().rev() {
                        let sub = if rec.status == "success" {
                            format!("Saved: {}", rec.path)
                        } else {
                            format!("Failed: {}", rec.error)
                        };
                        let p = PathBuf::from(&rec.path);
                        if rec.status == "success" && p.is_file() {
                            rows.push(
                                Row::new(format!("{} (saved)", rec.title)).sub(sub).icon(Icon::BookOpen).chevron(),
                            );
                            items.push(Item::OpenLocalBook(p, rec.title.clone(), rec.author.clone()));
                        } else {
                            rows.push(Row::new(format!("{} ({})", rec.title, rec.status)).sub(sub).dim());
                            items.push(Item::Note);
                        }
                    }
                }
            }

            View::Settings => {
                rows.push(Row::new("Nickname").value(self.cfg.nickname.clone()).chevron());
                items.push(Item::StartPrompt(PromptKind::Nickname));
                rows.push(Row::new("Search bot").value(format!("@{}", self.cfg.search_bot)).chevron());
                items.push(Item::StartPrompt(PromptKind::SearchBot));
                rows.push(
                    Row::new("IRC TLS trust")
                        .sub(if self.cfg.tls_mode == TlsMode::Pinned {
                            format!("Pinned: {}…", &self.cfg.tls_pin[..16.min(self.cfg.tls_pin.len())])
                        } else {
                            "Strict certificate verification".into()
                        })
                        .value(self.cfg.tls_mode.label())
                        .chevron(),
                );
                items.push(Item::Go(View::TrustOptions));
                rows.push(
                    Row::new("Download directory")
                        .sub(self.cfg.resolved_download_dir(&self.store).to_string_lossy().into_owned())
                        .chevron(),
                );
                items.push(Item::StartPrompt(PromptKind::DownloadDir));
                rows.push(
                    Row::new("EPUB only").sub("Filter search results and downloads to EPUB").toggle(self.cfg.epub_only),
                );
                items.push(Item::ToggleEpubOnly);
                rows.push(Row::new("Search timeout").value(format!("{}s", self.cfg.search_timeout_secs)).chevron());
                items.push(Item::StartPrompt(PromptKind::SearchTimeout));
                rows.push(Row::new("Download timeout").value(format!("{}s", self.cfg.download_timeout_secs)).chevron());
                items.push(Item::StartPrompt(PromptKind::DownloadTimeout));
            }

            View::Tools => {
                rows.push(
                    Row::new("Connection setup")
                        .sub("Test IRC, inspect legacy key, configure TLS pin")
                        .icon(Icon::Wifi)
                        .chevron(),
                );
                items.push(Item::Go(View::ConnectionSetup));
                rows.push(
                    Row::new("IRC connection test")
                        .sub("Connects over TLS and checks IRC registration")
                        .icon(Icon::Check),
                );
                items.push(Item::TestConnection);
                rows.push(
                    Row::new("Diagnostics & about").sub("Native Rust BookBasket port for ZenVerso").icon(Icon::Info),
                );
                items.push(Item::ShowDiagnostics);
            }

            View::ConnectionSetup => {
                rows.push(
                    Row::new(format!("TLS mode: {}", self.cfg.tls_mode.label()))
                        .sub(if self.cfg.tls_mode == TlsMode::Strict && self.cfg.tls_pin.is_empty() {
                            "Strict is default. If IRCHighway uses a legacy cert, inspect the server key below."
                        } else {
                            "Saved public key is never replaced automatically. Verify any changed key independently."
                        })
                        .dim(),
                );
                items.push(Item::Note);

                rows.push(Row::new("Test connection").sub("Connects to irc.irchighway.net:6697").icon(Icon::Check));
                items.push(Item::TestConnection);

                if self.cfg.tls_mode == TlsMode::Strict && self.cfg.tls_pin.is_empty() {
                    rows.push(
                        Row::new("Inspect legacy server key")
                            .sub("TLS-only inspection (sends no IRC nick or search)")
                            .icon(Icon::Search),
                    );
                    items.push(Item::InspectServerKey);
                }

                rows.push(
                    Row::new("Configure certificate trust")
                        .sub("Strict mode or manual 64-hex SHA-256 SPKI pin")
                        .icon(Icon::ZenGear)
                        .chevron(),
                );
                items.push(Item::Go(View::TrustOptions));
            }

            View::TrustOptions => {
                rows.push(
                    Row::new("Strict certificate verification")
                        .sub("Standard CA + hostname verification")
                        .toggle(self.cfg.tls_mode == TlsMode::Strict),
                );
                items.push(Item::SetStrictTls);
                rows.push(
                    Row::new("Approve a public key fingerprint")
                        .sub(if self.cfg.tls_pin.is_empty() {
                            "Enter 64-character SHA-256 SPKI hex fingerprint".into()
                        } else {
                            format!("Current: {}…", &self.cfg.tls_pin[..24.min(self.cfg.tls_pin.len())])
                        })
                        .chevron(),
                );
                items.push(Item::StartPrompt(PromptKind::ManualPin));
            }

            View::KeyInspectConfirm(obs) => {
                rows.push(
                    Row::new("Server identity NOT verified")
                        .sub(format!("Address: {} ({})", obs.ipv4, obs.route_source))
                        .dim(),
                );
                items.push(Item::Note);
                let first = &obs.fingerprint[..32.min(obs.fingerprint.len())];
                let second = if obs.fingerprint.len() > 32 { &obs.fingerprint[32..] } else { "" };
                rows.push(Row::new("SHA-256 public key (1/2)").sub(first).dim());
                items.push(Item::Note);
                if !second.is_empty() {
                    rows.push(Row::new("SHA-256 public key (2/2)").sub(second).dim());
                    items.push(Item::Note);
                }
                rows.push(
                    Row::new("Trust and remember key")
                        .sub("Re-verifies this exact key before saving; future connections require it")
                        .icon(Icon::Check),
                );
                items.push(Item::ApproveObservedKey(obs));
                rows.push(Row::new("Cancel").icon(Icon::ArrowLeft));
                items.push(Item::Back);
            }
        }

        self.items = items;
        self.page.set(rows, t);
        let max_p = self.page.list.paging().pages().saturating_sub(1);
        self.page.list.page = keep_page.min(max_p);
    }

    fn submit_prompt(&mut self, cx: &mut EventCx) {
        let Some(kind) = self.prompt.take() else { return };
        let value = self.field.value().trim().to_owned();
        self.keyboard.visible = false;
        self.field.focused = false;
        let t = cx.theme;

        match kind {
            PromptKind::Search => {
                if value.is_empty() {
                    self.rebuild(t);
                    return;
                }
                self.last_query = value.clone();
                let (store, cfg) = (self.store.clone(), self.cfg.clone());
                self.start_job("Searching IRCHighway", "Connecting to IRC", t, move |ctrl| {
                    Done::Search(bookbasket::search_irc(&store, &cfg, &value, &ctrl))
                });
            }
            PromptKind::Nickname => {
                if !bookbasket::valid_nickname(&value) {
                    cx.toast("Invalid nickname (start with a letter, 1–30 chars)", None);
                } else {
                    self.cfg.nickname = value;
                    let _ = self.cfg.save(&self.store);
                    cx.toast("Updated nickname", Some(Icon::Check));
                }
                self.rebuild(t);
            }
            PromptKind::SearchBot => {
                let bot = value.trim_start_matches('@').to_owned();
                if !bookbasket::valid_nickname(&bot) {
                    cx.toast("Invalid search bot nickname", None);
                } else {
                    self.cfg.search_bot = bot;
                    let _ = self.cfg.save(&self.store);
                    cx.toast("Updated search bot", Some(Icon::Check));
                }
                self.rebuild(t);
            }
            PromptKind::DownloadDir => {
                let p = PathBuf::from(&value);
                if !value.is_empty() && (!p.is_absolute() || !bookbasket::is_safe_user_dir(&p)) {
                    cx.toast("Choose an absolute path outside protected Kindle/KOReader folders", None);
                } else {
                    self.cfg.download_dir = value;
                    let _ = self.cfg.save(&self.store);
                    cx.toast("Updated download folder", Some(Icon::Check));
                }
                self.rebuild(t);
            }
            PromptKind::MoveDest => {
                let p = PathBuf::from(&value);
                if !value.is_empty() && (!p.is_absolute() || !bookbasket::is_safe_user_dir(&p)) {
                    cx.toast("Choose an absolute path outside protected folders", None);
                } else {
                    self.cfg.move_destination = value;
                    let _ = self.cfg.save(&self.store);
                    cx.toast("Updated move destination", Some(Icon::Check));
                }
                self.rebuild(t);
            }
            PromptKind::SearchTimeout => {
                if let Ok(n) = value.parse::<u64>()
                    && (15..=300).contains(&n)
                {
                    self.cfg.search_timeout_secs = n;
                    let _ = self.cfg.save(&self.store);
                    cx.toast(format!("Search timeout: {n}s"), Some(Icon::Check));
                } else {
                    cx.toast("Enter a whole number from 15 to 300", None);
                }
                self.rebuild(t);
            }
            PromptKind::DownloadTimeout => {
                if let Ok(n) = value.parse::<u64>()
                    && (30..=1800).contains(&n)
                {
                    self.cfg.download_timeout_secs = n;
                    let _ = self.cfg.save(&self.store);
                    cx.toast(format!("Download timeout: {n}s"), Some(Icon::Check));
                } else {
                    cx.toast("Enter a whole number from 30 to 1800", None);
                }
                self.rebuild(t);
            }
            PromptKind::ManualPin => {
                let pin: String = value.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
                if !bookbasket::is_valid_pin(&pin) {
                    cx.toast("Expected 64 hexadecimal characters", None);
                } else {
                    self.cfg.tls_mode = TlsMode::Pinned;
                    self.cfg.tls_pin = pin;
                    let _ = self.cfg.save(&self.store);
                    cx.toast("Approved IRC public key pin", Some(Icon::Check));
                }
                self.rebuild(t);
            }
            PromptKind::RenameFile => {
                if let Some(target) = self.rename_target.take() {
                    let ext = target.path.extension().and_then(|e| e.to_str()).unwrap_or("epub");
                    if value.is_empty() || value.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
                        cx.toast("Enter a valid filename", None);
                    } else if let Some(parent) = target.path.parent() {
                        let dst = parent.join(format!("{value}.{ext}"));
                        match bookbasket::move_or_rename_book(&self.store, &target.path, &dst) {
                            Ok(()) => {
                                cx.toast("Renamed book", Some(Icon::Check));
                                self.downloads = bookbasket::list_downloaded(&self.store, &self.cfg);
                                self.pop_view(t);
                                return;
                            }
                            Err(e) => cx.toast(failed(&e), None),
                        }
                    }
                }
                self.rebuild(t);
            }
        }
    }

    fn start_queue_step(
        &mut self,
        book: IrcBook,
        remaining: Vec<IrcBook>,
        completed: usize,
        existing: usize,
        total: usize,
        t: &Theme,
    ) {
        let (store, cfg) = (self.store.clone(), self.cfg.clone());
        let step_num = total - remaining.len();
        self.start_job(format!("Downloading {step_num} of {total}"), "Connecting to IRC", t, move |ctrl| {
            let result = bookbasket::download_irc_book(&store, &cfg, &book, &ctrl);
            Done::QueueStep { result, remaining, completed, existing, total }
        });
    }

    fn run_item(&mut self, item: Item, cx: &mut EventCx) -> Action {
        let t = cx.theme;
        match item {
            Item::Note => {}
            Item::Back => {
                self.pop_view(t);
            }
            Item::Go(view) => {
                match &view {
                    View::Providers => self.providers = bookbasket::provider_state(&self.store, &self.cfg),
                    View::Basket => self.basket = bookbasket::read_basket(&self.store),
                    View::Downloads => self.downloads = bookbasket::list_downloaded(&self.store, &self.cfg),
                    View::RenamePlan => self.rename_items = bookbasket::rename_plan(&self.store, &self.cfg),
                    View::History => self.history = bookbasket::read_history(&self.store),
                    _ => {}
                }
                self.push_view(view, t);
            }
            Item::StartPrompt(kind) => match kind {
                PromptKind::Search => {
                    let prev = self.last_query.clone();
                    self.begin_prompt(kind, "Title or author for IRCHighway", &prev, "Search", t);
                }
                PromptKind::Nickname => {
                    let cur = self.cfg.nickname.clone();
                    self.begin_prompt(kind, "IRC nickname", &cur, "Save", t);
                }
                PromptKind::SearchBot => {
                    let cur = self.cfg.search_bot.clone();
                    self.begin_prompt(kind, "search", &cur, "Save", t);
                }
                PromptKind::DownloadDir => {
                    let cur = self.cfg.resolved_download_dir(&self.store).to_string_lossy().into_owned();
                    self.begin_prompt(kind, "Absolute download folder path", &cur, "Save", t);
                }
                PromptKind::MoveDest => {
                    let cur = self.cfg.resolved_move_dir(&self.store).to_string_lossy().into_owned();
                    self.begin_prompt(kind, "Move destination folder", &cur, "Save", t);
                }
                PromptKind::SearchTimeout => {
                    let cur = self.cfg.search_timeout_secs.to_string();
                    self.begin_prompt(kind, "15 to 300 seconds", &cur, "Save", t);
                }
                PromptKind::DownloadTimeout => {
                    let cur = self.cfg.download_timeout_secs.to_string();
                    self.begin_prompt(kind, "30 to 1800 seconds", &cur, "Save", t);
                }
                PromptKind::ManualPin => {
                    let cur = self.cfg.tls_pin.clone();
                    self.begin_prompt(kind, "64-hex SHA-256 SPKI pin", &cur, "Approve", t);
                }
                PromptKind::RenameFile => {
                    if let View::DownloadedDetail(b) = self.view().clone() {
                        let stem = b.path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
                        self.rename_target = Some(b);
                        self.begin_prompt(kind, "New filename (without extension)", &stem, "Rename", t);
                    }
                }
            },
            Item::OpenLastSearch => match bookbasket::last_search(&self.store, &self.cfg) {
                Ok(cat) => {
                    self.last_query = cat.query.clone();
                    self.catalog = Some(cat);
                    self.push_view(View::SearchResults, t);
                }
                Err(e) => cx.toast(failed(&e), None),
            },
            Item::TapResult(book) => {
                self.push_view(View::BookDetail { book, from_basket: false }, t);
            }
            Item::ToggleResultSelectMode | Item::ToggleBasketSelectMode => {
                self.select_mode = !self.select_mode;
                self.selected_keys.clear();
                self.rebuild(t);
            }
            Item::ToggleSelectResult(key) | Item::ToggleSelectBasket(key) => {
                if !self.selected_keys.remove(&key) {
                    if self.selected_keys.len() >= 30 {
                        cx.toast("Select up to 30 books per batch", None);
                    } else {
                        self.selected_keys.insert(key);
                    }
                }
                self.rebuild(t);
            }
            Item::SelectResultPage => {
                if let Some(cat) = &self.catalog {
                    for b in &cat.books {
                        if self.selected_keys.len() >= 30 {
                            break;
                        }
                        self.selected_keys.insert(b.key.clone());
                    }
                }
                self.rebuild(t);
            }
            Item::ClearSelection => {
                self.select_mode = false;
                self.selected_keys.clear();
                self.rebuild(t);
            }
            Item::AddSelectedToBasket => {
                if let Some(cat) = &self.catalog {
                    let picked: Vec<IrcBook> =
                        cat.books.iter().filter(|b| self.selected_keys.contains(&b.key)).cloned().collect();
                    if picked.is_empty() {
                        cx.toast("Select at least one book", None);
                    } else {
                        match bookbasket::add_to_basket(&self.store, &picked) {
                            Ok(all) => {
                                self.basket = all;
                                self.select_mode = false;
                                self.selected_keys.clear();
                                cx.toast(format!("Saved to basket ({} total)", self.basket.len()), Some(Icon::Check));
                                self.rebuild(t);
                            }
                            Err(e) => cx.toast(failed(&e), None),
                        }
                    }
                }
            }
            Item::AddBookToBasket(book) => match bookbasket::add_to_basket(&self.store, &[book]) {
                Ok(all) => {
                    self.basket = all;
                    cx.toast(format!("Saved to basket ({} books)", self.basket.len()), Some(Icon::Check));
                    self.rebuild(t);
                }
                Err(e) => cx.toast(failed(&e), None),
            },
            Item::RemoveFromBasket(key) => match bookbasket::remove_from_basket(&self.store, &key) {
                Ok(all) => {
                    self.basket = all;
                    cx.toast("Removed from basket", Some(Icon::Check));
                    self.pop_view(t);
                }
                Err(e) => cx.toast(failed(&e), None),
            },
            Item::DownloadBook(book) => {
                let (store, cfg) = (self.store.clone(), self.cfg.clone());
                let title = format!("Downloading {}", book.title);
                self.start_job(title, "Connecting to IRC", t, move |ctrl| {
                    let res = bookbasket::download_irc_book(&store, &cfg, &book, &ctrl);
                    Done::DownloadOne(book, res)
                });
            }
            Item::DownloadSelectedBasket => {
                let mut picked: Vec<IrcBook> =
                    self.basket.iter().filter(|b| self.selected_keys.contains(&b.key)).cloned().collect();
                if picked.is_empty() {
                    cx.toast("Select at least one book", None);
                } else {
                    self.select_mode = false;
                    self.selected_keys.clear();
                    let total = picked.len();
                    let first = picked.remove(0);
                    self.start_queue_step(first, picked, 0, 0, total, t);
                }
            }
            Item::ToggleProvider(name) => match bookbasket::toggle_provider(&self.store, &self.cfg, &name) {
                Ok(state) => {
                    self.providers = state;
                    self.catalog = bookbasket::last_search(&self.store, &self.cfg).ok();
                    self.rebuild(t);
                }
                Err(e) => cx.toast(failed(&e), None),
            },
            Item::ProvidersAll(all) => match bookbasket::set_all_providers(&self.store, &self.cfg, all) {
                Ok(state) => {
                    self.providers = state;
                    self.catalog = bookbasket::last_search(&self.store, &self.cfg).ok();
                    self.rebuild(t);
                }
                Err(e) => cx.toast(failed(&e), None),
            },
            Item::RefreshProviders => {
                let (store, cfg) = (self.store.clone(), self.cfg.clone());
                self.start_job("Discovering IRC providers", "Connecting to IRC", t, move |ctrl| {
                    Done::Providers(bookbasket::refresh_providers(&store, &cfg, &ctrl))
                });
            }
            Item::TestConnection => {
                let (store, cfg) = (self.store.clone(), self.cfg.clone());
                self.start_job("Testing IRC connection", "Connecting to IRC", t, move |ctrl| {
                    Done::Check(bookbasket::check_irc(&store, &cfg, &ctrl))
                });
            }
            Item::InspectServerKey => {
                let (store, cfg) = (self.store.clone(), self.cfg.clone());
                self.start_job("Inspecting server certificate", "Resolving IRC server", t, move |ctrl| {
                    Done::Probe(bookbasket::probe_server_key(&store, &cfg, &ctrl))
                });
            }
            Item::ApproveObservedKey(obs) => {
                let store = self.store.clone();
                self.start_job("Confirming selected key", "Checking key again", t, move |ctrl| {
                    Done::Approve(bookbasket::approve_server_key(&store, &obs, &ctrl))
                });
            }
            Item::SetStrictTls => {
                self.cfg.tls_mode = TlsMode::Strict;
                self.cfg.tls_pin.clear();
                self.cfg.cached_route_ip.clear();
                let _ = self.cfg.save(&self.store);
                cx.toast("Switched to Strict TLS verification", Some(Icon::Check));
                self.rebuild(t);
            }
            Item::ToggleEpubOnly => {
                self.cfg.epub_only = !self.cfg.epub_only;
                let _ = self.cfg.save(&self.store);
                self.catalog = bookbasket::last_search(&self.store, &self.cfg).ok();
                self.rebuild(t);
            }
            Item::ShowDiagnostics => {
                let dir = self.cfg.resolved_download_dir(&self.store);
                let writable = std::fs::create_dir_all(&dir).is_ok();
                cx.toast(
                    format!(
                        "Native Rust BookBasket · TLS: {} · Storage writable: {}",
                        self.cfg.tls_mode.label(),
                        if writable { "yes" } else { "no" }
                    ),
                    Some(Icon::Info),
                );
            }
            Item::OpenLocalBook(path, title, author) => {
                if let Some(book) = sources::find_in_library(&self.store, &path, &title, &author)
                    .or_else(|| sources::register_in_library(&self.store, &path, &title, &author))
                {
                    return Action::OpenBook(Box::new(book));
                }
                cx.toast("Couldn't open that book", None);
            }
            Item::MoveDownloadedBook(b) => {
                let dest_dir = self.cfg.resolved_move_dir(&self.store);
                let dst = dest_dir.join(&b.name);
                match bookbasket::move_or_rename_book(&self.store, &b.path, &dst) {
                    Ok(()) => {
                        cx.toast(format!("Moved to {}", dest_dir.display()), Some(Icon::Check));
                        self.downloads = bookbasket::list_downloaded(&self.store, &self.cfg);
                        self.pop_view(t);
                    }
                    Err(e) => cx.toast(failed(&e), None),
                }
            }
            Item::CleanDownloadedBook(b) => {
                if let Some(parent) = b.path.parent() {
                    let dst = parent.join(&b.clean_name);
                    match bookbasket::move_or_rename_book(&self.store, &b.path, &dst) {
                        Ok(()) => {
                            cx.toast(format!("Renamed to {}", b.clean_name), Some(Icon::Check));
                            self.downloads = bookbasket::list_downloaded(&self.store, &self.cfg);
                            self.pop_view(t);
                        }
                        Err(e) => cx.toast(failed(&e), None),
                    }
                }
            }
            Item::DeleteDownloadedBook(b) => match bookbasket::delete_downloaded_book(&b.path) {
                Ok(()) => {
                    cx.toast(format!("Deleted {}", b.name), Some(Icon::Check));
                    self.downloads = bookbasket::list_downloaded(&self.store, &self.cfg);
                    // Pop DeleteConfirm and DownloadedDetail back to Downloads list
                    self.pop_view(t);
                    self.pop_view(t);
                }
                Err(e) => cx.toast(failed(&e), None),
            },
            Item::ToggleRenameSelect(name) => {
                if !self.selected_renames.remove(&name) {
                    if self.selected_renames.len() >= 30 {
                        cx.toast("Select up to 30 files per batch", None);
                    } else {
                        self.selected_renames.insert(name);
                    }
                }
                self.rebuild(t);
            }
            Item::SelectSafeRenames => {
                self.selected_renames.clear();
                for item in &self.rename_items {
                    if item.reason.is_none() && self.selected_renames.len() < 30 {
                        self.selected_renames.insert(item.from.clone());
                    }
                }
                self.rebuild(t);
            }
            Item::ApplySelectedRenames => {
                let mut renamed = 0usize;
                let mut skipped = 0usize;
                for item in &self.rename_items {
                    if self.selected_renames.contains(&item.from) && item.reason.is_none() {
                        match bookbasket::move_or_rename_book(&self.store, &item.path, &item.destination) {
                            Ok(()) => renamed += 1,
                            Err(_) => skipped += 1,
                        }
                    }
                }
                self.selected_renames.clear();
                self.rename_items = bookbasket::rename_plan(&self.store, &self.cfg);
                cx.toast(format!("{renamed} renamed; {skipped} skipped"), Some(Icon::Check));
                self.rebuild(t);
            }
        }
        Action::None
    }
}

impl Screen for BookBasketScreen {
    fn name(&self) -> &'static str {
        "BookBasket"
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if self.prompt.is_some() {
            self.field.draw(cx);
        }
        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
        if let Some(sheet) = &mut self.job_sheet {
            let t = cx.theme;
            sheet.draw(cx);
            let c = sheet.content(t);
            let prog = self.job_ctrl.as_ref().map(JobControl::snapshot).unwrap_or_default();
            let cancelling = self.job_ctrl.as_ref().is_some_and(JobControl::is_cancelled);
            let phase = if cancelling { "Cancelling — please wait…" } else { &prog.phase };
            let phase_r = Rect::new(c.x, c.y + t.mm(2.0), c.w, t.mm(12.0));
            cx.text.draw_lines(cx.canvas, phase, t.body.weight(Weight::SemiBold), phase_r, HAlign::Center, 2);
            if !cancelling && prog.total > 0 {
                // Quantise progress in 10% steps for e-ink cleanliness.
                let pct = ((prog.bytes.saturating_mul(10) / prog.total.max(1)).min(10)) * 10;
                let bar_y = phase_r.bottom() + t.mm(4.0);
                let bar_h = t.mm(3.5);
                let bar_r = Rect::new(c.x + t.mm(4.0), bar_y, (c.w - t.mm(8.0)).max(1), bar_h);
                cx.canvas.fill_rounded_rect(bar_r, t.radius, PAPER);
                cx.canvas.stroke_rounded_rect(bar_r, t.radius, t.border as f32, INK);
                let fill_w = (bar_r.w as u64 * pct / 100) as i32;
                if fill_w > 0 {
                    cx.fill(Rect::new(bar_r.x, bar_r.y, fill_w, bar_r.h), INK);
                }
                let pct_r = Rect::new(c.x, bar_r.bottom() + t.mm(2.0), c.w, t.mm(6.0));
                cx.line(
                    &format!("{pct}% ({} / {} KB)", prog.bytes / 1024, prog.total.div_ceil(1024)),
                    t.small.gray(INK2),
                    pct_r,
                    HAlign::Center,
                );
            } else {
                let div_y = phase_r.bottom() + t.mm(3.0);
                cx.hline(div_y, c.x, c.right(), t.hairline, LINE);
                let note_r = Rect::new(c.x, div_y + t.mm(3.0), c.w, t.mm(10.0));
                cx.text.draw_lines(
                    cx.canvas,
                    "IRCHighway #ebooks transfers can take 20–45 seconds while bots queue and send.",
                    t.small.gray(INK2),
                    note_r,
                    HAlign::Center,
                    2,
                );
            }
            self.cancel_btn.draw(cx);
        }
    }

    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.job_sheet.is_some() {
            if self.cancel_btn.on_gesture(&g)
                && let Some(ctrl) = &self.job_ctrl
            {
                ctrl.cancel();
                self.cancel_btn.enabled = false;
                cx.toast("Cancelling IRC operation…", None);
            }
            return Action::None;
        }
        if self.page.top.on_gesture(&g) {
            return if self.pop_view(cx.theme) { Action::None } else { Action::Pop };
        }
        if self.prompt.is_some() && self.field.on_gesture(&g) {
            self.keyboard.visible = true;
            return Action::None;
        }
        if self.keyboard.visible {
            if let Some(input) = self.keyboard.on_gesture(&g, cx.theme) {
                self.on_text_input(&input, cx);
            }
            return Action::None;
        }
        if let Some(ListEvent::Tapped(i)) = self.page.on_gesture(&g, cx)
            && let Some(item) = self.items.get(i).cloned()
        {
            return self.run_item(item, cx);
        }
        Action::None
    }

    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if !self.keyboard.visible {
            return false;
        }
        cx.redraw();
        if matches!(input, TextInput::Submit) {
            self.submit_prompt(cx);
        } else if matches!(input, TextInput::Dismiss) {
            self.prompt = None;
            self.keyboard.visible = false;
            self.field.focused = false;
            self.rebuild(cx.theme);
        } else {
            self.field.edit(input);
        }
        true
    }

    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        if self.job_sheet.is_none() && !self.keyboard.visible {
            self.page.on_key(key, cx);
        }
        Action::None
    }

    fn on_background(&mut self, cx: &mut EventCx) {
        let Some(done) = self.job.as_ref().and_then(Job::take) else {
            if let Some(ctrl) = &self.job_ctrl {
                let prog = ctrl.snapshot();
                let pct =
                    if prog.total > 0 { ((prog.bytes.saturating_mul(10) / prog.total.max(1)).min(10)) * 10 } else { 0 };
                if prog.phase != self.last_drawn_phase || pct != self.last_drawn_pct {
                    self.last_drawn_phase = prog.phase;
                    self.last_drawn_pct = pct;
                    cx.redraw();
                }
            }
            return;
        };
        self.job = None;
        self.job_ctrl = None;
        self.job_sheet = None;
        self.last_drawn_phase.clear();
        self.last_drawn_pct = 0;
        let t = cx.theme;

        let is_tls_err = |msg: &str| {
            let lower = msg.to_ascii_lowercase();
            lower.contains("tls") || lower.contains("certificate") || lower.contains("pin")
        };

        match done {
            Done::Check(Ok(res)) => {
                cx.toast(
                    format!("IRC OK: {} as {} ({})", res.server, res.nickname, res.tls_mode.label()),
                    Some(Icon::Check),
                );
            }
            Done::Check(Err(e)) => {
                let msg = failed(&e);
                cx.toast(format!("IRC failed: {msg}"), None);
                if *self.view() != View::ConnectionSetup {
                    self.push_view(View::ConnectionSetup, t);
                }
            }
            Done::Probe(Ok(obs)) => {
                self.push_view(View::KeyInspectConfirm(obs), t);
            }
            Done::Probe(Err(e)) => {
                cx.toast(format!("Certificate inspection failed: {}", failed(&e)), None);
            }
            Done::Approve(Ok(cfg)) => {
                self.cfg = cfg;
                cx.toast("Key remembered. Select Test connection.", Some(Icon::Check));
                self.pop_view(t);
            }
            Done::Approve(Err(e)) => {
                cx.toast(format!("Key not approved: {}", failed(&e)), None);
            }
            Done::Search(Ok(cat)) => {
                self.last_query = cat.query.clone();
                self.catalog = Some(cat);
                self.providers = bookbasket::provider_state(&self.store, &self.cfg);
                if *self.view() == View::SearchResults {
                    self.page.list.page = 0;
                    self.rebuild(t);
                } else {
                    self.push_view(View::SearchResults, t);
                }
            }
            Done::Search(Err(e)) => {
                let msg = failed(&e);
                cx.toast(format!("Search failed: {msg}"), None);
                if is_tls_err(&msg) && *self.view() != View::ConnectionSetup {
                    self.push_view(View::ConnectionSetup, t);
                }
            }
            Done::Providers(Ok(state)) => {
                self.providers = state;
                cx.toast(format!("Found {} providers in #ebooks", self.providers.providers.len()), Some(Icon::Check));
                self.rebuild(t);
            }
            Done::Providers(Err(e)) => {
                let msg = failed(&e);
                cx.toast(format!("Provider refresh failed: {msg}"), None);
                if is_tls_err(&msg) && *self.view() != View::ConnectionSetup {
                    self.push_view(View::ConnectionSetup, t);
                }
            }
            Done::DownloadOne(book, Ok(res)) => {
                self.history = bookbasket::read_history(&self.store);
                self.downloads = bookbasket::list_downloaded(&self.store, &self.cfg);
                let verb = if res.existing { "Already saved" } else { "Saved" };
                cx.toast(format!("{verb}: {} (in Books)", book.title), Some(Icon::Check));
                self.rebuild(t);
            }
            Done::DownloadOne(_book, Err(e)) => {
                self.history = bookbasket::read_history(&self.store);
                let msg = failed(&e);
                cx.toast(format!("Download failed: {msg}"), None);
                if is_tls_err(&msg) && *self.view() != View::ConnectionSetup {
                    self.push_view(View::ConnectionSetup, t);
                }
            }
            Done::QueueStep { result, mut remaining, mut completed, mut existing, total } => {
                self.history = bookbasket::read_history(&self.store);
                match result {
                    Ok(res) => {
                        completed += 1;
                        if res.existing {
                            existing += 1;
                        }
                        if let Some(next) = (!remaining.is_empty()).then(|| remaining.remove(0)) {
                            self.start_queue_step(next, remaining, completed, existing, total, t);
                        } else {
                            let summary = format!("{completed} of {total} saved ({existing} already present)");
                            self.last_report = Some(summary.clone());
                            cx.toast(summary, Some(Icon::Check));
                            self.rebuild(t);
                        }
                    }
                    Err(e) => {
                        let summary = format!(
                            "{completed} of {total} saved ({existing} already present) · Stopped: {}",
                            failed(&e)
                        );
                        self.last_report = Some(summary.clone());
                        cx.toast(summary, None);
                        self.rebuild(t);
                    }
                }
            }
        }
        cx.redraw();
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }
}
