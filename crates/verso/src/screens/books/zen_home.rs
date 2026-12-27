//! ZenOS's Home and tab bar on top of `Books`: a stack of widgets (order,
//! size and choice from `zen::Config`), and the bar under Home, Library and
//! Search. The featured book and the strip reuse Continue reading's card and
//! Recent books' grid; the other widgets are drawn here. The statistics, the
//! quote and the random book are read on a thread each time Home comes up.
use super::home::{HOME_RECENT_LABELS_MM, continue_cover_rect};
use super::*;
use crate::screens::zen::{Job, highlights, launcher, online, plugins, setup};
use crate::stats::aggregate::{Goal, History, Measure, Span};
use crate::zen::{Config, Placed, Tab, Widget};
use std::time::{Duration, Instant};

const BAR_MM: f32 = 13.0;
const GAP_MM: f32 = 3.2;
/// The strip's heading over its covers.
const STRIP_HEAD_MM: f32 = 6.5;

#[derive(Clone, Debug, Default)]
struct Facts {
    today_mins: u64,
    today_pages: u64,
    week_mins: u64,
    streak: u32,
    /// Today's progress and target, in the goal's measure.
    goal: Option<(u64, u64, Measure)>,
    quote: Option<highlights::Highlight>,
    random: Option<Book>,
}
impl Facts {
    fn read(store: &Store) -> Self {
        let history = History::load(&store.root(), crate::stats::Day::today());
        let goal = Goal::from_settings(&store.settings());
        let today = history.totals_on(history.today());
        let quotes = highlights::all(store);
        let started = store.book_state_ids().unwrap_or_default();
        let unread: Vec<Book> = store
            .library()
            .books
            .into_iter()
            .filter(|b| b.available && b.error.is_none() && !b.drm_protected && !started.contains(&b.id))
            .collect();
        // A new pick each time Home comes up; nothing needs it to be fair.
        let pick = |n: usize| (crate::update::unix_now().wrapping_mul(2_654_435_761) >> 7) as usize % n.max(1);
        Self {
            today_mins: today.secs / 60,
            today_pages: today.pages,
            week_mins: history.summary(history.period(Span::Week)).totals.secs / 60,
            streak: history.streaks(goal).current,
            goal: (goal.target > 0).then(|| (goal.measure.amount(&today), goal.target, goal.measure)),
            quote: quotes.get(pick(quotes.len())).cloned(),
            random: unread.get(pick(unread.len())).cloned(),
        }
    }
}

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
    minute: u64,
    /// When the clock's minute is over. A fixed moment: one worked out anew
    /// each time would always be a little ahead of the tick.
    minute_ends: Instant,
}
impl ZenHome {
    pub fn new(store: &Store) -> Self {
        Self {
            config: Config::load(store),
            facts: Facts::default(),
            job: None,
            stale: true,
            widgets: Vec::new(),
            pressed: None,
            bar: Rect::default(),
            tabs: Vec::new(),
            down: None,
            minute: crate::update::unix_now() / 60,
            minute_ends: next_minute(),
        }
    }
    fn shows(&self, widget: Widget) -> bool {
        self.widgets.iter().any(|(w, _)| *w == widget)
    }
    fn has(&self, widget: Widget) -> bool {
        self.config.home.iter().any(|p| p.widget == widget)
    }
}

fn next_minute() -> Instant {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    Instant::now() + Duration::from_millis(60_050 - now.as_millis() as u64 % 60_000)
}

/// The bar's height, kept clear by Home, Library and Search.
pub(super) fn bar_height(t: &Theme) -> i32 {
    if cfg!(test) { 0 } else { t.mm(BAR_MM) }
}

/// The hour and minute here, and the date in words.
fn clock(unix: u64, twenty_four: bool) -> (String, String) {
    let local = unix as i64 + i64::from(crate::clock::utc_offset(unix).unwrap_or(0));
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (hour, minute) = (secs / 3600, secs % 3600 / 60);
    let time = if twenty_four {
        format!("{hour:02}:{minute:02}")
    } else {
        format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
    };
    const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
        "December",
    ];
    let (_, month, date) = crate::clock::civil_from_days(day);
    let month = MONTHS[(month as usize).clamp(1, 12) - 1];
    (time, format!("{}, {date} {month}", DAYS[day.rem_euclid(7) as usize]))
}

fn mins(n: u64) -> String {
    if n < 60 { format!("{n} min") } else { format!("{}h {:02}m", n / 60, n % 60) }
}

impl Books {
    /// Home as a stack of the chosen widgets. Those with nothing to show are
    /// left out; if the rest don't fit, the last ones go.
    pub(super) fn refresh_zen_home(&mut self, t: &Theme) {
        let width = self.screen.w - 2 * t.margin;
        self.folders.clear();
        self.shared_names.clear();
        self.tiles.clear();
        let view = &mut self.home_view;
        view.continue_id = self.home.resume().map(|e| e.book.id.clone());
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
        let top = t.top_bar + t.mm(1.0);
        let mut area = Rect::new(t.margin, top, width, bottom - top);
        if self.crash_notice.is_some() {
            let h = t.mm(8.2);
            self.home_view.notice_rect = Rect::new(t.margin, bottom - h, width, h);
            area.h -= h + t.mm(2.0);
        }
        self.home_view.prompt = area;
        let button_w = width.min(t.mm(70.0));
        let button = Rect::new(self.screen.w / 2 - button_w / 2, area.center().y, button_w, t.button_h);
        self.home_view.transfer.place(button, t);
        self.home_view.folders.place(Rect { y: button.bottom() + t.mm(2.0), ..button }, t);

        let strip = self.home_grid_books(8, 8);
        let Some(zen) = &mut self.zen else { return };
        let facts = &zen.facts;
        let shown = |p: &Placed| match p.widget {
            Widget::Featured => self.home_view.continue_id.is_some(),
            Widget::Strip => !strip.is_empty(),
            Widget::Quote => facts.quote.is_some(),
            Widget::Random => facts.random.is_some(),
            Widget::Goal => facts.goal.is_some(),
            Widget::Clock | Widget::Stats => true,
        };
        let gap = t.mm(GAP_MM);
        let mut stack: Vec<(Widget, i32)> =
            zen.config.home.iter().filter(|p| shown(p)).map(|p| (p.widget, t.mm(p.widget.height_mm(p.size)))).collect();
        let total = |s: &[(Widget, i32)]| s.iter().map(|(_, h)| h + gap).sum::<i32>() - gap;
        while stack.len() > 1 && total(&stack) > area.h {
            stack.pop();
        }
        // Room left over goes to the pictures, up to a third more each.
        let spare = (area.h - total(&stack)).max(0);
        let pictures = |w: Widget| matches!(w, Widget::Featured | Widget::Strip | Widget::Random);
        let sharing = stack.iter().filter(|(w, _)| pictures(*w)).count().max(1) as i32;
        for (_, h) in stack.iter_mut().filter(|(w, _)| pictures(*w)) {
            *h += (spare / sharing).min(*h / 3);
        }
        let mut y = area.y;
        zen.widgets.clear();
        for (widget, h) in stack {
            let r = Rect::new(area.x, y, area.w, h.min(area.bottom() - y));
            zen.widgets.push((widget, r));
            y += h + gap;
            match widget {
                Widget::Featured => {
                    self.home_view.continue_rect = r;
                    self.home_view.continue_cover = continue_cover_rect(r);
                }
                Widget::Strip => {
                    let head = t.mm(STRIP_HEAD_MM);
                    self.header = Rect { h: t.mm(4.5), ..r };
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
            zen.job = Some(Job::start(&self.worker.waker(), move || Facts::read(&store)));
        }
        self.prioritize();
    }

    /// The bar's tabs, laid out over the full width.
    pub(super) fn place_tabs(&mut self, t: &Theme) {
        let h = bar_height(t);
        let Some(zen) = &mut self.zen else { return };
        zen.bar = Rect::new(self.screen.x, self.screen.bottom() - h, self.screen.w, h);
        let n = zen.config.tabs.len().max(1) as i32;
        let (bar, m) = (zen.bar, t.mm(1.5));
        let w = bar.w - 2 * m;
        zen.tabs = (0..n)
            .zip(&zen.config.tabs)
            .map(|(i, tab)| (*tab, Rect::new(bar.x + m + w * i / n, bar.y, w * (i + 1) / n - w * i / n, bar.h)))
            .collect();
    }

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
            Browse::Status => return None,
        })
    }

    pub(super) fn draw_tabs(&self, cx: &mut DrawCx) {
        let Some(zen) = &self.zen else { return };
        let t = cx.theme;
        let current = self.current_tab();
        cx.fill(zen.bar, PAPER);
        cx.hline(zen.bar.y, zen.bar.x + t.margin, zen.bar.right() - t.margin, t.hairline, LINE);
        for (tab, r) in &zen.tabs {
            let on = current == Some(*tab);
            let label_h = if zen.config.tab_labels { t.mm(4.2) } else { 0 };
            let icon = Rect { y: r.y + t.mm(1.0), h: r.h - label_h - t.mm(2.4), ..*r };
            if zen.down == Some(*tab) {
                cx.canvas.stroke_rounded_rect(r.inset(t.mm(0.6)), t.radius, t.border as f32, INK);
                cx.hint(*r, RefreshMode::Fast);
            }
            cx.icon(tab.icon(), icon, t.icon, if on { INK } else { INK2 });
            if zen.config.tab_labels {
                let style = if on { t.caption.weight(Weight::SemiBold) } else { t.caption.gray(INK2) };
                let text = Rect::new(r.x + 2, icon.bottom(), r.w - 4, label_h);
                let style = crate::ui::widgets::button::shrink_to(cx.text, tab.label(), style, text.w, 0.8);
                cx.line(tab.label(), style, text, HAlign::Center);
            }
            if on {
                let w = (r.w / 3).max(t.icon);
                cx.fill(Rect::new(r.center().x - w / 2, r.bottom() - t.mm(0.9), w, t.mm(0.5).max(2)), INK);
            }
        }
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
                    let (time, date) = clock(zen.minute * 60, zen.config.clock_24h);
                    let style = TextStyle::new((r.h as f32 * 0.72).round(), Weight::SemiBold, Family::Serif);
                    let w = cx.text.width(&time, style).ceil() as i32 + 2;
                    cx.line(&time, style, Rect { w, ..r }, HAlign::Left);
                    let x = r.x + w + t.mm(4.0);
                    cx.line(&date, t.body.gray(INK2), Rect::new(x, r.y, r.right() - x, r.h), HAlign::Right);
                }
                Widget::Stats => {
                    let values = [
                        (mins(facts.today_mins), "today"),
                        (facts.today_pages.to_string(), "pages today"),
                        (facts.streak.to_string(), "day streak"),
                        (mins(facts.week_mins), "this week"),
                    ];
                    let w = r.w / values.len() as i32;
                    for (i, (value, label)) in values.iter().enumerate() {
                        let c = Rect::new(r.x + w * i as i32, r.y, w, r.h);
                        if i > 0 {
                            cx.fill(Rect::new(c.x, c.y + r.h / 5, t.hairline, r.h * 3 / 5), LINE);
                        }
                        let (upper, lower) = c.split_top(c.h * 3 / 5);
                        cx.line(value, t.heading, upper, HAlign::Center);
                        cx.line(label, t.caption.gray(INK2), lower, HAlign::Center);
                    }
                }
                Widget::Goal => {
                    let Some((done, target, measure)) = facts.goal else { continue };
                    let text = match measure {
                        Measure::Time => format!("{} of {} today", mins(done / 60), mins(target)),
                        Measure::Pages => format!("{done} of {target} pages today"),
                    };
                    let done = if measure == Measure::Time { done / 60 } else { done };
                    let (upper, lower) = r.split_top(r.h * 3 / 5);
                    cx.line("Reading goal", t.small.weight(Weight::SemiBold), upper, HAlign::Left);
                    cx.line(&text, t.small.gray(INK2), upper, HAlign::Right);
                    let bar = Rect { h: t.mm(1.2), ..lower };
                    cx.fill(bar, LINE);
                    let w = (i64::from(bar.w) * done.min(target) as i64 / target.max(1) as i64) as i32;
                    cx.fill(Rect { w, ..bar }, INK_FILL);
                }
                Widget::Quote => {
                    let Some(quote) = &facts.quote else { continue };
                    cx.fill(Rect { w: t.mm(0.5).max(2), ..r }, INK2);
                    let r = Rect::new(r.x + t.mm(3.0), r.y, r.w - t.mm(3.0), r.h);
                    let from_h = t.mm(4.0);
                    let text: String = quote.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let style = TextStyle { ..t.dictionary_body };
                    let body = Rect { h: r.h - from_h, ..r };
                    let lines = (body.h as f32 / style.line_height()).floor().max(1.0) as usize;
                    cx.text.draw_lines(cx.canvas, &text, style, body, HAlign::Left, lines);
                    let from = quote.book.as_ref().map_or("", |b| b.metadata.title.as_str());
                    cx.line(from, t.caption.gray(INK2), Rect { y: r.bottom() - from_h, h: from_h, ..r }, HAlign::Left);
                }
                Widget::Random => random = facts.random.clone().map(|b| (b, r)),
                Widget::Featured | Widget::Strip => {}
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

    /// Touches on the bar and Home's own widgets; None leaves the touch to
    /// the rest of `normal_gesture`.
    pub(super) fn zen_gesture(&mut self, g: &Gesture, cx: &mut EventCx) -> Option<Action> {
        if self.selection.is_some() || self.carry.is_some() {
            return None;
        }
        let home = self.is_home();
        let zen = self.zen.as_mut()?;
        let p = g.pos();
        if let Gesture::Down(_) = g {
            zen.down = zen.tabs.iter().find(|(_, r)| r.contains(p)).map(|(tab, _)| *tab);
            let own = |w: Widget| !matches!(w, Widget::Featured | Widget::Strip);
            zen.pressed =
                zen.widgets.iter().find(|(w, r)| home && own(*w) && r.contains(p)).map(|(w, _)| *w);
            if zen.down.is_some() || zen.pressed.is_some() {
                cx.redraw();
                return Some(Action::None);
            }
            return None;
        }
        if zen.down.is_none() && zen.pressed.is_none() {
            return None;
        }
        let moved = matches!(g, Gesture::Move(_) | Gesture::Swipe { .. } | Gesture::Cancel(_));
        if !moved && !g.ends_touch() {
            return Some(Action::None);
        }
        let (tab, widget) = (zen.down.take(), zen.pressed.take());
        cx.redraw();
        if moved {
            return Some(Action::None);
        }
        if let Some(tab) = tab {
            return Some(self.open_tab(tab, cx));
        }
        let facts = &self.zen.as_ref()?.facts;
        let (quote, random) = (facts.quote.clone(), facts.random.clone());
        match widget? {
            Widget::Stats | Widget::Goal => return Some(self.open_tab(Tab::Stats, cx)),
            Widget::Quote => {
                if let Some(book) = quote.and_then(|q| q.book).filter(|b| b.available) {
                    self.open(book.id, cx);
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

    fn open_tab(&mut self, tab: Tab, cx: &mut EventCx) -> Action {
        let browse = match tab {
            Tab::Library => Some(Browse::Folders),
            Tab::Books => Some(Browse::Books),
            Tab::Authors => Some(Browse::Authors),
            Tab::Series => Some(Browse::Series),
            Tab::Genres => Some(Browse::Genres),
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
                        self.navigation.browse = Browse::Status;
                    }
                    self.set_browse(browse, cx);
                }
            }
            return Action::None;
        }
        self.flush_navigation();
        let (t, screen, store, waker) = (cx.theme, self.screen, self.store.clone(), self.worker.waker());
        crate::zen::host::set_open(None);
        match tab {
            Tab::Online => Action::Push(Box::new(online::Online::new(t, screen, store, waker))),
            Tab::Highlights => Action::Push(Box::new(highlights::Highlights::new(t, screen, store, waker))),
            Tab::Stats => Action::Push(Box::new(crate::screens::stats::StatsScreen::new(t, screen, store, waker))),
            Tab::Plugins => Action::Push(Box::new(plugins::Plugins::new(t, screen, store, waker))),
            Tab::Launcher => Action::Push(Box::new(launcher::Launcher::new(t, screen, store, waker))),
            _ => Action::OpenSettings(None),
        }
    }

    /// A format only KOReader reads, in its panel.
    pub(super) fn open_external(&mut self, book: &Book, cx: &mut EventCx) -> Action {
        let open = crate::zen::host::OpenBook { path: book.path.clone(), id: book.id.clone(), place: String::new() };
        let request =
            crate::zen::host::Request { title: book.metadata.title.clone(), book: Some(open), plugin: None };
        self.flush_navigation();
        let panel = crate::screens::zen::panel::Panel::new(
            cx.theme,
            self.screen,
            &self.store,
            self.worker.waker(),
            &request,
        );
        Action::Push(Box::new(panel))
    }
    pub(super) fn zen_import_due(&self) -> bool {
        self.reader.is_none() && self.zen.as_ref().is_some_and(|z| !z.config.import_offered)
    }
    /// First start with a Verso or ZenOS setup on the device: offers to bring
    /// it over, once.
    pub(super) fn offer_import(&mut self, cx: &mut EventCx) -> Action {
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
        zen.config = Config::load(&self.store);
        self.place_tabs(cx.theme);
        if self.reader.is_none() {
            self.refresh(cx.theme);
            cx.redraw();
        }
    }
    pub(super) fn zen_background(&mut self, cx: &mut EventCx) {
        let Some(zen) = &mut self.zen else { return };
        let Some(facts) = zen.job.as_ref().and_then(Job::take) else { return };
        zen.job = None;
        zen.facts = facts;
        if self.reader.is_none() && self.is_home() {
            self.refresh(cx.theme);
            cx.redraw();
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

#[cfg(test)]
mod zen_tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!((mins(5).as_str(), mins(65).as_str()), ("5 min", "1h 05m"));
    }
}
