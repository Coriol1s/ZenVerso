//! ZenOS's Home and tab bar on top of `Books`: a stack of widgets (order,
//! size and choice from `zen::Config`), and the bar under Home, Library and
//! Search. The featured book and the strip reuse Continue reading's card and
//! Recent books' grid; the other widgets are drawn here. The statistics, the
//! quote and the random book are read on a thread each time Home comes up.
use super::home::HOME_RECENT_LABELS_MM;
use super::*;
use crate::library::groups::ReadingStatus;
use crate::screens::top_drawer::Go;
use crate::screens::zen::{Job, highlights, setup};
use crate::stats::aggregate::{Goal, History, Measure, Span};
use crate::ui::gesture::Direction;
use crate::ui::theme::INK3;
use crate::zen::{Active, Config, Placed, Slot, Source, Stat, Tab, Widget};
use std::time::{Duration, Instant};

/// The most books in Home's strip.
const STRIP: usize = 8;
/// The status line over Home.
const STATUS_MM: f32 = 5.0;
const BAR_MM: f32 = 15.6;
const GAP_MM: f32 = 3.0;
/// The strip's heading over its covers.
const STRIP_HEAD_MM: f32 = 6.5;

#[derive(Clone, Debug, Default)]
struct Facts {
    today_mins: u64,
    today_pages: u64,
    week_mins: u64,
    week_pages: u64,
    streak: u32,
    /// Today's progress and target, in the goal's measure.
    goal: Option<(u64, u64, Measure)>,
    /// The longer goals: what for, how much is done, and the target.
    goals: Vec<(&'static str, u64, u64)>,
    /// Today's first; swiping goes on through the rest.
    quotes: Vec<Quote>,
    /// The featured book where it isn't the one last read, and its
    /// description.
    featured: Option<Book>,
    description: String,
    /// The strip's books, one list for each of its sources but Recent.
    strips: Vec<Vec<Book>>,
    /// `config.look.wallpaper` made for the screen.
    wallpaper: Option<Vec<u8>>,
    random: Option<Book>,
}
impl Facts {
    fn read(store: &Store, config: &Config, screen: Rect) -> Self {
        let history = History::load(&store.root(), crate::stats::Day::today());
        let goal = Goal::from_settings(&store.settings());
        let today = history.totals_on(history.today());
        let week = history.summary(history.period(Span::Week)).totals;
        let started = store.book_state_ids().unwrap_or_default();
        let index = store.library();
        let good = |b: &&Book| b.available && !crate::zen::is_hidden(&b.path) && b.error.is_none() && !b.drm_protected;
        let unread: Vec<&Book> = index.books.iter().filter(good).filter(|b| !started.contains(&b.id)).collect();
        let shelves = crate::zen::collections::Shelves::load(store);
        let of = |source: &Source| -> Vec<Book> {
            let mut books: Vec<&Book> = match source {
                Source::Recent => Vec::new(),
                Source::Status(key) if key == ReadingStatus::Unread.key() => unread.clone(),
                Source::Status(key) => {
                    let is = |b: &&Book| started.contains(&b.id) && ReadingStatus::of(&store.book(&b.id)).key() == key;
                    index.books.iter().filter(good).filter(is).collect()
                }
                Source::Collection(name) => {
                    let list =
                        shelves.0.iter().find(|c| c.name == *name).map(|c| c.books.as_slice()).unwrap_or_default();
                    let mut books: Vec<&Book> =
                        list.iter().filter_map(|p| index.books.iter().find(|b| b.path == *p)).filter(good).collect();
                    if name == crate::zen::collections::TO_READ && config.new_to_read {
                        books.extend(unread.iter().filter(|b| !list.contains(&b.path)));
                    }
                    return books.into_iter().take(STRIP).cloned().collect();
                }
                Source::Folder(path) => index.books.iter().filter(good).filter(|b| b.path.starts_with(path)).collect(),
                Source::Genre(key) => {
                    let has =
                        |b: &&Book| b.metadata.subjects.iter().any(|s| crate::library::search::fold(s).contains(key));
                    index.books.iter().filter(good).filter(has).collect()
                }
            };
            books.sort_by_key(|b| std::cmp::Reverse(b.stamp.modified_secs));
            books.into_iter().take(STRIP).cloned().collect()
        };
        let strips = config.strip.iter().map(of).collect();
        let featured = of(&config.featured).into_iter().next();
        let summary = |span| history.summary(history.period(span));
        let (month, year) = (summary(Span::Month), summary(Span::Year));
        let g = config.goals;
        let goals = [
            ("Pages this week", week.pages, g.week_pages),
            ("Minutes this week", week.secs / 60, g.week_mins),
            ("Pages this month", month.totals.pages, g.month_pages),
            ("Minutes this month", month.totals.secs / 60, g.month_mins),
            ("Books this month", u64::from(month.books_finished), g.month_books),
            ("Pages this year", year.totals.pages, g.year_pages),
            ("Minutes this year", year.totals.secs / 60, g.year_mins),
            ("Books this year", u64::from(year.books_finished), g.year_books),
        ];
        let goals =
            goals.into_iter().filter(|(.., target)| *target > 0).map(|(l, d, t)| (l, d, u64::from(t))).collect();
        let shown = featured.clone().or_else(|| store.home_summary()?.resume().map(|e| e.book.clone()));
        let description = shown
            .filter(|_| config.featured_text)
            .and_then(|b| library::read_synopsis(&b.path).ok().flatten())
            .map(|text| plain(&text))
            .unwrap_or_default();
        let look = &config.look;
        let size = (screen.w as u32, screen.h as u32);
        let wallpaper =
            (look.wallpaper > 0).then(|| crate::zen::look::wallpaper(&store.root(), size, look.wallpaper)).flatten();
        // A new pick each time Home comes up; nothing needs it to be fair.
        let pick = |n: usize| (crate::update::unix_now().wrapping_mul(2_654_435_761) >> 7) as usize % n.max(1);
        Self {
            today_mins: today.secs / 60,
            today_pages: today.pages,
            week_mins: week.secs / 60,
            week_pages: week.pages,
            streak: history.streaks(goal).current,
            goal: (goal.target > 0).then(|| (goal.measure.amount(&today), goal.target, goal.measure)),
            goals,
            quotes: quotes(store, config, crate::update::unix_now() / 86_400),
            random: unread.get(pick(unread.len())).map(|b| (*b).clone()),
            featured,
            description,
            strips,
            wallpaper,
        }
    }
}

/// Folder pictures by folder and size; None where a folder has none.
type FolderCovers = HashMap<(PathBuf, i32, i32), Option<Vec<u8>>>;

pub(super) struct ZenHome {
    config: Config,
    facts: Facts,
    job: Option<Job<Facts>>,
    /// Home came up since the facts were read.
    stale: bool,
    widgets: Vec<(Widget, Rect)>,
    pressed: Option<Widget>,
    bar: Rect,
    tabs: Vec<(Tab, Rect)>,
    down: Option<Tab>,
    /// A screen to open once the menu that asked for it is gone.
    push: Option<Box<dyn Screen>>,
    /// The view to start on, until it was opened.
    start: bool,
    /// Which of the strip's sources and which quote show.
    strip: usize,
    quote: usize,
    strip_tabs: Vec<(usize, Rect)>,
    folder_covers: std::cell::RefCell<FolderCovers>,
    /// A tap waiting to become a double tap.
    tapped: Option<(String, Instant)>,
    favorites: HashSet<PathBuf>,
    minute: u64,
    /// When the clock's minute is over. A fixed moment: one worked out anew
    /// each time would always be a little ahead of the tick.
    minute_ends: Instant,
    kindle_entries: Vec<crate::zen::kindle_lib::KindleEntry>,
    kindle_loaded: bool,
    kindle_error: Option<String>,
    kindle_scan: Option<Job<anyhow::Result<Vec<crate::zen::kindle_lib::KindleEntry>>>>,
    kindle_prep: Option<(crate::zen::kindle_lib::KindleEntry, Job<KindleImportOutcome>)>,
}
type KindleImportOutcome = anyhow::Result<(PathBuf, Option<Book>)>;
impl ZenHome {
    pub fn new(store: &Store, waker: &crate::platform::Waker) -> Self {
        crate::zen::menu::learn(store, waker.clone(), Duration::from_secs(20));
        let mut this = Self {
            config: Config::load(store),
            facts: Facts::default(),
            job: None,
            stale: true,
            widgets: Vec::new(),
            pressed: None,
            bar: Rect::default(),
            tabs: Vec::new(),
            down: None,
            push: None,
            start: true,
            strip: 0,
            quote: 0,
            strip_tabs: Vec::new(),
            folder_covers: Default::default(),
            tapped: None,
            favorites: HashSet::new(),
            minute: crate::update::unix_now() / 60,
            minute_ends: next_minute(),
            kindle_entries: Vec::new(),
            kindle_loaded: false,
            kindle_error: None,
            kindle_scan: None,
            kindle_prep: None,
        };
        this.read_favorites(store);
        this
    }
    pub fn read_favorites(&mut self, store: &Store) {
        use crate::zen::collections::{FAVORITES, Shelves};
        let all = Shelves::load(store).0.into_iter().filter(|c| c.name == FAVORITES);
        self.favorites = all.flat_map(|c| c.books).collect();
    }
    pub fn view_per_tab(&self) -> bool {
        self.config.view_per_tab
    }
    pub fn new_to_read(&self) -> bool {
        self.config.new_to_read
    }
    pub fn look(&self) -> &crate::zen::Look {
        &self.config.look
    }
    /// The strip has tabs of its own over it, or books other than recent ones.
    pub fn strip_titled(&self) -> bool {
        self.config.strip.len() > 1 || self.config.strip[0] != Source::Recent
    }
    pub fn dims_finished(&self) -> bool {
        self.config.look.dim_finished
    }
    pub fn updated_new(&self) -> bool {
        self.config.updated_new
    }
    pub fn series_folders(&self) -> bool {
        self.config.series_folders
    }
    fn shows(&self, widget: Widget) -> bool {
        self.widgets.iter().any(|(w, _)| *w == widget)
    }
    fn has(&self, widget: Widget) -> bool {
        self.config.home.iter().any(|p| p.widget == widget)
    }
    pub(super) fn kindle_busy(&self) -> bool {
        self.kindle_scan.is_some() || self.kindle_prep.is_some()
    }
}

fn next_minute() -> Instant {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    Instant::now() + Duration::from_millis(60_050 - now.as_millis() as u64 % 60_000)
}

fn sans(t: &Theme, mm: f32, weight: Weight) -> TextStyle {
    TextStyle::new((mm * t.dpi / 25.4).round(), weight, Family::Sans)
}
/// ZenOS's rounded cover: the corners cleared, and an outline round it.
fn round_corners(cx: &mut DrawCx, r: Rect) {
    let radius = cx.theme.mm(1.3);
    // Wide strokes just outside the rounded edge cover the square corners.
    let out = radius / 2 + 1;
    cx.canvas.stroke_rounded_rect(r.inset(-out), (radius + out) as f32, out as f32, PAPER);
    cx.canvas.stroke_rounded_rect(r, radius as f32, cx.theme.hairline as f32, INK);
}

/// The bar's height, kept clear by Home, Library and Search.
pub(super) fn bar_height(t: &Theme) -> i32 {
    if cfg!(test) { 0 } else { t.mm(BAR_MM) }
}

fn mins(n: u64) -> String {
    if n < 60 { format!("{n}m") } else { format!("{}h {}m", n / 60, n % 60) }
}

/// A description without its markup.
fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => (inside, text) = (true, text + " "),
            '>' => inside = false,
            c if !inside => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("&nbsp;", " ").replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A line for Home, and who said it.
#[derive(Clone, Debug)]
struct Quote {
    text: String,
    from: String,
}
/// Quotes from the chosen sources: the day's own first, then others.
fn quotes(store: &Store, config: &Config, day: u64) -> Vec<Quote> {
    let line = |text: &str, from: &str| Quote { text: text.trim().into(), from: from.trim().into() };
    let mut all = Vec::new();
    if config.quote_own {
        all.extend(crate::zen::import::own_quotes(store).iter().map(|(text, from)| line(text, from)));
    }
    if config.quote_highlights {
        all.extend(highlights::all(store).into_iter().map(|h| Quote {
            text: h.text.split_whitespace().collect::<Vec<_>>().join(" "),
            from: h.book.as_ref().map(|b| b.metadata.title.clone()).unwrap_or_default(),
        }));
    }
    if config.quote_bundled || all.is_empty() {
        let bundled = include_str!("../../../../../assets/quotes.tsv");
        all.extend(bundled.lines().filter_map(|l| l.split_once('\t')).map(|(text, from)| line(text, from)));
    }
    let mut chosen = Vec::new();
    while chosen.len() < 60 && !all.is_empty() {
        let at = (day.wrapping_add(chosen.len() as u64).wrapping_mul(2_654_435_761) >> 7) as usize % all.len();
        chosen.push(all.swap_remove(at));
    }
    chosen
}

impl Books {
    /// Home as a stack of the chosen widgets. Those with nothing to show are
    /// left out; if the rest don't fit, the last ones go.
    pub(super) fn refresh_zen_home(&mut self, t: &Theme) {
        let margin = t.mm(2.8);
        let width = self.screen.w - 2 * margin;
        self.folders.clear();
        self.shared_names.clear();
        self.tiles.clear();
        let view = &mut self.home_view;
        let own = self.zen.as_ref().and_then(|z| z.facts.featured.as_ref()).map(|b| b.id.clone());
        view.continue_id = own.or_else(|| self.home.resume().map(|e| e.book.id.clone()));
        view.continue_rect = Rect::default();
        view.continue_cover = Rect::default();
        view.continue_stacked = false;
        view.divider_y = None;
        view.library_card = Rect::default();
        view.stats_card = Rect::default();
        view.notice_rect = Rect::default();
        self.header = Rect::default();
        self.books = ShownBooks::Home(Vec::new());
        self.grid = Grid::new(0, 1, 1);

        let bottom = self.screen.bottom() - bar_height(t) - t.mm(2.0);
        let status = self.zen.as_ref().is_some_and(|z| z.config.look.status);
        let top = t.mm(if status { 2.0 + STATUS_MM } else { 5.7 });
        let mut area = Rect::new(margin, top, width, bottom - top);
        if self.crash_notice.is_some() {
            let h = t.mm(8.2);
            self.home_view.notice_rect = Rect::new(margin, bottom - h, width, h);
            area.h -= h + t.mm(2.0);
        }
        self.home_view.prompt = area;
        let button_w = width.min(t.mm(70.0));
        let button = Rect::new(self.screen.w / 2 - button_w / 2, area.center().y, button_w, t.button_h);
        self.home_view.transfer.place(button, t);
        self.home_view.folders.place(Rect { y: button.bottom() + t.mm(2.0), ..button }, t);

        let at = self.zen.as_ref().map_or(0, |z| z.strip.min(z.config.strip.len() - 1));
        let strip = match self.zen.as_ref().map(|z| (&z.config.strip[at], z.facts.strips.get(at))) {
            Some((source, Some(books))) if *source != Source::Recent => books.clone(),
            _ => self.home_grid_books(STRIP, STRIP),
        };
        let Some(zen) = &mut self.zen else { return };
        let facts = &zen.facts;
        let shown = |p: &Placed| match p.widget {
            Widget::Featured => self.home_view.continue_id.is_some(),
            Widget::Strip => !strip.is_empty() || zen.config.strip.len() > 1,
            Widget::Quote => !facts.quotes.is_empty(),
            Widget::Random => facts.random.is_some(),
            Widget::Goal => facts.goal.is_some() || !facts.goals.is_empty(),
            Widget::Clock | Widget::Stats => true,
        };
        let gap = t.mm(GAP_MM);
        let mut stack: Vec<(Widget, i32)> =
            zen.config.home.iter().filter(|p| shown(p)).map(|p| (p.widget, t.mm(p.widget.height_mm(p.size)))).collect();
        // Each goal takes a line of its own.
        let lines = i32::from(facts.goal.is_some()) + facts.goals.len() as i32;
        for (_, h) in stack.iter_mut().filter(|(w, _)| *w == Widget::Goal) {
            *h *= lines.max(1);
        }
        let total = |s: &[(Widget, i32)]| s.iter().map(|(_, h)| h + gap).sum::<i32>() - gap;
        while stack.len() > 1 && total(&stack) > area.h {
            stack.pop();
        }
        // Room left over goes to the quote, or else to the pictures, up to a
        // third more each.
        let spare = (area.h - total(&stack)).max(0);
        if let Some((_, h)) = stack.iter_mut().find(|(w, _)| *w == Widget::Quote) {
            *h += spare;
        } else {
            let pictures = |w: Widget| matches!(w, Widget::Featured | Widget::Strip | Widget::Random);
            let sharing = stack.iter().filter(|(w, _)| pictures(*w)).count().max(1) as i32;
            for (_, h) in stack.iter_mut().filter(|(w, _)| pictures(*w)) {
                *h += (spare / sharing).min(*h / 3);
            }
        }
        let mut y = area.y;
        zen.widgets.clear();
        zen.strip_tabs.clear();
        for (widget, h) in stack {
            let r = Rect::new(area.x, y, area.w, h.min(area.bottom() - y));
            zen.widgets.push((widget, r));
            y += h + gap;
            match widget {
                Widget::Featured => {
                    self.home_view.continue_rect = r;
                    self.home_view.continue_cover = Rect { w: r.h * 2 / 3, ..r };
                }
                Widget::Strip => {
                    let head = t.mm(STRIP_HEAD_MM);
                    self.header = Rect { h: t.mm(4.5), ..r };
                    let n = zen.config.strip.len() as i32;
                    if n > 1 {
                        let w = r.w / n;
                        let tab = |i| Rect::new(r.x + w * i, r.y, w, head);
                        zen.strip_tabs = (0..n).map(|i| (i as usize, tab(i))).collect();
                    }
                    let grid = Rect { y: r.y + head, h: r.h - head, ..r };
                    let gap_x = t.mm(3.0);
                    let cover_w = (grid.h - t.mm(HOME_RECENT_LABELS_MM)).max(1) * 2 / 3;
                    let cols = ((grid.w + gap_x) / (cover_w + gap_x)).clamp(2, 8) as usize;
                    self.books = ShownBooks::Home(strip.iter().take(cols).cloned().collect());
                    self.grid = Grid::new(self.books.len(), cols, 1);
                    self.grid.place(grid, gap_x, 0);
                }
                _ => {}
            }
        }
        if zen.stale && zen.job.is_none() {
            zen.stale = false;
            let store = self.store.clone();
            let config = zen.config.clone();
            let screen = self.screen;
            zen.job = Some(Job::start(&self.worker.waker(), move || Facts::read(&store, &config, screen)));
        }
        self.prioritize();
    }

    /// The bar's tabs, laid out over the full width.
    pub(super) fn place_tabs(&mut self, t: &Theme) {
        let h = bar_height(t);
        let Some(zen) = &mut self.zen else { return };
        zen.bar = Rect::new(self.screen.x, self.screen.bottom() - h, self.screen.w, h);
        let n = zen.config.tabs.len().max(1) as i32;
        let bar = zen.bar;
        // Even gaps between the tabs and to both edges, as in ZenOS.
        let w = bar.w / (n + 1);
        zen.tabs = (1..=n)
            .zip(&zen.config.tabs)
            .map(|(i, tab)| (*tab, Rect::new(bar.x + bar.w * i / (n + 1) - w / 2, bar.y, w, bar.h)))
            .collect();
    }

    /// The status tabs, and the group each opens.
    const STATUS: [(Tab, ReadingStatus); 4] = [
        (Tab::Unread, ReadingStatus::Unread),
        (Tab::Reading, ReadingStatus::Reading),
        (Tab::Finished, ReadingStatus::Finished),
        (Tab::OnHold, ReadingStatus::DidNotFinish),
    ];
    fn current_tab(&self) -> Option<Tab> {
        if self.search.is_some() {
            return Some(Tab::Search);
        }
        if self.is_home() {
            return Some(Tab::Home);
        }
        Some(match self.navigation.browse {
            Browse::Folders => Tab::Library,
            Browse::Books => Tab::Books,
            Browse::Authors => Tab::Authors,
            Browse::Series => Tab::Series,
            Browse::Genres => Tab::Genres,
            Browse::Status => {
                let key = self.navigation.group.as_deref();
                let own = Self::STATUS.iter().find(|(_, s)| Some(s.key()) == key).map(|(tab, _)| *tab);
                own.filter(|t| self.zen.as_ref().is_some_and(|z| z.config.tabs.contains(t))).unwrap_or(Tab::Status)
            }
            Browse::Languages => Tab::Languages,
            Browse::History => Tab::History,
            Browse::Kindle => Tab::KindleLibrary,
            Browse::Collections => {
                if self.navigation.group.as_deref() == Some(crate::zen::collections::FAVORITES) {
                    Tab::Favorites
                } else if self.navigation.group.as_deref() == Some(crate::zen::collections::TO_READ) {
                    Tab::ToRead
                } else {
                    Tab::Collections
                }
            }
        })
    }

    pub(super) fn draw_tabs(&self, cx: &mut DrawCx) {
        let Some(zen) = &self.zen else { return };
        let t = cx.theme;
        let current = self.current_tab();
        let look = &zen.config.look;
        if zen.facts.wallpaper.is_none() {
            cx.fill(zen.bar, PAPER);
        }
        if look.bar_border {
            cx.hline(zen.bar.y, zen.bar.x, zen.bar.right(), t.hairline, INK2);
        }
        for (tab, r) in &zen.tabs {
            let on = current == Some(*tab);
            let labels = zen.config.tab_labels || !look.bar_icons;
            let label_h = if labels { t.mm(5.0) } else { 0 };
            let size = if look.bar_icons { 3.6 + 0.8 * f32::from(look.bar_icon_size) } else { 0.0 };
            let icon = Rect { y: r.y + t.mm(1.2), h: t.mm(size + 0.2), ..*r };
            let ink = if on && look.active == Active::Filled { PAPER } else { INK };
            let around = Rect { h: icon.h + label_h + t.mm(2.0), y: r.y + t.mm(0.4), ..*r }.inset_xy(t.mm(0.8), 0);
            match look.active {
                Active::Filled if on => cx.canvas.fill_rounded_rect(around, t.radius_sheet, INK_FILL),
                Active::Outlined if on => cx.canvas.stroke_rounded_rect(around, t.radius_sheet, t.border as f32, INK),
                _ => {}
            }
            if zen.down == Some(*tab) {
                cx.canvas.stroke_rounded_rect(r.inset(t.mm(0.6)), t.radius, t.border as f32, INK);
                cx.hint(*r, RefreshMode::Fast);
            }
            if look.bar_icons {
                cx.icon(zen.config.tab_icon(*tab), icon, t.mm(size), ink);
            }
            let mut w = t.mm(6.0);
            if labels {
                let style = sans(t, 3.45, Weight::Regular).gray(ink);
                let text = Rect::new(r.x + 2, icon.bottom() + t.mm(0.4), r.w - 4, label_h);
                let label = zen.config.tab_label(*tab);
                let style = crate::ui::widgets::button::shrink_to(cx.text, &label, style, text.w, 0.7);
                w = cx.text.width(&label, style).ceil() as i32;
                cx.line(&label, style, text, HAlign::Center);
            }
            if on && look.active == Active::Underline {
                let y = icon.bottom() + label_h + t.mm(0.8);
                cx.fill(Rect::new(r.center().x - w / 2, y, w, t.mm(0.4).max(2)), INK);
            }
        }
    }

    /// The wallpaper, under everything Home and Library draw.
    pub(super) fn draw_wallpaper(&self, cx: &mut DrawCx) {
        let picture = self.zen.as_ref().and_then(|z| z.facts.wallpaper.as_ref());
        if let Some(picture) = picture.filter(|p| p.len() == (self.screen.w * self.screen.h) as usize) {
            cx.canvas.blit_gray(self.screen, picture, self.screen.w as usize);
        }
    }
    /// The status line over Home.
    fn draw_status(&self, cx: &mut DrawCx) {
        let Some(zen) = self.zen.as_ref().filter(|z| z.config.look.status) else { return };
        let t = cx.theme;
        let line = Rect::new(t.mm(2.8), t.mm(0.8), self.screen.w - t.mm(5.6), t.mm(STATUS_MM - 1.0));
        for (slot, align) in zen.config.look.slots.iter().zip([HAlign::Left, HAlign::Center, HAlign::Right]) {
            let Some(slot) = slot else { continue };
            let (time, date) = crate::zen::clock(zen.minute * 60, zen.config.clock_24h);
            let text = match slot {
                Slot::Time => time,
                Slot::Date => date,
                Slot::Battery => cx.battery.map_or_else(String::new, |b| {
                    format!("{}%{}", b.percent, if b.charging { " charging" } else { "" })
                }),
                Slot::Wifi => {
                    if self.store.wifi().status().enabled() == Some(true) { "Wi-Fi" } else { "No Wi-Fi" }.into()
                }
                Slot::Disk => free_space(&self.store.root()),
                Slot::Memory => free_memory(),
                Slot::Incognito => if crate::zen::incognito() { "Incognito" } else { "" }.into(),
                Slot::Text => zen.config.look.status_text.clone(),
            };
            cx.line(&text, sans(t, 3.3, Weight::Regular), line, align);
        }
    }
    /// A picture kept for a folder: `cover.jpg` in it, or one with its name
    /// in the data folder's `folder-covers`.
    pub(super) fn draw_folder_cover(&self, cx: &mut DrawCx, folder: &std::path::Path, r: Rect) -> bool {
        let Some(zen) = &self.zen else { return false };
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut kept = zen.folder_covers.borrow_mut();
        let picture = kept.entry((folder.to_owned(), r.w, r.h)).or_insert_with(|| {
            let own = self.store.root().join("folder-covers");
            let names = [
                folder.join("cover.jpg"),
                folder.join("cover.jpeg"),
                folder.join("cover.png"),
                own.join(format!("{name}.jpg")),
                own.join(format!("{name}.png")),
            ];
            crate::zen::look::picture(names.iter().find(|p| p.is_file())?, (r.w as u32, r.h as u32))
        });
        let Some(picture) = picture else { return false };
        cx.canvas.blit_gray_picture(r, picture, r.w as usize);
        cx.canvas.stroke_rounded_rect(r, 0.0, cx.theme.hairline as f32, INK);
        cx.hint(r, RefreshMode::Ui);
        true
    }
    /// What a tap on a book does: with `double_tap` the first opens nothing,
    /// or the book's menu. True when the tap is spent.
    pub(super) fn first_tap(&mut self, id: &str, at: Point, cx: &mut EventCx) -> bool {
        let Some(zen) = self.zen.as_mut().filter(|z| z.config.double_tap) else { return false };
        let second =
            zen.tapped.take().is_some_and(|(was, when)| was == id && cx.now < when + Duration::from_millis(900));
        if second {
            return false;
        }
        let menu = zen.config.tap_menu;
        zen.tapped = Some((id.to_owned(), cx.now));
        if menu {
            self.open_menu(id.to_owned(), at, cx.theme);
        }
        cx.redraw();
        true
    }
    /// Keeps only books in the chosen status, once their states are known.
    pub(super) fn filter_status(&mut self, shown: &mut Vec<usize>) {
        let Some(key) = self.zen.as_ref().and_then(|z| z.config.filter.clone()) else { return };
        let Some(groups) = self.status_groups() else { return };
        let wanted: HashSet<usize> =
            groups.status.iter().filter(|g| g.key == key).flat_map(|g| g.books.iter().copied()).collect();
        shown.retain(|i| wanted.contains(i));
    }
    pub(super) fn flattens(&self) -> bool {
        self.zen.as_ref().is_some_and(|z| z.config.flatten)
    }
    /// The place views and sorts are kept for.
    fn look_key(&self, browse: Browse, folder: Option<&std::path::Path>) -> String {
        match folder.filter(|_| browse == Browse::Folders) {
            Some(folder) => folder.display().to_string(),
            None => browse.place_key().into(),
        }
    }
    /// Takes on the look kept for the place about to show.
    pub(super) fn take_look(&mut self) {
        let key = self.look_key(self.navigation.browse, self.navigation.folder.as_deref());
        let Some(zen) = self.zen.as_ref().filter(|z| z.config.view_per_tab) else { return };
        let settings = self.store.settings();
        let view = zen.config.views.get(&key).copied().unwrap_or(settings.library_view);
        let sort = zen.config.sorts.get(&key).copied().unwrap_or(settings.library_sort);
        (self.view, self.sort) = (view, sort);
    }

    /// The featured book as ZenOS shows it: the cover, and beside it the
    /// title, author and series, with the progress along the cover's foot.
    pub(super) fn draw_featured(&mut self, cx: &mut DrawCx) {
        self.draw_status(cx);
        let own = self.zen.as_ref().and_then(|z| z.facts.featured.clone());
        let entry = match &own {
            Some(book) => self.home.books.iter().find(|e| e.book.id == book.id),
            None => self.home.resume(),
        };
        let status = entry.map(|e| e.status.clone()).unwrap_or_default();
        let Some(book) = own.or_else(|| entry.map(|e| e.book.clone())) else { return };
        if self.home_view.continue_rect.is_empty() {
            return;
        }
        let t = cx.theme;
        let (r, cover) = (self.home_view.continue_rect, self.home_view.continue_cover);
        cover_draw::draw_cover_fit(cx, &book, cover, Fit::Cover, &self.store, &mut self.thumbnails);
        round_corners(cx, cover);
        cx.hint(cover, RefreshMode::Ui);
        if self.home_view.continue_press.is_down() {
            cx.canvas.stroke_rounded_rect(cover, t.mm(1.3) as f32, 2.0 * t.border as f32, INK);
            cx.hint(r, RefreshMode::Fast);
        }
        let x = cover.right() + t.mm(2.4);
        let text = Rect::new(x, r.y, r.right() - x, r.h);
        cx.hline(r.y, text.x, text.right(), t.hairline, LINE);
        let foot = t.mm(5.0);
        let title = sans(t, 4.8, Weight::SemiBold);
        let line = title.line_height().ceil() as i32;
        let (_, h) = cx.text.measure(&book.metadata.title, title, Some(text.w as f32));
        let lines = (h / title.line_height()).round().clamp(1.0, 3.0) as i32;
        let mut y = r.y + t.mm(0.6);
        let area = Rect { y, h: lines * line, ..text };
        cx.text.draw_lines(cx.canvas, &book.metadata.title, title, area, HAlign::Left, lines as usize);
        y = area.bottom() + t.mm(0.5);
        let mut under = |cx: &mut DrawCx, words: &str, mm: f32| {
            let h = t.mm(mm * 1.35);
            if !words.is_empty() && y + h <= r.bottom() - foot {
                cx.line(words, sans(t, mm, Weight::Regular), Rect { y, h, ..text }, HAlign::Left);
                y += h + t.mm(0.4);
            }
        };
        under(cx, &book.metadata.authors, 4.5);
        if !book.metadata.series.is_empty() {
            let number = crate::library::series_number(&book.metadata.series_index);
            let number = if number.is_empty() { String::new() } else { format!(" #{number}") };
            under(cx, &format!("{}{number}", book.metadata.series), 3.35);
        }
        let about = self.zen.as_ref().map(|z| z.facts.description.as_str()).unwrap_or_default();
        let style = sans(t, 3.2, Weight::Regular).gray(INK2);
        let room = r.bottom() - foot - y - t.mm(1.0);
        let lines = (room as f32 / style.line_height()) as usize;
        if !about.is_empty() && lines > 0 {
            let area = Rect { y: y + t.mm(0.6), h: room, ..text };
            cx.text.draw_lines(cx.canvas, about, style, area, HAlign::Left, lines);
        }
        let row = Rect { y: r.bottom() - foot, h: foot, ..text };
        let style = sans(t, 3.25, Weight::Regular);
        let percent = format!("{}%", (status.progress + 50) / 100);
        // "12 / 813", or the total alone.
        let digits = |i: &str| i.rsplit(|c: char| !c.is_ascii_digit()).find(|n| !n.is_empty()).map(str::to_owned);
        let pages = status.reading_info.as_ref().and_then(|i| digits(&i.page_total));
        let pages = pages.map(|n| format!("{n} pages")).unwrap_or_default();
        cx.line(&percent, style, row, HAlign::Left);
        cx.line(&pages, style, row, HAlign::Right);
        let gap = t.mm(1.2);
        let from = row.x + cx.text.width(&percent, style).ceil() as i32 + gap;
        let to = row.right() - if pages.is_empty() { 0 } else { cx.text.width(&pages, style).ceil() as i32 + gap };
        let h = t.mm(1.1);
        let bar = Rect::new(from, row.center().y - h / 2, (to - from).max(h), h);
        cx.canvas.fill_rounded_rect(bar, h as f32 / 2.0, 0xcc);
        let w = (i64::from(bar.w) * i64::from(status.progress.min(10_000)) / 10_000) as i32;
        cx.canvas.fill_rounded_rect(Rect { w: w.max(h), ..bar }, h as f32 / 2.0, INK2);
    }

    pub(super) fn draw_widgets(&mut self, cx: &mut DrawCx) {
        let Some(zen) = &self.zen else { return };
        let (t, facts) = (cx.theme, &zen.facts);
        let mut random = None;
        for (widget, r) in &zen.widgets {
            let r = *r;
            if zen.pressed == Some(*widget) {
                cx.canvas.stroke_rounded_rect(r, t.radius, t.border as f32, INK);
                cx.hint(r, RefreshMode::Fast);
            }
            match widget {
                Widget::Clock => {
                    let (time, date) = crate::zen::clock(zen.minute * 60, zen.config.clock_24h);
                    let scale = r.h as f32 / t.mm(19.0) as f32;
                    let big = sans(t, 11.8 * scale, Weight::SemiBold);
                    let h = big.line_height().ceil() as i32;
                    let up = t.mm(1.3 * scale);
                    cx.line(&time, big, Rect { y: r.y - up, h, ..r }, HAlign::Center);
                    let low = t.mm(6.0 * scale);
                    let date_at = Rect { y: r.bottom() - low, h: low, ..r };
                    cx.line(&date, sans(t, 4.55 * scale, Weight::Regular).gray(0x33), date_at, HAlign::Center);
                }
                Widget::Stats => {
                    let shown = &zen.config.stats;
                    let w = r.w / shown.len().max(1) as i32;
                    for (i, stat) in shown.iter().enumerate() {
                        let (value, label) = match stat {
                            Stat::TodayPages => (facts.today_pages.to_string(), "Pages today"),
                            Stat::TodayDuration => (mins(facts.today_mins), "Read today"),
                            Stat::Streak => (facts.streak.to_string(), "Day streak"),
                            Stat::WeekPages => (facts.week_pages.to_string(), "Pages this week"),
                            Stat::WeekDuration => (mins(facts.week_mins), "Time this week"),
                        };
                        let c = Rect::new(r.x + w * i as i32, r.y, w, r.h);
                        if i > 0 {
                            cx.fill(Rect::new(c.x, c.y, t.hairline, r.h - t.mm(0.4)), INK3);
                        }
                        let (upper, lower) = c.split_top(c.h * 58 / 100);
                        let style = sans(t, 5.95, Weight::SemiBold);
                        let flame = if *stat == Stat::Streak { t.mm(4.3) } else { 0 };
                        let gap = if flame > 0 { t.mm(1.2) } else { 0 };
                        let wide = cx.text.width(&value, style).ceil() as i32;
                        let x = upper.x + (upper.w - flame - gap - wide) / 2;
                        if flame > 0 {
                            cx.icon(Icon::ZenFlame, Rect { x, w: flame, ..upper }, t.mm(5.4), INK);
                        }
                        cx.line(&value, style, Rect { x: x + flame + gap, w: wide + 2, ..upper }, HAlign::Left);
                        let style = sans(t, 3.8, Weight::Regular);
                        let style = crate::ui::widgets::button::shrink_to(cx.text, label, style, w - t.mm(1.0), 0.6);
                        cx.line(label, style, lower, HAlign::Center);
                    }
                }
                Widget::Goal => {
                    let mut lines = Vec::new();
                    if let Some((done, target, measure)) = facts.goal {
                        let text = match measure {
                            Measure::Time => format!("{} of {}", mins(done / 60), mins(target)),
                            Measure::Pages => format!("{done} of {target} pages"),
                        };
                        let done = if measure == Measure::Time { done / 60 } else { done };
                        lines.push(("Today", text, done, target));
                    }
                    lines.extend(
                        facts
                            .goals
                            .iter()
                            .map(|(name, done, target)| (*name, format!("{done} of {target}"), *done, *target)),
                    );
                    let h = r.h / lines.len().max(1) as i32;
                    for (i, (name, text, done, target)) in lines.into_iter().enumerate() {
                        let r = Rect { y: r.y + h * i as i32, h, ..r };
                        let (upper, lower) = r.split_top(h * 3 / 5);
                        cx.line(name, t.small.weight(Weight::SemiBold), upper, HAlign::Left);
                        cx.line(&text, t.small.gray(INK2), upper, HAlign::Right);
                        let bar = Rect { h: t.mm(1.2), ..lower };
                        cx.fill(bar, LINE);
                        let w = (i64::from(bar.w) * done.min(target) as i64 / target.max(1) as i64) as i32;
                        cx.fill(Rect { w, ..bar }, INK_FILL);
                    }
                }
                Widget::Quote => {
                    let Some(quote) = facts.quotes.get(zen.quote % facts.quotes.len().max(1)) else { continue };
                    let words = format!("\"{}\"", quote.text);
                    let r = r.inset_xy(t.mm(3.0), 0);
                    let from = if quote.from.is_empty() { String::new() } else { format!("— {}", quote.from) };
                    let from_h = if from.is_empty() { 0 } else { t.mm(4.6) };
                    let room = r.h - from_h;
                    // The largest size that shows all of it.
                    let mut mm = (zen.config.quote_size * 25.4 / 72.0).max(2.6);
                    let (style, h) = loop {
                        let style = sans(t, mm, Weight::Regular);
                        let h = cx.text.measure(&words, style, Some(r.w as f32)).1.ceil() as i32;
                        if h <= room || mm <= 2.6 {
                            break (style, h.min(room));
                        }
                        mm -= 0.2;
                    };
                    let y = r.y + (r.h - h - from_h) / 2;
                    let lines = (h as f32 / style.line_height()).round().max(1.0) as usize;
                    cx.text.draw_lines(cx.canvas, &words, style, Rect { y, h, ..r }, HAlign::Center, lines);
                    let small = sans(t, (mm * 0.88).min(3.6), Weight::Regular);
                    cx.line(&from, small, Rect { y: y + h, h: from_h, ..r }, HAlign::Center);
                }
                Widget::Random => random = facts.random.clone().map(|b| (b, r)),
                Widget::Strip => {
                    for (i, r) in &zen.strip_tabs {
                        let on = *i == zen.strip;
                        let style = t.small.weight(if on { Weight::SemiBold } else { Weight::Regular });
                        let label = zen.config.strip[*i].label();
                        let text = Rect { h: t.mm(4.6), ..*r };
                        cx.line(&label, style.gray(if on { INK } else { INK2 }), text, HAlign::Center);
                        if on {
                            let w = (cx.text.width(&label, style).ceil() as i32).min(r.w);
                            cx.fill(Rect::new(r.center().x - w / 2, text.bottom(), w, t.mm(0.4).max(2)), INK);
                        }
                    }
                }
                Widget::Featured => {}
            }
        }
        if let Some((book, r)) = random {
            let cover = Rect { w: r.h * 2 / 3, ..r };
            cover_draw::draw_cover_fit(cx, &book, cover, Fit::Cover, &self.store, &mut self.thumbnails);
            let x = cover.right() + t.mm(3.5);
            let line = t.mm(5.0);
            let text = Rect::new(x, r.y, r.right() - x, line);
            cx.line("Not started yet", t.caption.gray(INK2), text, HAlign::Left);
            let title = Rect { y: text.bottom(), h: (r.h - 2 * line).max(line), ..text };
            let style = t.body.weight(Weight::SemiBold);
            let lines = (title.h as f32 / style.line_height()).floor().max(1.0) as usize;
            cx.text.draw_lines(cx.canvas, &book.metadata.title, style, title, HAlign::Left, lines);
            cx.line(&book.metadata.authors, t.small.gray(INK2), Rect { y: r.bottom() - line, ..text }, HAlign::Left);
        }
    }

    /// What the pull-down menu asks of Home and Library.
    pub(super) fn zen_go(&mut self, go: Go, cx: &mut EventCx) -> Action {
        match go {
            Go::Home => return self.open_tab(Tab::Home, cx),
            Go::View(tab) => return self.open_tab(tab, cx),
            Go::Search => return self.open_tab(Tab::Search, cx),
            Go::LastBook => {
                if let Some(id) = self.home.resume().map(|e| e.book.id.clone()) {
                    self.open(id, cx);
                } else {
                    cx.toast("No book opened yet", None);
                }
            }
            Go::Recent(i) => {
                if let Some(id) =
                    self.home.recents(crate::screens::top_drawer::RECENT).get(i).map(|e| e.book.id.clone())
                {
                    self.open(id, cx);
                }
            }
            Go::Rescan => {
                self.manual_rescan = Some(self.library.rescan());
                (self.scanning, self.working) = (true, true);
                cx.toast("Looking for books on the whole Kindle…", None);
            }
            _ => {}
        }
        Action::None
    }

    /// Touches on the bar and Home's own widgets; None leaves the touch to
    /// the rest of `normal_gesture`.
    pub(super) fn zen_gesture(&mut self, g: &Gesture, cx: &mut EventCx) -> Option<Action> {
        if self.selection.is_some() || self.carry.is_some() {
            return None;
        }
        let home = self.is_home();
        let zen = self.zen.as_mut()?;
        let p = g.pos();
        if let Gesture::Down(_) = g
            && home
            && let Some((i, _)) = zen.strip_tabs.iter().find(|(_, r)| r.contains(p))
        {
            zen.strip = *i;
            self.refresh(cx.theme);
            cx.redraw();
            return Some(Action::None);
        }
        let zen = self.zen.as_mut()?;
        if let Gesture::Down(_) = g {
            zen.down = zen.tabs.iter().find(|(_, r)| r.contains(p)).map(|(tab, _)| *tab);
            let own = |w: Widget| !matches!(w, Widget::Featured | Widget::Strip);
            zen.pressed = zen.widgets.iter().find(|(w, r)| home && own(*w) && r.contains(p)).map(|(w, _)| *w);
            if zen.down.is_some() || zen.pressed.is_some() {
                cx.redraw();
                return Some(Action::None);
            }
            // Home has no title bar: its buttons are in the menu.
            let bar = home && self.search.is_none() && p.y < cx.theme.top_bar;
            return bar.then_some(Action::None);
        }
        if zen.down.is_none() && zen.pressed.is_none() {
            return None;
        }
        let moved = matches!(g, Gesture::Move(_) | Gesture::Swipe { .. } | Gesture::Cancel(_));
        if !moved && !g.ends_touch() {
            return Some(Action::None);
        }
        let (tab, widget) = (zen.down.take(), zen.pressed.take());
        if let Gesture::Swipe { dir, .. } = g
            && widget == Some(Widget::Quote)
        {
            let n = zen.facts.quotes.len().max(1);
            zen.quote = (zen.quote + if *dir == Direction::Left { 1 } else { n - 1 }) % n;
        }
        cx.redraw();
        if moved {
            return Some(Action::None);
        }
        if let Some(tab) = tab {
            return Some(self.open_tab(tab, cx));
        }
        let facts = &self.zen.as_ref()?.facts;
        let random = facts.random.clone();
        match widget? {
            Widget::Stats | Widget::Goal => return Some(self.open_tab(Tab::Stats, cx)),
            Widget::Quote => {
                if let Some(zen) = &mut self.zen {
                    let n = zen.facts.quotes.len().max(1);
                    zen.quote = (zen.quote + 1) % n;
                    cx.redraw();
                }
            }
            Widget::Random => {
                if let Some(book) = random {
                    self.open(book.id, cx);
                }
            }
            _ => {}
        }
        Some(Action::None)
    }

    /// A shortcut's folder, genre or collection.
    fn open_target(&mut self, target: crate::zen::Target, cx: &mut EventCx) {
        use crate::zen::Target;
        if self.search.is_some() {
            self.toggle_search(cx);
        }
        if self.is_home() {
            self.open_library(cx);
        }
        match target {
            Target::Folder(path) => {
                self.set_browse(Browse::Folders, cx);
                if self.collections.folders.contains_key(&path) {
                    self.navigate(Some(path), cx);
                } else {
                    cx.toast("That folder has no books now", None);
                }
            }
            Target::Genre(key) => {
                self.set_browse(Browse::Genres, cx);
                self.open_group(Some(key), None, cx);
            }
            Target::Collection(name) => {
                self.set_browse(Browse::Collections, cx);
                self.open_group(Some(name), None, cx);
            }
            Target::Plugin(_) | Target::Menu(_) | Target::Action(_) => {}
        }
    }
    fn open_tab(&mut self, tab: Tab, cx: &mut EventCx) -> Action {
        if let Tab::Custom(i) = tab {
            let target = Config::load(&self.store).customs.get(usize::from(i)).map(|c| c.target.clone());
            match target {
                Some(
                    target @ (crate::zen::Target::Folder(_)
                    | crate::zen::Target::Genre(_)
                    | crate::zen::Target::Collection(_)),
                ) => {
                    self.open_target(target, cx);
                    return Action::None;
                }
                Some(_) => return Action::Run(crate::zen::Do::View(tab)),
                None => return Action::None,
            }
        }
        if tab == Tab::ToRead {
            self.open_target(crate::zen::Target::Collection(crate::zen::collections::TO_READ.into()), cx);
            return Action::None;
        }
        if let Some((_, status)) = Self::STATUS.iter().find(|(t, _)| *t == tab) {
            if self.search.is_some() {
                self.toggle_search(cx);
            }
            if self.is_home() {
                self.open_library(cx);
            }
            self.set_browse(Browse::Status, cx);
            self.open_group(Some(status.key().into()), None, cx);
            return Action::None;
        }
        if matches!(tab, Tab::Previous | Tab::Next) {
            if !self.is_home() {
                self.pager.on_swipe(if tab == Tab::Next { Direction::Left } else { Direction::Right });
                self.go_to_page(self.pager.page, cx);
            }
            return Action::None;
        }
        if tab == Tab::Favorites {
            self.open_target(crate::zen::Target::Collection(crate::zen::collections::FAVORITES.into()), cx);
            return Action::None;
        }
        let browse = match tab {
            Tab::Library => Some(Browse::Folders),
            Tab::Books => Some(Browse::Books),
            Tab::Authors => Some(Browse::Authors),
            Tab::Series => Some(Browse::Series),
            Tab::Genres => Some(Browse::Genres),
            Tab::Status => Some(Browse::Status),
            Tab::Languages => Some(Browse::Languages),
            Tab::Collections => Some(Browse::Collections),
            Tab::History => Some(Browse::History),
            Tab::KindleLibrary => Some(Browse::Kindle),
            _ => None,
        };
        if tab == Tab::Search {
            if self.search.is_none() {
                self.toggle_search(cx);
            }
            return Action::None;
        }
        if tab == Tab::Home || browse.is_some() {
            if self.search.is_some() {
                self.toggle_search(cx);
            }
            match browse {
                None => self.open_home(cx),
                Some(browse) => {
                    if self.is_home() {
                        self.open_library(cx);
                    }
                    if self.navigation.browse == browse && !self.is_top_level() {
                        // The tab of the view shown goes back to its top.
                        self.navigation.browse = if browse == Browse::Status { Browse::Books } else { Browse::Status };
                    }
                    self.set_browse(browse, cx);
                }
            }
            return Action::None;
        }
        self.flush_navigation();
        crate::zen::host::set_open(None);
        Action::Run(crate::zen::Do::View(tab))
    }

    pub(super) fn edit_details(&mut self, id: &str, cx: &mut EventCx) {
        let Some(book) = self.full_book(id, true) else { return };
        let (store, waker) = (self.store.clone(), self.worker.waker());
        let screen = crate::screens::zen::details::EditDetails::new(cx.theme, self.screen, store, waker, &book);
        if let Some(zen) = &mut self.zen {
            zen.push = Some(Box::new(screen));
        }
    }
    /// Takes in details saved in the editor.
    pub(super) fn take_details(&mut self, cx: &mut EventCx) {
        let saved = crate::zen::details::take_saved();
        if saved.is_empty() {
            return;
        }
        let changes = saved.into_iter().map(|(path, edit)| library::PathChange::Details(path, edit)).collect();
        let changes = self.library.change_paths(changes);
        self.apply_changes(changes, cx);
    }
    /// Keeps this place's view and sort, where places have their own.
    pub(super) fn keep_view(&mut self) {
        let key = self.look_key(self.navigation.browse, self.navigation.folder.as_deref());
        let (view, sort) = (self.view, self.sort);
        if let Some(zen) = self.zen.as_mut().filter(|z| z.config.view_per_tab) {
            zen.config = Config::update(&self.store, |c| {
                c.views.insert(key.clone(), view);
                c.sorts.insert(key, sort);
            });
        }
    }
    /// Rounded corners and a page count.
    pub(super) fn draw_look(&self, cx: &mut DrawCx, cover: Rect, state: Option<&BookState>) {
        let Some(look) = self.zen.as_ref().map(ZenHome::look) else { return };
        let t = cx.theme;
        if look.round_covers {
            round_corners(cx, cover);
        }
        let digits = |i: &str| i.rsplit(|c: char| !c.is_ascii_digit()).find(|n| !n.is_empty()).map(str::to_owned);
        let pages = state.and_then(|s| s.reading_info.as_ref()).and_then(|i| digits(&i.page_total));
        if let Some(pages) = pages.filter(|_| look.badge_pages) {
            let style = t.caption.weight(Weight::SemiBold);
            let text = format!("{pages} p");
            let w = cx.text.width(&text, style).ceil() as i32 + t.mm(2.0);
            let r = Rect::new(cover.x + t.mm(1.0), cover.bottom() - t.mm(4.6), w.min(cover.w - t.mm(2.0)), t.mm(3.6));
            cx.canvas.fill_rounded_rect(r, r.h as f32 / 2.0, PAPER);
            cx.canvas.stroke_rounded_rect(r, r.h as f32 / 2.0, t.hairline as f32, INK);
            cx.line(&text, style, r, HAlign::Center);
        }
    }
    /// ZenVerso's marks on a cover: a favourite, and a book never opened.
    pub(super) fn draw_marks(&self, cx: &mut DrawCx, book: &Book, cover: Rect, unread: bool) {
        let Some(zen) = &self.zen else { return };
        let t = cx.theme;
        let mut y = cover.y + t.mm(1.0);
        let size = t.mm(4.2);
        if zen.config.badge_favorite && zen.favorites.contains(&book.path) {
            let r = Rect::new(cover.x + t.mm(1.0), y, size, size);
            cx.canvas.fill_circle(r.center().x as f32, r.center().y as f32, size as f32 / 2.0 + t.border as f32, PAPER);
            cx.canvas.fill_circle(r.center().x as f32, r.center().y as f32, size as f32 / 2.0, INK_FILL);
            cx.icon(Icon::BookmarkFilled, r, t.mm(2.5), PAPER);
            y += size + t.mm(1.0);
        }
        if zen.config.badge_new && unread {
            let r = Rect::new(cover.x + t.mm(1.0), y, t.mm(7.5), t.mm(3.6));
            cx.canvas.fill_rounded_rect(r.inset(-t.border), r.h as f32 / 2.0, PAPER);
            cx.canvas.fill_rounded_rect(r, r.h as f32 / 2.0, INK_FILL);
            cx.line("New", t.caption.weight(Weight::SemiBold).gray(PAPER), r, HAlign::Center);
        }
    }

    /// A format only KOReader reads, in its panel.
    pub(super) fn open_external(&mut self, book: &Book, cx: &mut EventCx) -> Action {
        let open = crate::zen::host::OpenBook { path: book.path.clone(), id: book.id.clone(), place: String::new() };
        let request =
            crate::zen::host::Request { title: book.metadata.title.clone(), book: Some(open), ..Default::default() };
        self.flush_navigation();
        let panel =
            crate::screens::zen::panel::Panel::new(cx.theme, self.screen, &self.store, self.worker.waker(), &request);
        Action::Push(Box::new(panel))
    }
    pub(super) fn zen_import_due(&self) -> bool {
        self.reader.is_none()
            && self.zen.as_ref().is_some_and(|z| {
                z.push.is_some() || (z.start && z.config.start != Tab::Home) || !z.config.import_offered
            })
    }
    /// First start with a Verso or ZenOS setup on the device: offers to bring
    /// it over, once.
    pub(super) fn offer_import(&mut self, cx: &mut EventCx) -> Action {
        let Some(zen) = &mut self.zen else { return Action::None };
        if let Some(screen) = zen.push.take() {
            return Action::Push(screen);
        }
        if std::mem::take(&mut zen.start) && zen.config.start != Tab::Home && self.reader.is_none() && self.home_active
        {
            let start = zen.config.start;
            return self.open_tab(start, cx);
        }
        let Some(zen) = &mut self.zen else { return Action::None };
        if zen.config.import_offered {
            return Action::None;
        }
        zen.config = Config::update(&self.store, |c| c.import_offered = true);
        if crate::zen::import::find() == Default::default() {
            return Action::None;
        }
        cx.toast("Bring your current setup over: tap Import my current setup", None);
        Action::Push(Box::new(setup::Setup::new(cx.theme, self.screen, self.store.clone(), self.worker.waker())))
    }

    /// Home is about to show again: its layout and facts may have changed.
    pub(super) fn zen_returned(&mut self, cx: &mut EventCx) {
        let Some(zen) = &mut self.zen else { return };
        zen.stale = true;
        // The time moved on while something else was up, or in sleep.
        zen.minute = crate::update::unix_now() / 60;
        zen.minute_ends = next_minute();
        zen.down = None;
        zen.pressed = None;
        let hidden = std::mem::take(&mut zen.config.hidden_formats);
        zen.config = Config::load(&self.store);
        let changed = hidden != zen.config.hidden_formats;
        zen.strip = zen.strip.min(zen.config.strip.len() - 1);
        zen.folder_covers.borrow_mut().clear();
        if changed {
            self.rebuild_collections();
        }
        self.take_details(cx);
        let Some(zen) = &mut self.zen else { return };
        zen.read_favorites(&self.store);
        self.place_tabs(cx.theme);
        if self.reader.is_none() {
            self.refresh(cx.theme);
            cx.redraw();
        }
    }
    pub(super) fn zen_background(&mut self, cx: &mut EventCx) {
        let mut refresh_home = false;
        let mut refresh_kindle = false;
        let mut imported_done: Option<(crate::zen::kindle_lib::KindleEntry, KindleImportOutcome)> = None;
        if let Some(zen) = &mut self.zen {
            if let Some(facts) = zen.job.as_ref().and_then(Job::take) {
                zen.job = None;
                zen.facts = facts;
                refresh_home = true;
            }
            if let Some(scan) = zen.kindle_scan.as_ref().and_then(Job::take) {
                zen.kindle_scan = None;
                zen.kindle_loaded = true;
                match scan {
                    Ok(entries) => {
                        zen.kindle_entries = entries;
                        zen.kindle_error = None;
                    }
                    Err(e) => {
                        zen.kindle_entries.clear();
                        zen.kindle_error = Some(crate::screens::zen::failed(&e));
                    }
                }
                refresh_kindle = true;
            }
            if let Some(res) = zen.kindle_prep.as_ref().and_then(|(_, job)| job.take()) {
                let (entry, _) = zen.kindle_prep.take().unwrap();
                imported_done = Some((entry, res));
            }
        }
        if refresh_home && self.reader.is_none() && self.is_home() {
            self.refresh(cx.theme);
            cx.redraw();
        }
        if refresh_kindle && self.reader.is_none() && self.navigation.browse == Browse::Kindle {
            if let Some(err) = self.zen.as_ref().and_then(|z| z.kindle_error.clone()) {
                cx.toast(format!("Kindle Library: {err}"), None);
            }
            self.refresh(cx.theme);
            cx.redraw();
        }
        if let Some((entry, res)) = imported_done {
            match res {
                Ok((path, book)) => {
                    self.library.rescan();
                    (self.scanning, self.working) = (true, true);
                    cx.toast(format!("{} moved to Books", entry.title), Some(Icon::Check));
                    if let Some(zen) = &mut self.zen
                        && let Some(e) = zen.kindle_entries.iter_mut().find(|e| e.uuid == entry.uuid)
                    {
                        e.cached_imported_path = Some(path.clone());
                    }
                    if let Some(Overlay::KindleImport(sheet)) = &mut self.overlay
                        && sheet.entry.uuid == entry.uuid
                    {
                        sheet.set_imported(path, book, cx.theme);
                    }
                    if self.reader.is_none() && self.navigation.browse == Browse::Kindle {
                        self.refresh(cx.theme);
                    }
                }
                Err(e) => {
                    let msg = crate::screens::zen::failed(&e);
                    cx.toast(format!("Couldn't move {}: {msg}", entry.title), None);
                    if let Some(Overlay::KindleImport(sheet)) = &mut self.overlay
                        && sheet.entry.uuid == entry.uuid
                    {
                        sheet.set_error(msg, cx.theme);
                    }
                }
            }
            cx.redraw();
        }
    }

    pub(super) fn start_kindle_scan_if_needed(&mut self) {
        let Some(zen) = &mut self.zen else { return };
        if (!zen.kindle_loaded || zen.kindle_error.is_some()) && zen.kindle_scan.is_none() {
            let waker = self.worker.waker();
            let store = self.store.clone();
            zen.kindle_error = None;
            zen.kindle_scan = Some(Job::start(&waker, move || crate::zen::kindle_lib::scan_default_for(&store)));
        }
    }

    pub(super) fn kindle_books(&mut self) -> Vec<Book> {
        self.start_kindle_scan_if_needed();
        let Some(zen) = &self.zen else { return Vec::new() };
        let entries = zen.kindle_entries.clone();
        let mut books = Vec::with_capacity(entries.len());
        for entry in &entries {
            let book = entry.to_book(&self.store);
            // Seed progress bar from Kindle's cc.db `p_percentFinished` when Verso has no state yet.
            self.states.entry(book.id.clone()).or_insert_with(|| {
                let mut state = crate::store::BookState::default();
                let bp = (entry.percent_finished * 100.0).round() as u32;
                state.progress = bp.min(10_000);
                state.finished = entry.percent_finished >= 99.5;
                state.last_opened = entry.last_access;
                state
            });
            books.push(book);
        }
        books
    }

    pub(super) fn kindle_status_text(&self) -> Option<String> {
        let zen = self.zen.as_ref()?;
        if let Some((entry, _)) = &zen.kindle_prep {
            return Some(format!("Moving {} to Books…", entry.title));
        }
        if zen.kindle_scan.is_some() {
            return Some("Reading Kindle catalog…".to_owned());
        }
        None
    }

    pub(super) fn kindle_empty_text(&self) -> Option<String> {
        let zen = self.zen.as_ref()?;
        if zen.kindle_scan.is_some() {
            return Some("Reading /var/local/cc.db…".to_owned());
        }
        zen.kindle_error.clone()
    }

    /// Opens the Move-to-Books action sheet for a Kindle Virtual Library entry.
    /// Returns `false` if the catalog hasn't been scanned yet (e.g. a Home card
    /// tapped before opening the Kindle tab) so the caller can fall back to `open_book`.
    pub(super) fn open_kindle_book(&mut self, id: &str, cx: &mut EventCx) -> bool {
        let normalized = crate::zen::kindle_lib::normalize_book_id(id);
        let entry =
            self.zen.as_ref().and_then(|z| z.kindle_entries.iter().find(|e| e.book_id() == normalized).cloned());
        let Some(entry) = entry else { return false };
        let existing = crate::zen::kindle_lib::existing_imported_path(&self.store, &entry);
        let working = self.zen.as_ref().and_then(|z| z.kindle_prep.as_ref()).is_some_and(|(e, _)| e.uuid == entry.uuid);
        self.overlay =
            Some(Overlay::KindleImport(KindleImportSheet::new(cx.theme, self.screen, entry, existing, working)));
        cx.redraw();
        true
    }

    pub(super) fn start_kindle_import(&mut self, entry: crate::zen::kindle_lib::KindleEntry, cx: &mut EventCx) {
        if entry.open_mode == crate::zen::kindle_lib::OpenMode::Unavailable {
            cx.toast("Download this book on the Kindle home screen first", None);
            return;
        }
        if let Some(zen) = &mut self.zen {
            if zen.kindle_prep.is_some() {
                cx.toast("Already moving a Kindle book to Books…", None);
                return;
            }
            let (store, waker, e_clone) = (self.store.clone(), self.worker.waker(), entry.clone());
            cx.toast(format!("Moving {} to Books…", entry.title), None);
            zen.kindle_prep =
                Some((entry, Job::start(&waker, move || crate::zen::kindle_lib::import_to_books(&store, &e_clone))));
            if let Some(Overlay::KindleImport(sheet)) = &mut self.overlay {
                sheet.set_working(cx.theme);
            }
            cx.redraw();
        }
    }

    pub(super) fn open_imported_kindle_book(
        &mut self,
        entry: &crate::zen::kindle_lib::KindleEntry,
        path: PathBuf,
        book: Option<Book>,
        cx: &mut EventCx,
    ) {
        let book =
            book.or_else(|| crate::zen::sources::find_in_library(&self.store, &path, &entry.title, &entry.authors));
        let Some(book) = book else {
            cx.toast(format!("Couldn't open {} from Books", entry.title), None);
            return;
        };
        if let Err(e) = self.open_book(book, cx.theme) {
            cx.toast(format!("Couldn't open {}: {e:#}", entry.title), None);
        } else {
            cx.refresh(self.screen, RefreshMode::Clean);
        }
    }
    /// Awake again: today's numbers and the time are behind.
    pub(super) fn zen_woke(&mut self) {
        if let Some(zen) = &mut self.zen {
            zen.stale = true;
            zen.minute = crate::update::unix_now() / 60;
            zen.minute_ends = next_minute();
        }
    }
    /// The next minute, while the clock shows.
    pub(super) fn clock_deadline(&self) -> Option<Instant> {
        self.zen.as_ref().filter(|z| self.is_home() && z.shows(Widget::Clock)).map(|z| z.minute_ends)
    }
    pub(super) fn clock_tick(&mut self, cx: &mut EventCx) {
        let minute = crate::update::unix_now() / 60;
        let Some(zen) = &mut self.zen else { return };
        if cx.now >= zen.minute_ends {
            zen.minute_ends = next_minute();
        }
        if zen.minute != minute {
            zen.minute = minute;
            if zen.has(Widget::Clock) {
                cx.redraw();
            }
        }
    }
}

fn free_space(root: &std::path::Path) -> String {
    let Ok(path) = std::ffi::CString::new(root.as_os_str().as_encoded_bytes()) else { return String::new() };
    // SAFETY: a zeroed statvfs is valid, and the call fills it.
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` ends in NUL and `info` is ours.
    if unsafe { libc::statvfs(path.as_ptr(), &mut info) } != 0 {
        return String::new();
    }
    format!("{:.1} GB free", info.f_bavail as f64 * info.f_frsize as f64 / 1e9)
}
fn free_memory() -> String {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let free =
        text.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    free.map_or_else(String::new, |kb| format!("{} MB", kb / 1024))
}

pub(super) enum KindleImportEvent {
    Close,
    Import,
    Open(PathBuf, Option<Box<Book>>),
}

/// Action sheet shown when tapping a book in Kindle Library: lets the user
/// move/copy it into `/mnt/us/Books/` (converting KFX/DRM to EPUB when needed)
/// and open it as a normal ZenVerso library book.
pub(super) struct KindleImportSheet {
    pub(super) entry: crate::zen::kindle_lib::KindleEntry,
    sheet: Sheet,
    primary: Button,
    close: Button,
    text: Rect,
    note_rect: Rect,
    imported_path: Option<PathBuf>,
    imported_book: Option<Book>,
    working: bool,
    error: Option<String>,
}

impl KindleImportSheet {
    pub(super) fn new(
        t: &Theme,
        screen: Rect,
        entry: crate::zen::kindle_lib::KindleEntry,
        imported_path: Option<PathBuf>,
        working: bool,
    ) -> Self {
        let title = if entry.title.trim().is_empty() { "Kindle Book".to_owned() } else { entry.title.clone() };
        let sheet = Sheet::open(title, t.mm(74.0).min(screen.h), screen, t);
        let mut this = Self {
            entry,
            sheet,
            primary: Button::new("Move to Books", ButtonKind::Primary),
            close: Button::new("Close", ButtonKind::Secondary),
            text: Rect::default(),
            note_rect: Rect::default(),
            imported_path,
            imported_book: None,
            working,
            error: None,
        };
        this.layout(t);
        this
    }

    fn layout(&mut self, t: &Theme) {
        let c = self.sheet.content(t);
        let gap = t.mm(3.0);
        let bottom = t.mm(3.0);
        let (label, enabled) = if self.imported_path.is_some() {
            ("Open in Books", true)
        } else if self.working {
            ("Moving to Books…", false)
        } else if self.entry.open_mode == crate::zen::kindle_lib::OpenMode::Unavailable {
            ("Not downloaded on Kindle", false)
        } else {
            ("Move to Books", true)
        };
        self.primary = Button::new(label, ButtonKind::Primary);
        self.primary.enabled = enabled;
        let close_y = c.bottom() - bottom - t.button_h;
        let primary_y = close_y - gap - t.button_h;
        self.primary.place(Rect::new(c.x, primary_y, c.w, t.button_h), t);
        self.close.place(Rect::new(c.x, close_y, c.w, t.button_h), t);
        self.note_rect = Rect::new(c.x, primary_y - gap - t.row, c.w, t.row);
        self.text = Rect::new(c.x, c.y, c.w, (self.note_rect.y - gap - c.y).max(t.row));
    }

    pub(super) fn set_working(&mut self, t: &Theme) {
        self.working = true;
        self.error = None;
        self.layout(t);
    }

    pub(super) fn set_imported(&mut self, path: PathBuf, book: Option<Book>, t: &Theme) {
        self.working = false;
        self.error = None;
        self.imported_path = Some(path);
        self.imported_book = book;
        self.layout(t);
    }

    pub(super) fn set_error(&mut self, msg: String, t: &Theme) {
        self.working = false;
        self.error = Some(msg);
        self.layout(t);
    }

    pub(super) fn visual_state(&self) -> (bool, bool, bool) {
        (self.sheet.is_pressed(), self.primary.is_pressed(), self.close.is_pressed())
    }

    pub(super) fn draw(&self, cx: &mut DrawCx) {
        let t = cx.theme;
        self.sheet.draw(cx);
        let mut lines = Vec::new();
        if !self.entry.authors.is_empty() {
            lines.push(format!("By {}", self.entry.authors));
        }
        let kind = match self.entry.open_mode {
            crate::zen::kindle_lib::OpenMode::Convert => "Kindle book (converts to EPUB in Books/)",
            crate::zen::kindle_lib::OpenMode::Direct => "DRM-free Kindle book (copies to Books/)",
            crate::zen::kindle_lib::OpenMode::Unavailable => "Cloud-only (download on Kindle home screen first)",
        };
        let size = if self.entry.size_bytes >= 1024 * 1024 {
            format!(" · {:.1} MB", self.entry.size_bytes as f64 / (1024.0 * 1024.0))
        } else if self.entry.size_bytes >= 1024 {
            format!(" · {} KB", self.entry.size_bytes / 1024)
        } else {
            String::new()
        };
        lines.push(format!("{kind}{size}"));
        if self.imported_path.is_some() {
            lines.push("Already in your Books library. Your original Kindle file is unchanged.".to_owned());
        } else {
            lines.push("Copies a readable book into Books/ so you read and track it in Library. Original Kindle file stays untouched.".to_owned());
        }
        cx.paragraph(&lines.join("\n\n"), t.small, self.text, HAlign::Left);
        if let Some(err) = &self.error {
            cx.line(err, t.small.gray(INK), self.note_rect, HAlign::Left);
        } else if self.working {
            cx.line("Converting & copying to Books…", t.small.gray(INK2), self.note_rect, HAlign::Left);
        } else if self.imported_path.is_some() {
            cx.line("Ready in Books", t.small.gray(INK2), self.note_rect, HAlign::Left);
        }
        self.primary.draw(cx);
        self.close.draw(cx);
    }

    pub(super) fn on_gesture(&mut self, g: &Gesture) -> Option<KindleImportEvent> {
        if self.sheet.on_gesture(g) || self.close.on_gesture(g) {
            return Some(KindleImportEvent::Close);
        }
        if self.primary.on_gesture(g) {
            if let Some(path) = self.imported_path.clone() {
                return Some(KindleImportEvent::Open(path, self.imported_book.clone().map(Box::new)));
            }
            if !self.working && self.entry.open_mode != crate::zen::kindle_lib::OpenMode::Unavailable {
                return Some(KindleImportEvent::Import);
            }
        }
        None
    }
}

#[cfg(test)]
mod zen_tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!((mins(5).as_str(), mins(65).as_str()), ("5m", "1h 5m"));
    }
}
