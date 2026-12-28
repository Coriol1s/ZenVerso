//! The settings window: ZenOS's sections in one full screen, with search.
//! A place in it (`Place`) is a list of rows built from `zen.json`; Verso's
//! own pages open over it.
use super::{Job, Page, failed, networks, plugins, setup};
use crate::geom::Rect;
use crate::gfx::{Icon, IconRenderer};
use crate::library::LibraryIndex;
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::settings::PageId;
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::Theme;
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{IconButton, Keyboard, ListEvent, Row, TextField};
use crate::zen::collections::{Collection, FIXED, Shelves};
use crate::zen::{
    Active, Config, Custom, DETAILS, DRAWER_TABS, Do, ICON_CHOICES, Launch, MAX_TABS, Paging, Placed, Preset, SIZES,
    Slot, Source, Stat, SwipeUp, Tab, Target, Theme as ReaderTheme, Widget, folder_icon, formats, menu,
};
use std::rc::Rc;

/// A list of buttons being edited, or added to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Controls,
    Launcher,
    /// A folder in the Launcher.
    Folder(usize),
}
/// Any button, tab, top-drawer tab, launcher folder, or FloatDict action whose icon can be customized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconSlot {
    Button(Do),
    DrawerTab(usize),
    Folder(usize),
    FloatAction(crate::zen::floatdict::FloatAction),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Root,
    Home,
    Presets,
    Quotes,
    Goals,
    Strip,
    /// A book source for the strip, or the featured book.
    PickSource(bool),
    Status,
    Library,
    Layout,
    Details,
    Formats,
    Shelves,
    Badges,
    KindleLib,
    Reader,
    Bookends,
    FloatDict,
    FloatDictAppearance,
    FloatDictMenu,
    FloatDictButtons,
    FloatDictButtonEdit(crate::zen::floatdict::FloatAction),
    FloatDictSmallMenu,
    FloatDictReview,
    Themes,
    Interface,
    Tabs,
    Buttons(Set),
    Add(Set),
    Shortcuts,
    ButtonIcons,
    PickIcon(IconSlot),
    PickAction,
    /// Choosing what a new shortcut opens.
    PickPlugin,
    PickFolder,
    PickGenre,
    PickCollection,
    General,
    SleepScreen,
    PickSleepFolder,
    Schedule,
    Lockdown,
    Extras,
    Search,
}
impl Place {
    /// Those Search looks through.
    const SEARCHED: [Place; 27] = [
        Place::Goals,
        Place::Status,
        Place::Layout,
        Place::Details,
        Place::Lockdown,
        Place::Root,
        Place::Home,
        Place::Presets,
        Place::Quotes,
        Place::Library,
        Place::KindleLib,
        Place::Formats,
        Place::Shelves,
        Place::Badges,
        Place::Reader,
        Place::Bookends,
        Place::FloatDict,
        Place::FloatDictAppearance,
        Place::FloatDictReview,
        Place::Themes,
        Place::Interface,
        Place::Tabs,
        Place::Shortcuts,
        Place::General,
        Place::SleepScreen,
        Place::Schedule,
        Place::Extras,
    ];
    fn title(self) -> &'static str {
        match self {
            Place::Root => "Settings",
            Place::Home => "Home",
            Place::Presets => "Home presets",
            Place::Quotes => "Quotes",
            Place::Goals => "Longer goals",
            Place::Strip => "Book strip",
            Place::PickSource(_) => "Books from",
            Place::Status => "Status line",
            Place::Layout => "Layout",
            Place::Details => "Book details",
            Place::Library => "Library",
            Place::KindleLib => "Kindle Virtual Library",
            Place::Formats => "Formats to show",
            Place::Shelves => "Collections",
            Place::Badges => "Badges",
            Place::Reader => "Reader",
            Place::Bookends => "Bookends overlays",
            Place::FloatDict => "Floating Dictionary",
            Place::FloatDictAppearance => "FloatDict appearance",
            Place::FloatDictMenu => "Buttons & context menu",
            Place::FloatDictButtons => "Buttons shown in preview",
            Place::FloatDictButtonEdit(_) => "Button options",
            Place::FloatDictSmallMenu => "Small menu buttons",
            Place::FloatDictReview => "Word Review settings",
            Place::Themes => "Reader themes",
            Place::Interface => "Interface",
            Place::Tabs => "Tab bar",
            Place::Buttons(Set::Controls) => "Controls",
            Place::Buttons(Set::Launcher) => "Launcher",
            Place::Buttons(Set::Folder(_)) => "Launcher folder",
            Place::Add(_) => "Add a button",
            Place::Shortcuts => "Your shortcuts",
            Place::ButtonIcons => "Button icons",
            Place::PickIcon(_) => "Choose an icon",
            Place::PickAction => "Which action?",
            Place::PickPlugin => "Which plugin?",
            Place::PickFolder => "Which folder?",
            Place::PickGenre => "Which genre?",
            Place::PickCollection => "Which collection?",
            Place::General => "General",
            Place::SleepScreen => "Custom sleep screen",
            Place::PickSleepFolder => "Sleep screen folder",
            Place::Schedule => "Light and night mode by the clock",
            Place::Lockdown => "Lockdown",
            Place::Extras => "Extras",
            Place::Search => "Search settings",
        }
    }
}

type Edit = Rc<dyn Fn(&mut Config)>;
/// What a typed name is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Name {
    Preset,
    Folder,
    Collection,
    Shortcut(u8),
    Break,
    Theme,
    StatusText,
    BookendsLine(usize),
    SleepNote,
    SleepFolder,
    FloatActionLabel(crate::zen::floatdict::FloatAction),
}
#[derive(Clone)]
enum Act {
    None,
    Go(Place),
    Page(PageId),
    Edit(Edit),
    /// Adds a button, then goes back to the list it is in.
    Add(Set, Do),
    Shortcut(Custom),
    Source(bool, Source),
    Theme(bool, ReaderTheme),
    Ask(Name),
    DropCollection(String),
    ClearKindleCache,
    ClearFloatDictHistory,
    DownloadPokedex,
    Open(Do),
    Setup,
    Plugins,
    Networks,
}
struct Entry {
    row: Row,
    act: Act,
    lead: Option<Edit>,
    up: Option<Edit>,
    down: Option<Edit>,
}
fn entry(row: Row, act: Act) -> Entry {
    Entry { row, act, lead: None, up: None, down: None }
}
fn edit(f: impl Fn(&mut Config) + 'static) -> Edit {
    Rc::new(f)
}
/// A row whose second line is left out when there is none.
fn noted(name: &str, sub: &str) -> Row {
    let row = Row::new(name);
    if sub.is_empty() { row } else { row.sub(sub) }
}
fn toggle(name: &str, sub: &str, on: bool, f: impl Fn(&mut Config) + 'static) -> Entry {
    entry(noted(name, sub).toggle(on), Act::Edit(edit(f)))
}
fn go(name: &str, sub: &str, icon: Icon, place: Place) -> Entry {
    entry(noted(name, sub).icon(icon).chevron(), Act::Go(place))
}
fn page(name: &str, sub: &str, page: PageId) -> Entry {
    entry(noted(name, sub).icon(page.icon()).chevron(), Act::Page(page))
}
/// A row that goes through a few choices, one a tap.
fn choice<T: Copy + PartialEq + 'static>(
    name: &str,
    sub: &str,
    all: &'static [(T, &'static str)],
    now: T,
    set: impl Fn(&mut Config, T) + 'static,
) -> Entry {
    let at = all.iter().position(|(v, _)| *v == now).unwrap_or(0);
    let next = all[(at + 1) % all.len()].0;
    entry(noted(name, sub).value(all[at].1), Act::Edit(edit(move |c| set(c, next))))
}
/// A small number with arrows; 0 reads as `zero`.
fn small(name: &str, sub: &str, value: u32, zero: &str, step: u32, most: u32, at: fn(&mut Config, u32)) -> Entry {
    let shown = if value == 0 { zero.to_owned() } else { value.to_string() };
    number(name, sub, shown, move |c, by| {
        let next = i64::from(value) + i64::from(by) * i64::from(step);
        at(c, next.clamp(0, i64::from(most)) as u32);
    })
}
/// A number with arrows that raise and lower it.
fn number(name: &str, sub: &str, value: String, step: impl Fn(&mut Config, i32) + Clone + 'static) -> Entry {
    let (more, less) = (step.clone(), step);
    Entry {
        row: Row::new(format!("{name}: {value}")).sub(sub).reorder(true, true),
        act: Act::None,
        lead: None,
        up: Some(edit(move |c| more(c, 1))),
        down: Some(edit(move |c| less(c, -1))),
    }
}
fn time(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}
fn later(minute: &mut u16, by: i32) {
    *minute = (i32::from(*minute) + by * 15).rem_euclid(24 * 60) as u16;
}
fn swap<T>(list: &mut [T], i: usize, by: isize) {
    if let Some(to) = i.checked_add_signed(by).filter(|&to| to < list.len() && i < list.len()) {
        list.swap(i, to);
    }
}
/// A row for item `i` of a list of `n` that can be moved, and taken out by
/// its number.
fn listed(
    row: Row,
    act: Act,
    i: usize,
    n: usize,
    shift: impl Fn(&mut Config, usize, isize) + Clone + 'static,
    drop: Edit,
) -> Entry {
    let (up, down) = (shift.clone(), shift);
    Entry {
        row: row.rank(Some(i + 1)).reorder(i > 0, i + 1 < n),
        act,
        lead: Some(drop),
        up: Some(edit(move |c| up(c, i, -1))),
        down: Some(edit(move |c| down(c, i, 1))),
    }
}
fn buttons(c: &mut Config, set: Set) -> Option<&mut Vec<Do>> {
    match set {
        Set::Controls => c.controls.as_mut(),
        Set::Launcher => None,
        Set::Folder(i) => match c.launcher.get_mut(i) {
            Some(Launch::Folder { items, .. }) => Some(items),
            _ => None,
        },
    }
}

pub struct Settings {
    page: Page,
    search: IconButton,
    screen: Rect,
    store: Store,
    waker: Waker,
    config: Config,
    path: Vec<Place>,
    entries: Vec<Entry>,
    /// Read when a list needs it.
    index: Option<LibraryIndex>,
    field: TextField,
    keyboard: Keyboard,
    asking: Option<Name>,
    pokedex_job: Option<Job<anyhow::Result<usize>>>,
}
impl Settings {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.place(screen, t);
        let mut this = Self {
            page: Page::new(t, screen, "", 0),
            search: IconButton::new(Icon::Search),
            screen,
            config: Config::load(&store),
            store,
            waker,
            path: vec![Place::Root],
            entries: Vec::new(),
            index: None,
            field: TextField::new(""),
            keyboard,
            asking: None,
            pokedex_job: None,
        };
        this.show(t, true);
        this
    }
    /// Straight to the format chooser, from the menu's Files tab.
    pub fn formats(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut this = Self::new(t, screen, store, waker);
        this.path.push(Place::Library);
        this.path.push(Place::Formats);
        this.show(t, true);
        this
    }
    pub fn bookends(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut this = Self::new(t, screen, store, waker);
        this.path.push(Place::Reader);
        this.path.push(Place::Bookends);
        this.show(t, true);
        this
    }
    pub fn floatdict(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut this = Self::new(t, screen, store, waker);
        this.path.push(Place::Reader);
        this.path.push(Place::FloatDict);
        this.show(t, true);
        this
    }
    pub fn sleep_screen(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut this = Self::new(t, screen, store, waker);
        this.path.push(Place::General);
        this.path.push(Place::SleepScreen);
        this.show(t, true);
        this
    }
    fn place(&self) -> Place {
        *self.path.last().unwrap_or(&Place::Root)
    }
    fn show(&mut self, t: &Theme, fresh: bool) {
        let place = self.place();
        let typing = place == Place::Search || self.asking.is_some();
        if fresh {
            let reserved = if typing { t.target + t.mm(5.0) } else { 0 };
            let heading = match place {
                Place::PickIcon(IconSlot::Button(d)) => {
                    format!("Icon: {}", d.label(&self.config, crate::i18n::L10n::default()))
                }
                Place::PickIcon(IconSlot::DrawerTab(i)) => {
                    format!("Icon: {}", DRAWER_TABS.get(i).map_or("Menu tab", |(name, _)| *name))
                }
                Place::PickIcon(IconSlot::Folder(i)) => match self.config.launcher.get(i) {
                    Some(Launch::Folder { title, .. }) => format!("Icon: {title}"),
                    _ => place.title().to_owned(),
                },
                Place::PickIcon(IconSlot::FloatAction(a)) => format!("Icon: {}", a.label()),
                Place::FloatDictButtonEdit(a) => a.label().to_owned(),
                _ => place.title().to_owned(),
            };
            self.page = Page::new(t, self.screen, &heading, reserved);
            let strip = self.page.strip(t);
            self.field.place(Rect::new(strip.x, strip.y + t.mm(2.5), strip.w, t.target));
            let top = self.page.top.rect();
            self.search.place_at(crate::geom::Point::new(top.right() - t.margin - t.target / 2, top.center().y), t);
        }
        self.keyboard.visible = typing;
        self.entries = if self.asking.is_some() { Vec::new() } else { self.rows(place) };
        self.page.set(self.entries.iter().map(|e| e.row.clone()).collect(), t);
    }
    fn index(&mut self) -> &LibraryIndex {
        self.index.get_or_insert_with(|| self.store.library())
    }

    fn rows(&mut self, place: Place) -> Vec<Entry> {
        let c = self.config.clone();
        match place {
            Place::Root => vec![
                go("Home", "Widgets, sizes, quotes and presets", Icon::ZenHome, Place::Home),
                go("Library", "Views, formats, collections, covers and badges", Icon::ZenLibrary, Place::Library),
                go("Reader", "Text, pages, themes and lookups", Icon::BookOpen, Place::Reader),
                go("Interface", "Tab bar, Controls, Launcher and fonts", Icon::Layout, Place::Interface),
                go("General", "Wi-Fi, light, clock and updates", Icon::ZenGear, Place::General),
                go("Extras", "Incognito, Lockdown, import and backups", Icon::ZenTools, Place::Extras),
                entry(
                    Row::new("KOReader").sub("Its plugins and its own menu").icon(Icon::Plug).chevron(),
                    Act::Plugins,
                ),
                page("About", "Version and device", PageId::About),
            ],
            Place::Home => {
                let mut rows = vec![
                    go("Presets", "Save this Home and switch between several", Icon::Layout, Place::Presets),
                    go("Quotes", "Where they come from and their size", Icon::Highlighter, Place::Quotes),
                    go("Featured book", &c.featured.label(), Icon::BookOpen, Place::PickSource(false)),
                    toggle("Its description", "Under the featured book's title", c.featured_text, |c| {
                        c.featured_text = !c.featured_text
                    }),
                    go("Book strip", "Where its books come from; several make tabs", Icon::Library, Place::Strip),
                    go("Longer goals", "For a week, a month and a year", Icon::Stats, Place::Goals),
                    go("Status line", "Along the top of Home", Icon::Info, Place::Status),
                    toggle("24-hour clock", "On Home and in the menu", c.clock_24h, |c| c.clock_24h = !c.clock_24h),
                    page("More Home settings", "", PageId::Home),
                ];
                let n = c.home.len();
                for (i, p) in c.home.iter().enumerate() {
                    let w = p.widget;
                    let row = Row::new(w.label()).sub(format!("Size {} of {SIZES}, tap to change", p.size));
                    let grow = Act::Edit(edit(move |c| {
                        c.home.iter_mut().filter(|p| p.widget == w).for_each(|p| p.size = p.size % SIZES + 1);
                    }));
                    let hide = edit(move |c| c.home.retain(|p| p.widget != w));
                    rows.push(listed(row, grow, i, n, |c, i, by| swap(&mut c.home, i, by), hide));
                }
                for w in Widget::ALL.into_iter().filter(|w| !c.home.iter().any(|p| p.widget == *w)) {
                    let add = edit(move |c| c.home.push(Placed { widget: w, size: 1 }));
                    let row = Row::new(w.label()).sub("Off").rank(None);
                    rows.push(Entry { lead: Some(add.clone()), ..entry(row, Act::Edit(add)) });
                }
                const STATS: [(Stat, &str); 5] = [
                    (Stat::TodayPages, "Pages today"),
                    (Stat::TodayDuration, "Time today"),
                    (Stat::Streak, "Day streak"),
                    (Stat::WeekPages, "Pages this week"),
                    (Stat::WeekDuration, "Time this week"),
                ];
                for (stat, name) in STATS {
                    let on = c.stats.contains(&stat);
                    rows.push(toggle(name, "In reading stats, three at most", on, move |c| {
                        if c.stats.contains(&stat) {
                            c.stats.retain(|s| *s != stat);
                        } else if c.stats.len() < 3 {
                            c.stats.push(stat);
                        }
                    }));
                }
                rows
            }
            Place::Presets => {
                let mut rows = vec![entry(
                    Row::new("Save this Home as a preset").icon(Icon::Pin).chevron(),
                    Act::Ask(Name::Preset),
                )];
                for (i, p) in c.presets.iter().enumerate() {
                    let row = Row::new(&*p.name).sub("Tap to use, tap the circle to delete").rank(Some(i + 1));
                    let home = p.home.clone();
                    let used = Act::Edit(edit(move |c| c.home = home.clone()));
                    let drop = edit(move |c| {
                        c.presets.remove(i);
                    });
                    rows.push(Entry { lead: Some(drop), ..entry(row, used) });
                }
                rows
            }
            Place::Goals => {
                let g = c.goals;
                vec![
                    small("Pages a week", "", g.week_pages, "off", 25, 9999, |c, v| c.goals.week_pages = v),
                    small("Minutes a week", "", g.week_mins, "off", 30, 9999, |c, v| c.goals.week_mins = v),
                    small("Pages a month", "", g.month_pages, "off", 100, 99_999, |c, v| c.goals.month_pages = v),
                    small("Minutes a month", "", g.month_mins, "off", 60, 40_000, |c, v| c.goals.month_mins = v),
                    small("Books a month", "", g.month_books, "off", 1, 99, |c, v| c.goals.month_books = v),
                    small("Pages a year", "", g.year_pages, "off", 500, 999_999, |c, v| c.goals.year_pages = v),
                    small("Minutes a year", "", g.year_mins, "off", 600, 500_000, |c, v| c.goals.year_mins = v),
                    small("Books a year", "", g.year_books, "off", 1, 999, |c, v| c.goals.year_books = v),
                ]
            }
            Place::Strip => {
                let mut rows = vec![go("Add books from…", "Up to seven", Icon::ZoomIn, Place::PickSource(true))];
                let n = c.strip.len();
                for (i, source) in c.strip.iter().enumerate() {
                    let drop = edit(move |c| {
                        c.strip.remove(i);
                    });
                    rows.push(listed(
                        Row::new(source.label()),
                        Act::None,
                        i,
                        n,
                        |c, i, by| swap(&mut c.strip, i, by),
                        drop,
                    ));
                }
                rows
            }
            Place::PickSource(strip) => {
                let mut all = vec![Source::Recent];
                all.extend(["unread", "reading", "finished", "did-not-finish"].map(|k| Source::Status(k.into())));
                all.extend(Shelves::load(&self.store).0.into_iter().map(|c| Source::Collection(c.name)));
                let roots = self.store.library_folders();
                let index = self.index();
                let tree = crate::library::collections::Collections::from_index(index, &roots);
                let genres = crate::library::groups::Groups::build(index, &tree).genres;
                all.extend(genres.into_iter().map(|g| Source::Genre(g.key)));
                let mut folders: Vec<_> = tree.folders.keys().cloned().collect();
                folders.sort();
                all.extend(folders.into_iter().map(Source::Folder));
                let kind = |s: &Source| match s {
                    Source::Recent | Source::Status(_) => "",
                    Source::Collection(_) => "Collection",
                    Source::Genre(_) => "Genre",
                    Source::Folder(_) => "Folder",
                };
                let row = |s: Source| entry(noted(&s.label(), kind(&s)), Act::Source(strip, s));
                all.into_iter().filter(|s| !strip || !c.strip.contains(s)).map(row).collect()
            }
            Place::Status => {
                let slot = |i: usize, name: &str| {
                    let now = c.look.slots[i];
                    let at = now.and_then(|s| Slot::ALL.iter().position(|x| *x == s)).map_or(0, |p| p + 1);
                    let next = Slot::ALL.get(at).copied();
                    let set = Act::Edit(edit(move |c| c.look.slots[i] = next));
                    entry(Row::new(name).value(now.map_or("Nothing", Slot::label)), set)
                };
                vec![
                    toggle("Show the status line", "", c.look.status, |c| c.look.status = !c.look.status),
                    slot(0, "Left"),
                    slot(1, "Middle"),
                    slot(2, "Right"),
                    entry(noted("Your own text", &c.look.status_text).chevron(), Act::Ask(Name::StatusText)),
                ]
            }
            Place::Quotes => vec![
                toggle("Built-in quotes", "", c.quote_bundled, |c| c.quote_bundled = !c.quote_bundled),
                toggle("Your own quotes", "From ZenOS's quotes.lua", c.quote_own, |c| c.quote_own = !c.quote_own),
                toggle("Your highlights", "", c.quote_highlights, |c| c.quote_highlights = !c.quote_highlights),
                number("Largest size", "Points", format!("{}", c.quote_size), |c, by| c.quote_size += by as f32),
            ],
            Place::Library => vec![
                go("Formats to show", &hidden_note(&c), Icon::List, Place::Formats),
                go("Collections", "Make and delete them", Icon::Library, Place::Shelves),
                go("Layout", "Grid, list, covers and page counter", Icon::Layout, Place::Layout),
                go("Book details", "What a book's Details show", Icon::Info, Place::Details),
                {
                    let all = [None, Some("unread"), Some("reading"), Some("finished"), Some("did-not-finish")];
                    let at = all.iter().position(|k| *k == c.filter.as_deref()).unwrap_or(0);
                    let next = all[(at + 1) % all.len()];
                    let now = c.filter.clone().map_or_else(|| "All".into(), |k| Source::Status(k).label());
                    let set = Act::Edit(edit(move |c| c.filter = next.map(str::to_owned)));
                    entry(Row::new("Show only").sub("In folders and All books").value(now), set)
                },
                toggle("Books of inner folders", "A folder lists everything inside it", c.flatten, |c| {
                    c.flatten = !c.flatten
                }),
                toggle("Double tap to open", "Helps with accidental touches", c.double_tap, |c| {
                    c.double_tap = !c.double_tap
                }),
                toggle("One tap opens the menu", "With Double tap to open", c.tap_menu, |c| c.tap_menu = !c.tap_menu),
                toggle("New books are To read", "Unread books join that collection", c.new_to_read, |c| {
                    c.new_to_read = !c.new_to_read;
                }),
                go("Badges", "Marks on covers", Icon::Bookmark, Place::Badges),
                toggle(
                    "A view for each place",
                    "Every folder and tab keeps its own look and sort",
                    c.view_per_tab,
                    |c| {
                        c.view_per_tab = !c.view_per_tab;
                    },
                ),
                toggle("Series as folders", "Books of one series share a tile in a folder", c.series_folders, |c| {
                    c.series_folders = !c.series_folders;
                }),
                go("Kindle Virtual Library", "Browse /var/local/cc.db & manage cache", Icon::Library, Place::KindleLib),
                page("Library folders", "Where books are looked for", PageId::LibraryFolders),
                page("Covers", "", PageId::Covers),
                page("Progress bars", "", PageId::ProgressBars),
                page("Catalogs", "Your OPDS servers", PageId::Catalogs),
                page("More library settings", "Series, formats and text files", PageId::Library),
            ],
            Place::KindleLib => vec![
                entry(
                    Row::new("Open Kindle Library")
                        .sub("Read-only browse of /var/local/cc.db; prepares KFX on first open")
                        .icon(Icon::Library)
                        .chevron(),
                    Act::Open(Do::View(Tab::KindleLibrary)),
                ),
                entry(
                    Row::new("Clear Kindle cache")
                        .sub("Deletes prepared EPUBs in zenverso/data/kindle-cache/")
                        .icon(Icon::Refresh),
                    Act::ClearKindleCache,
                ),
            ],
            Place::Formats => {
                let present = formats::present(self.index());
                if present.is_empty() {
                    return vec![entry(Row::new("No books found yet").dim(), Act::None)];
                }
                let row = |(kind, count): (usize, usize)| {
                    let (key, name, _) = formats::KINDS[kind];
                    let on = !c.hidden_formats.iter().any(|k| k == key);
                    let books = if count == 1 { "1 book".into() } else { format!("{count} books") };
                    toggle(name, &books, on, move |c| {
                        if on { c.hidden_formats.push(key.into()) } else { c.hidden_formats.retain(|k| k != key) }
                    })
                };
                present.into_iter().map(row).collect()
            }
            Place::Shelves => {
                let mut rows = vec![entry(
                    Row::new("New collection").icon(Icon::FolderPlus).chevron(),
                    Act::Ask(Name::Collection),
                )];
                for c in Shelves::load(&self.store).0 {
                    let fixed = FIXED.contains(&c.name.as_str());
                    let sub = format!("{} books{}", c.books.len(), if fixed { "" } else { " · tap to delete" });
                    let act = if fixed { Act::None } else { Act::DropCollection(c.name.clone()) };
                    rows.push(entry(Row::new(c.name).sub(sub).icon(Icon::Library), act));
                }
                rows
            }
            Place::Layout => {
                let l = &c.look;
                vec![
                    small("Covers across", "Upright", l.grid.0.into(), "automatic", 1, 8, |c, v| {
                        c.look.grid.0 = v as u8
                    }),
                    small("Covers down", "Upright", l.grid.1.into(), "automatic", 1, 6, |c, v| c.look.grid.1 = v as u8),
                    small("Covers across, sideways", "", l.grid_wide.0.into(), "automatic", 1, 10, |c, v| {
                        c.look.grid_wide.0 = v as u8
                    }),
                    small("Covers down, sideways", "", l.grid_wide.1.into(), "automatic", 1, 4, |c, v| {
                        c.look.grid_wide.1 = v as u8
                    }),
                    small("Rows in the list", "", l.list_rows.into(), "automatic", 1, 14, |c, v| {
                        c.look.list_rows = v as u8
                    }),
                    choice(
                        "Page counter",
                        "",
                        &[(Paging::Number, "Number"), (Paging::Dots, "Dots"), (Paging::Bar, "Bar")],
                        l.paging,
                        |c, v| c.look.paging = v,
                    ),
                    toggle("Round corners", "On covers", l.round_covers, |c| {
                        c.look.round_covers = !c.look.round_covers
                    }),
                    toggle("Pale finished books", "", l.dim_finished, |c| c.look.dim_finished = !c.look.dim_finished),
                    entry(
                        Row::new("Folder pictures")
                            .sub("Put cover.jpg in the folder, or its-name.jpg in zenverso/data/folder-covers"),
                        Act::None,
                    ),
                ]
            }
            Place::Details => DETAILS
                .into_iter()
                .map(|(key, name)| {
                    let on = !c.hidden_details.iter().any(|d| d == key);
                    toggle(name, "", on, move |c| {
                        if on { c.hidden_details.push(key.into()) } else { c.hidden_details.retain(|d| d != key) }
                    })
                })
                .collect(),
            Place::Badges => vec![
                toggle("Favorites", "A mark on books in Favorites", c.badge_favorite, |c| {
                    c.badge_favorite = !c.badge_favorite
                }),
                toggle("New books", "A mark on books never opened", c.badge_new, |c| c.badge_new = !c.badge_new),
                toggle("Changed files are new", "Until opened again", c.updated_new, |c| {
                    c.updated_new = !c.updated_new
                }),
                toggle("Page count", "On books opened before", c.look.badge_pages, |c| {
                    c.look.badge_pages = !c.look.badge_pages
                }),
                page("Series numbers and formats", "", PageId::Library),
            ],
            Place::Reader => vec![
                page("Text", "Font, size and spacing", PageId::Text),
                page("Page layout", "Margins, header and footer", PageId::PageLayout),
                go(
                    "Floating Dictionary",
                    &if c.floatdict.enabled {
                        format!("On · {} style", c.floatdict.style.label())
                    } else {
                        "Off".to_owned()
                    },
                    Icon::BookOpen,
                    Place::FloatDict,
                ),
                entry(
                    Row::new("Word Review & Flashcards")
                        .sub("Per-book saved vocabulary & study cards")
                        .icon(Icon::Bookmark)
                        .chevron(),
                    Act::Open(Do::View(Tab::WordReview)),
                ),
                go(
                    "Bookends overlays",
                    if c.bookends.enabled { "On · custom tokens, icons and progress bars" } else { "Off" },
                    Icon::Layout,
                    Place::Bookends,
                ),
                entry(
                    Row::new("X-Ray").sub("Spoiler-free character & timeline guide").icon(Icon::Search).chevron(),
                    Act::Open(Do::View(Tab::XRay)),
                ),
                go("Reader themes", "Page and text tones by day and at night", Icon::Moon, Place::Themes),
                choice(
                    "Swipe up opens",
                    "From the bottom edge",
                    &[(SwipeUp::Menu, "The menu"), (SwipeUp::Pages, "Pages"), (SwipeUp::Nothing, "Nothing")],
                    c.swipe_up,
                    |c, v| c.swipe_up = v,
                ),
                toggle("Comics flash at every page", "Cleaner pictures", c.comic_flash, |c| {
                    c.comic_flash = !c.comic_flash
                }),
                page("Page turns", "", PageId::Pages),
                page("Tap zones", "", PageId::TapZones),
                page("Highlights", "", PageId::Highlights),
                page("Dictionary and lookup", "", PageId::Lookup),
                page("Translate", "", PageId::Translate),
                page("Full refresh", "", PageId::Refresh),
                page("Progress sync", "", PageId::ProgressSync),
                page("More reading settings", "", PageId::Reading),
            ],
            Place::FloatDict => {
                let f = &c.floatdict;
                let hist_n = crate::zen::floatdict::LookupHistory::load(&self.store).words.len();
                let wr_n = crate::zen::word_review::WordReviewStore::load(&self.store).entries.len();
                vec![
                    toggle(
                        "Enable Floating Dictionary",
                        "Compact floating lookup card with cascade navigation & Word Review",
                        f.enabled,
                        |c| c.floatdict.enabled = !c.floatdict.enabled,
                    ),
                    entry(
                        Row::new("Word Review & Flashcards")
                            .sub(format!("{wr_n} saved word{}", if wr_n == 1 { "" } else { "s" }))
                            .icon(Icon::Bookmark)
                            .chevron(),
                        Act::Open(Do::View(Tab::WordReview)),
                    ),
                    go(
                        "Appearance",
                        &format!("{} · {}% height · {} pt", f.style.label(), f.card_height_pct, f.font_size_pt),
                        Icon::Layout,
                        Place::FloatDictAppearance,
                    ),
                    go(
                        "Buttons & context menu",
                        if f.smart_highlight {
                            "Smart Highlight on"
                        } else {
                            "Preview buttons, small menu & Smart Highlight"
                        },
                        Icon::ZenControls,
                        Place::FloatDictMenu,
                    ),
                    go(
                        "Word Review settings",
                        if f.word_review_on_open { f.word_review_source.label() } else { "Popup on open off" },
                        Icon::BookOpen,
                        Place::FloatDictReview,
                    ),
                    page("Dictionaries", "Order, sets & StarDict packs (native in-process FastDict)", PageId::Lookup),
                    entry(
                        Row::new("Clear lookup history")
                            .sub(format!("{hist_n} recent lookup{}", if hist_n == 1 { "" } else { "s" }))
                            .icon(Icon::Refresh),
                        Act::ClearFloatDictHistory,
                    ),
                ]
            }
            Place::FloatDictAppearance => {
                use crate::zen::floatdict::PopupStyle;
                let f = &c.floatdict;
                let next_style = f.style.next();
                let next_pos = f.position.toggle();
                let mut rows = vec![entry(
                    Row::new("Popup style").sub("Classic, Kobo, Kobo Compact, or Kindle").value(f.style.label()),
                    Act::Edit(edit(move |c| c.floatdict.style = next_style)),
                )];
                if f.style == PopupStyle::Kindle {
                    rows.push(toggle(
                        "Kindle tab icons",
                        "Show icon-only tabs in Kindle footer",
                        f.kindle_tab_icons,
                        |c| {
                            c.floatdict.kindle_tab_icons = !c.floatdict.kindle_tab_icons;
                        },
                    ));
                    rows.push(number("Kindle top bar height", "24 to 90", f.kindle_top_bar_h.to_string(), |c, by| {
                        c.floatdict.kindle_top_bar_h =
                            (i32::from(c.floatdict.kindle_top_bar_h) + by * 2).clamp(24, 90) as u8;
                    }));
                    rows.push(number(
                        "Kindle bottom bar height",
                        "26 to 96",
                        f.kindle_bottom_bar_h.to_string(),
                        |c, by| {
                            c.floatdict.kindle_bottom_bar_h =
                                (i32::from(c.floatdict.kindle_bottom_bar_h) + by * 2).clamp(26, 96) as u8;
                        },
                    ));
                }
                let pos_sub = if f.style == PopupStyle::Kindle {
                    "Kindle style always anchors to screen edge"
                } else {
                    "Near word hugs the selection; Screen edge pins to top/bottom"
                };
                rows.push(entry(
                    Row::new("Popup position").sub(pos_sub).value(f.effective_position().label()),
                    Act::Edit(edit(move |c| c.floatdict.position = next_pos)),
                ));
                rows.push(number(
                    "Card height",
                    "20% to 100% of screen (Close button appears at 85%+)",
                    format!("{}%", f.card_height_pct),
                    |c, by| {
                        c.floatdict.card_height_pct =
                            (i32::from(c.floatdict.card_height_pct) + by * 5).clamp(20, 100) as u8;
                    },
                ));
                rows.push(number(
                    "Popup font size",
                    "6 to 18 pt (default 9 pt)",
                    format!("{} pt", f.font_size_pt),
                    |c, by| c.floatdict.step_font_size(by as isize),
                ));
                rows.push(number("Border thickness", "0 to 10 px", format!("{} px", f.border_thickness), |c, by| {
                    c.floatdict.border_thickness = (i32::from(c.floatdict.border_thickness) + by).clamp(0, 10) as u8;
                }));
                rows.push(number(
                    "Border darkness",
                    "0% (white) to 100% (black)",
                    format!("{}%", f.border_darkness_pct),
                    |c, by| {
                        c.floatdict.border_darkness_pct =
                            (i32::from(c.floatdict.border_darkness_pct) + by * 10).clamp(0, 100) as u8;
                    },
                ));
                rows
            }
            Place::FloatDictMenu => {
                let f = &c.floatdict;
                vec![
                    go(
                        "Buttons shown in preview",
                        &format!("{} active · reorder, rename & change icons", f.visible_actions().len()),
                        Icon::ZenControls,
                        Place::FloatDictButtons,
                    ),
                    toggle(
                        "Enable small selection menu",
                        "Compact Highlight / Note / Save bar next to selections (disabled at 60%+ card height)",
                        f.small_menu_enabled,
                        |c| c.floatdict.small_menu_enabled = !c.floatdict.small_menu_enabled,
                    ),
                    go(
                        "Small menu buttons",
                        &format!(
                            "{} of {} active",
                            f.small_menu_buttons.len(),
                            crate::zen::floatdict::SMALL_MENU_MAX_BUTTONS
                        ),
                        Icon::List,
                        Place::FloatDictSmallMenu,
                    ),
                    toggle(
                        "Smart Highlight",
                        "Turn any 2+ word selection into an instant highlight with no popup",
                        f.smart_highlight,
                        |c| c.floatdict.smart_highlight = !c.floatdict.smart_highlight,
                    ),
                ]
            }
            Place::FloatDictButtons => {
                let order = c.floatdict.action_order.clone();
                let n = order.len();
                order
                    .into_iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let shown = c.floatdict.is_action_visible(a);
                        let lbl = c.floatdict.action_label(a);
                        let sub = if shown {
                            format!("Shown as \"{lbl}\" · tap to rename or change icon, circle to hide")
                        } else {
                            "Hidden · circle to show, tap to customize".to_owned()
                        };
                        let row = Row::new(a.label()).sub(sub).icon(c.floatdict.action_icon(a));
                        let toggle_vis = edit(move |c| c.floatdict.toggle_action(a));
                        let mut e = listed(
                            row,
                            Act::Go(Place::FloatDictButtonEdit(a)),
                            i,
                            n,
                            |c, i, by| swap(&mut c.floatdict.action_order, i, by),
                            toggle_vis,
                        );
                        if !shown {
                            e.row = e.row.rank(None);
                        }
                        e
                    })
                    .collect()
            }
            Place::FloatDictButtonEdit(a) => {
                let f = &c.floatdict;
                let shown = f.is_action_visible(a);
                let lbl = f.action_label(a);
                vec![
                    toggle("Show in preview card", "", shown, move |c| c.floatdict.toggle_action(a)),
                    entry(
                        Row::new("Button label")
                            .sub("Leave empty to restore default")
                            .value(lbl.to_owned())
                            .icon(Icon::Pencil)
                            .chevron(),
                        Act::Ask(Name::FloatActionLabel(a)),
                    ),
                    go(
                        "Button icon",
                        if f.action_icon_key(a).is_some() { "Custom icon" } else { "Default icon" },
                        f.action_icon(a),
                        Place::PickIcon(IconSlot::FloatAction(a)),
                    ),
                    entry(
                        Row::new("Reset label & icon").icon(Icon::Refresh),
                        Act::Edit(edit(move |c| {
                            c.floatdict.set_action_label(a, None);
                            c.floatdict.set_action_icon(a, None);
                        })),
                    ),
                ]
            }
            Place::FloatDictSmallMenu => {
                use crate::zen::floatdict::{SMALL_MENU_MAX_BUTTONS, SmallAction};
                let active = c.floatdict.small_menu_buttons.clone();
                let n = active.len();
                let mut rows = Vec::new();
                for (i, a) in active.iter().copied().enumerate() {
                    let drop = edit(move |c| c.floatdict.small_menu_buttons.retain(|x| *x != a));
                    let row = Row::new(a.label()).sub("Active · circle to remove").icon(a.icon());
                    rows.push(listed(
                        row,
                        Act::Edit(drop.clone()),
                        i,
                        n,
                        |c, i, by| swap(&mut c.floatdict.small_menu_buttons, i, by),
                        drop,
                    ));
                }
                for a in SmallAction::ALL.into_iter().filter(|a| !active.contains(a)) {
                    let add = edit(move |c| {
                        if !c.floatdict.small_menu_buttons.contains(&a)
                            && c.floatdict.small_menu_buttons.len() < SMALL_MENU_MAX_BUTTONS
                        {
                            c.floatdict.small_menu_buttons.push(a);
                        }
                    });
                    let sub = if active.len() >= SMALL_MENU_MAX_BUTTONS {
                        format!("Off (max {SMALL_MENU_MAX_BUTTONS} buttons)")
                    } else {
                        "Off · tap to add".to_owned()
                    };
                    let row = Row::new(a.label()).sub(sub).icon(a.icon()).rank(None);
                    rows.push(Entry { lead: Some(add.clone()), ..entry(row, Act::Edit(add)) });
                }
                rows
            }
            Place::FloatDictReview => {
                let f = &c.floatdict;
                let next_src = f.word_review_source.next();
                vec![
                    toggle(
                        "Review card on book open",
                        "Show one saved or random word when opening a book",
                        f.word_review_on_open,
                        |c| c.floatdict.word_review_on_open = !c.floatdict.word_review_on_open,
                    ),
                    entry(
                        Row::new("Review word source")
                            .sub("Only saved words shows nothing on books without saved words")
                            .value(f.word_review_source.label()),
                        Act::Edit(edit(move |c| c.floatdict.word_review_source = next_src)),
                    ),
                    toggle(
                        "Auto-save looked-up words",
                        "Automatically add every successful dictionary lookup to Word Review",
                        f.auto_save_lookups,
                        |c| c.floatdict.auto_save_lookups = !c.floatdict.auto_save_lookups,
                    ),
                ]
            }
            Place::Bookends => {
                use crate::zen::bookends::{self, PRESETS};
                let b = &c.bookends;
                let preset_idx = PRESETS.iter().position(|p| *p == b.preset).unwrap_or(0);
                let next_preset = PRESETS[(preset_idx + 1) % PRESETS.len()];
                let mut rows = vec![
                    toggle("Enable Bookends", "Custom tokens, icons and per-line progress bars", b.enabled, |c| {
                        c.bookends.enabled = !c.bookends.enabled;
                    }),
                    toggle(
                        "Replace stock reader bars",
                        "Hide Verso's default header/footer while Bookends is on",
                        b.replace_stock_bars,
                        |c| {
                            c.bookends.replace_stock_bars = !c.bookends.replace_stock_bars;
                        },
                    ),
                    entry(
                        Row::new("Preset").sub("Tap to cycle layout presets").value(b.preset.clone()),
                        Act::Edit(edit(move |c| {
                            c.bookends.preset = next_preset.to_owned();
                            c.bookends.lines = bookends::preset_lines(next_preset);
                        })),
                    ),
                ];
                for (i, line) in b.lines.iter().enumerate() {
                    let bar_note = if line.bar == bookends::BarMode::None {
                        String::new()
                    } else {
                        format!(" · bar: {}", line.bar.label())
                    };
                    let row = Row::new(format!("{}: {}", line.anchor.label(), line.format))
                        .sub(format!("{}pt{bar_note} · tap to edit format", line.size_pt))
                        .chevron();
                    rows.push(entry(row, Act::Ask(Name::BookendsLine(i))));
                    let next_bar = line.bar.next();
                    rows.push(entry(
                        Row::new(format!("{} progress bar", line.anchor.label())).value(line.bar.label()),
                        Act::Edit(edit(move |c| {
                            if let Some(l) = c.bookends.lines.get_mut(i) {
                                l.bar = next_bar;
                            }
                        })),
                    ));
                }
                rows.push(entry(
                    Row::new(
                        "Tokens: %title %author %chapter %c %t %pct %chap_left %time_left %clock %battery [icon=book]",
                    )
                    .dim(),
                    Act::None,
                ));
                rows
            }
            Place::Themes => {
                let tone = |name: &str, at: fn(&mut Config) -> &mut u8, now: u8| {
                    number(name, "0 is black, 100 is white", now.to_string(), move |c, by| {
                        let v = at(c);
                        *v = (i32::from(*v) + by * 5).clamp(0, 100) as u8;
                    })
                };
                let mut rows = Vec::new();
                let own = |t: ReaderTheme, i: Option<usize>, rows: &mut Vec<Entry>| {
                    for night in [false, true] {
                        let on = if night { c.themes.1 } else { c.themes.0 } == t.tone;
                        let sub = if night { "Use at night" } else { "Use by day" };
                        let row = Row::new(&*t.name).sub(sub);
                        let mut e = entry(if on { row.check() } else { row }, Act::Theme(night, t.clone()));
                        if let Some(i) = i.filter(|_| !night) {
                            e.row = Row::new(&*t.name).sub("Use by day, tap the circle to delete").rank(Some(i + 1));
                            e.lead = Some(edit(move |c| {
                                c.saved_themes.remove(i);
                            }));
                        }
                        rows.push(e);
                    }
                };
                let built = [("Paper", 88, 10), ("Soft gray", 75, 5), ("Charcoal", 18, 82)];
                for (name, paper, ink) in built {
                    let tone = crate::zen::Tone { paper, ink };
                    own(ReaderTheme { name: name.into(), tone, font: None }, None, &mut rows);
                }
                for (i, t) in c.saved_themes.iter().enumerate() {
                    own(t.clone(), Some(i), &mut rows);
                }
                rows.push(entry(
                    Row::new("Save the day's tones as a theme")
                        .sub("With the book font in use now")
                        .icon(Icon::Pin)
                        .chevron(),
                    Act::Ask(Name::Theme),
                ));
                let tones = vec![
                    tone("Page by day", |c| &mut c.themes.0.paper, c.themes.0.paper),
                    tone("Text by day", |c| &mut c.themes.0.ink, c.themes.0.ink),
                    tone("Page at night", |c| &mut c.themes.1.paper, c.themes.1.paper),
                    tone("Text at night", |c| &mut c.themes.1.ink, c.themes.1.ink),
                    entry(
                        Row::new("Back to plain black and white").icon(Icon::Refresh),
                        Act::Edit(edit(|c| c.themes = crate::zen::plain_themes())),
                    ),
                    page("Night mode", "", PageId::DarkMode),
                ];
                tones.into_iter().chain(rows).collect()
            }
            Place::Interface => {
                let custom_count = c.icon_override_count();
                let icon_sub = match custom_count {
                    0 => "Change the icon for any tab, control, or button".to_owned(),
                    1 => "1 custom button icon".to_owned(),
                    n => format!("{n} custom button icons"),
                };
                vec![
                    go("Tab bar", "Which tabs, and their order", Icon::Layout, Place::Tabs),
                    go("Controls", "The round buttons in the menu", Icon::ZenControls, Place::Buttons(Set::Controls)),
                    go("Launcher", "Buttons and folders", Icon::Launcher, Place::Buttons(Set::Launcher)),
                    go("Your shortcuts", "To a plugin, folder, genre or collection", Icon::Pin, Place::Shortcuts),
                    go("Button icons", &icon_sub, Icon::ZenTools, Place::ButtonIcons),
                    small(
                        "Wallpaper strength",
                        "zenverso/data/wallpaper.jpg or .png",
                        c.look.wallpaper.into(),
                        "off",
                        10,
                        100,
                        |c, v| c.look.wallpaper = v as u8,
                    ),
                    toggle("Lines behind the menu", "", c.look.hatch, |c| c.look.hatch = !c.look.hatch),
                    toggle("Mirror the menu's tabs", "For the left hand", c.look.mirrored, |c| {
                        c.look.mirrored = !c.look.mirrored
                    }),
                    toggle("Menu opens on the Launcher", "", c.look.launcher_first, |c| {
                        c.look.launcher_first = !c.look.launcher_first
                    }),
                    page("Interface font", "", PageId::InterfaceFont),
                    page("Language", "", PageId::Language),
                    page("Keyboard layouts", "", PageId::KeyboardLayouts),
                    entry(
                        Row::new("Custom SVG icons").sub(format!(
                            "Put .svg files in zenverso/data/icons, named as in ZenOS. {} in use",
                            IconRenderer::custom_count()
                        )),
                        Act::None,
                    ),
                    page("More interface settings", "", PageId::Interface),
                ]
            }
            Place::Tabs => {
                let n = c.tabs.len();
                let mut rows =
                    vec![toggle("Tab names", "Under the icons", c.tab_labels, |c| c.tab_labels = !c.tab_labels)];
                let starts: Vec<Tab> =
                    c.tabs.iter().copied().filter(|t| !matches!(t, Tab::Previous | Tab::Next)).collect();
                let at = starts.iter().position(|t| *t == c.start).unwrap_or(0);
                let next = starts[(at + 1) % starts.len()];
                rows.extend([
                    toggle("Tab icons", "", c.look.bar_icons, |c| c.look.bar_icons = !c.look.bar_icons),
                    choice(
                        "Icon size",
                        "",
                        &[(1, "Small"), (2, "Medium"), (3, "Large")],
                        c.look.bar_icon_size,
                        |c, v| c.look.bar_icon_size = v,
                    ),
                    choice(
                        "The open tab is",
                        "",
                        &[
                            (Active::Underline, "Underlined"),
                            (Active::Filled, "Filled"),
                            (Active::Outlined, "Outlined"),
                        ],
                        c.look.active,
                        |c, v| c.look.active = v,
                    ),
                    toggle("Line over the bar", "", c.look.bar_border, |c| c.look.bar_border = !c.look.bar_border),
                    entry(
                        Row::new("Start on").value(c.tab_label(starts[at])),
                        Act::Edit(edit(move |c| c.start = next)),
                    ),
                ]);
                for (i, tab) in c.tabs.iter().copied().enumerate() {
                    let sub =
                        if tab == Tab::Home { "Tap to change icon" } else { "Tap to change icon, circle to remove" };
                    let row = Row::new(c.tab_label(tab)).sub(sub).icon(c.tab_icon(tab));
                    let drop = edit(move |c| c.tabs.retain(|t| *t != tab));
                    let mut e = listed(
                        row,
                        Act::Go(Place::PickIcon(IconSlot::Button(Do::View(tab)))),
                        i,
                        n,
                        |c, i, by| swap(&mut c.tabs, i, by),
                        drop,
                    );
                    if tab == Tab::Home {
                        e.row = e.row.pinned(i + 1);
                        e.lead = None;
                    }
                    rows.push(e);
                }
                let own = (0..c.customs.len() as u8).map(Tab::Custom);
                for tab in Tab::ALL.into_iter().chain(own).filter(|t| !c.tabs.contains(t)) {
                    let add = edit(move |c| c.tabs.push(tab));
                    let row = Row::new(c.tab_label(tab)).sub("Off").icon(c.tab_icon(tab)).rank(None);
                    rows.push(Entry { lead: Some(add.clone()), ..entry(row, Act::Edit(add)) });
                }
                rows
            }
            Place::Buttons(set) => self.buttons(set),
            Place::Add(set) => {
                let now: Vec<Do> = match set {
                    Set::Controls => c.controls(&self.store),
                    Set::Launcher => c
                        .launcher
                        .iter()
                        .filter_map(|l| if let Launch::Button(d) = l { Some(*d) } else { None })
                        .collect(),
                    Set::Folder(i) => match c.launcher.get(i) {
                        Some(Launch::Folder { items, .. }) => items.clone(),
                        _ => Vec::new(),
                    },
                };
                let l10n = crate::i18n::L10n::default();
                let row = |d: Do| entry(Row::new(d.label(&c, l10n)).icon(c.icon(d)), Act::Add(set, d));
                Do::all(&c).into_iter().filter(|d| !now.contains(d)).map(row).collect()
            }
            Place::Shortcuts => {
                let mut rows = vec![
                    go("New: open a plugin", "", Icon::Plug, Place::PickPlugin),
                    go("New: do a KOReader action", "", Icon::ZenTools, Place::PickAction),
                    go("New: open a folder", "", Icon::Folder, Place::PickFolder),
                    go("New: open a genre", "", Icon::Tags, Place::PickGenre),
                    go("New: open a collection", "", Icon::Library, Place::PickCollection),
                ];
                for (i, custom) in c.customs.iter().enumerate() {
                    let i = i as u8;
                    let row = Row::new(&*custom.title)
                        .sub("Tap to rename, tap the circle to delete")
                        .rank(Some(usize::from(i) + 1));
                    let drop = edit(move |c| c.remove_custom(i));
                    rows.push(Entry { lead: Some(drop), ..entry(row, Act::Ask(Name::Shortcut(i))) });
                    let icon = c.tab_icon(Tab::Custom(i));
                    let row = Row::new(format!("Icon of {}", custom.title)).icon(icon).chevron();
                    rows.push(entry(row, Act::Go(Place::PickIcon(IconSlot::Button(Do::View(Tab::Custom(i)))))));
                }
                rows
            }
            Place::ButtonIcons => {
                let l10n = crate::i18n::L10n::default();
                let mut rows = Vec::new();
                let overrides = c.icon_override_count();
                if overrides > 0 {
                    rows.push(entry(
                        Row::new("Reset all button icons")
                            .sub(format!(
                                "Restore {overrides} customized icon{}",
                                if overrides == 1 { "" } else { "s" }
                            ))
                            .icon(Icon::Refresh),
                        Act::Edit(edit(Config::reset_all_button_icons)),
                    ));
                }
                for (i, (label, _)) in DRAWER_TABS.iter().enumerate() {
                    let mut row = Row::new(*label).icon(c.drawer_tab_icon(i)).chevron();
                    if c.drawer_tab_icon_key(i).is_some() {
                        row = row.value("Custom");
                    }
                    rows.push(entry(row, Act::Go(Place::PickIcon(IconSlot::DrawerTab(i)))));
                }
                for (i, launch) in c.launcher.iter().enumerate() {
                    if let Launch::Folder { title, icon, .. } = launch {
                        let mut row = Row::new(format!("Folder: {title}")).icon(folder_icon(icon.as_deref())).chevron();
                        if icon.is_some() {
                            row = row.value("Custom");
                        }
                        rows.push(entry(row, Act::Go(Place::PickIcon(IconSlot::Folder(i)))));
                    }
                }
                for d in Do::all(&c) {
                    let mut row = Row::new(d.label(&c, l10n)).icon(c.icon(d)).chevron();
                    if c.button_icon_key(d).is_some() {
                        row = row.value("Custom");
                    }
                    rows.push(entry(row, Act::Go(Place::PickIcon(IconSlot::Button(d)))));
                }
                rows
            }
            Place::PickIcon(slot) => {
                let (default_icon, current_key) = match slot {
                    IconSlot::Button(d) => (d.icon(), c.button_icon_key(d).map(str::to_owned)),
                    IconSlot::DrawerTab(i) => (
                        DRAWER_TABS.get(i).map_or(Icon::ZenMenu, |(_, ic)| *ic),
                        c.drawer_tab_icon_key(i).map(str::to_owned),
                    ),
                    IconSlot::Folder(i) => {
                        let key = match c.launcher.get(i) {
                            Some(Launch::Folder { icon, .. }) => icon.clone(),
                            _ => None,
                        };
                        (Icon::Folder, key)
                    }
                    IconSlot::FloatAction(a) => (a.default_icon(), c.floatdict.action_icon_key(a).map(str::to_owned)),
                };
                let set_icon = move |key: Option<&'static str>| {
                    edit(move |c: &mut Config| match slot {
                        IconSlot::Button(d) => c.set_button_icon(d, key),
                        IconSlot::DrawerTab(i) => c.set_drawer_tab_icon(i, key),
                        IconSlot::Folder(i) => {
                            if let Some(Launch::Folder { icon, .. }) = c.launcher.get_mut(i) {
                                *icon = key.map(str::to_owned);
                            }
                        }
                        IconSlot::FloatAction(a) => c.floatdict.set_action_icon(a, key),
                    })
                };
                let is_default = current_key.is_none()
                    && !matches!(
                        slot,
                        IconSlot::Button(Do::View(Tab::Custom(i)))
                            if c.customs.get(usize::from(i)).is_some_and(|cu| cu.icon != 0)
                    );
                let def_row = Row::new("Use default icon").icon(default_icon);
                let mut rows =
                    vec![entry(if is_default { def_row.check() } else { def_row }, Act::Edit(set_icon(None)))];
                for &(key, label, icon) in ICON_CHOICES {
                    let on = current_key.as_deref() == Some(key);
                    let row = Row::new(label).icon(icon);
                    rows.push(entry(if on { row.check() } else { row }, Act::Edit(set_icon(Some(key)))));
                }
                rows
            }
            Place::PickAction => {
                let all: Vec<_> = menu::actions(&self.store)
                    .into_iter()
                    .filter(|(id, title)| {
                        !crate::zen::plugins::is_native_port(id) && !crate::zen::plugins::is_native_port(title)
                    })
                    .map(|(id, title)| (title, Target::Action(id)))
                    .collect();
                picks(all, Icon::ZenTools)
            }
            Place::PickPlugin => {
                let menu = menu::load(&self.store);
                let mut found: Vec<(String, Target)> = menu
                    .iter()
                    .filter(|e| {
                        !e.plugin.is_empty()
                            && !crate::zen::plugins::is_native_port(&e.plugin)
                            && !crate::zen::plugins::is_native_port(&e.id)
                            && !crate::zen::plugins::is_native_port(&e.title)
                    })
                    .map(|e| (e.title.clone(), Target::Menu(e.id.clone())))
                    .collect();
                if found.is_empty() {
                    let installed = crate::zen::plugins::installed(&self.store).into_iter().filter(|p| p.enabled);
                    found.extend(installed.map(|p| (p.title, Target::Plugin(p.name))));
                }
                picks(found, Icon::Plug)
            }
            Place::PickFolder => {
                let roots = self.store.library_folders();
                let tree = crate::library::collections::Collections::from_index(self.index(), &roots);
                let mut found: Vec<_> = tree.folders.keys().cloned().collect();
                found.sort();
                let name = |p: &std::path::Path| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
                picks(found.into_iter().map(|p| (name(&p), Target::Folder(p))).collect(), Icon::Folder)
            }
            Place::PickGenre => {
                let roots = self.store.library_folders();
                let index = self.index();
                let tree = crate::library::collections::Collections::from_index(index, &roots);
                let groups = crate::library::groups::Groups::build(index, &tree);
                picks(groups.genres.into_iter().map(|g| (g.name, Target::Genre(g.key))).collect(), Icon::Tags)
            }
            Place::PickCollection => {
                let all = Shelves::load(&self.store).0;
                picks(all.into_iter().map(|c| (c.name.clone(), Target::Collection(c.name))).collect(), Icon::Library)
            }
            Place::General => vec![
                entry(
                    Row::new("Battery").sub("Level, drain and time left").icon(Icon::ZenSun).chevron(),
                    Act::Open(Do::Battery),
                ),
                small("Screenshot after", "Seconds", c.countdown.into(), "1", 1, 10, |c, v| {
                    c.countdown = v.max(1) as u8
                }),
                entry(
                    Row::new("Wi-Fi networks").sub("Choose, join or forget one").icon(Icon::ZenWifi).chevron(),
                    Act::Networks,
                ),
                page("Wi-Fi and transfer", "", PageId::Wifi),
                go("Light and night mode by the clock", schedule_note(&c), Icon::ZenSun, Place::Schedule),
                page("Screen and sleep", "", PageId::Display),
                go(
                    "Custom sleep screen",
                    if c.sleep_screen.enabled { c.sleep_screen.layout.label() } else { "Off" },
                    Icon::ZenSleep,
                    Place::SleepScreen,
                ),
                page("Sleep screen background", "", PageId::SleepScreen),
                page("Updates", "Look for a new ZenVerso", PageId::Updates),
                page("Help", "", PageId::Help),
                page("Advanced", "", PageId::Advanced),
            ],
            Place::SleepScreen => {
                use crate::zen::sleep_screen::{self, SleepSource};
                let s = &c.sleep_screen;
                let next_source = s.source.next();
                let next_order = s.order.toggle();
                let next_gen = s.pokedex_gen.next();
                let next_layout = s.layout.next();
                let poke_count = sleep_screen::pokedex_count(&self.store);
                let poke_sub = if self.pokedex_job.is_some() {
                    "Downloading greyscale 1,025-Pokémon pack (~37 MB)…".to_owned()
                } else if poke_count > 0 {
                    format!("{poke_count} greyscale PW5 plates ready · Tap to re-download")
                } else {
                    "Download all 1,025 Pokémon greyscale pack (~37 MB over Wi-Fi)".to_owned()
                };
                let folder_sub = if s.custom_folder.is_empty() {
                    "Choose a folder of PNG/JPG sleep images".to_owned()
                } else {
                    s.custom_folder.clone()
                };
                let mut rows = vec![
                    entry(
                        Row::new("Sleep background")
                            .sub("Tap to switch between cover, Pokédex, or custom folder")
                            .value(s.source.label()),
                        Act::Edit(edit(move |c| c.sleep_screen.source = next_source)),
                    ),
                    entry(
                        Row::new("Pokédex pack (All 1,025 Pokémon)").sub(poke_sub).icon(Icon::Portrait).chevron(),
                        Act::DownloadPokedex,
                    ),
                    entry(
                        Row::new("Pokédex region / generation").value(s.pokedex_gen.label()),
                        Act::Edit(edit(move |c| c.sleep_screen.pokedex_gen = next_gen)),
                    ),
                    entry(
                        Row::new("Image order").sub("Applies to Pokédex and custom folder").value(s.order.label()),
                        Act::Edit(edit(move |c| c.sleep_screen.order = next_order)),
                    ),
                    go("Custom image folder", &folder_sub, Icon::Folder, Place::PickSleepFolder),
                    toggle(
                        "Show overlay on Pokédex / custom art",
                        "Keep off for full-screen Pokédex plates",
                        s.overlay_on_art,
                        |c| c.sleep_screen.overlay_on_art = !c.sleep_screen.overlay_on_art,
                    ),
                    toggle(
                        "Enable custom sleep overlay",
                        "Draw cover info, stats and progress on suspend",
                        s.enabled,
                        |c| {
                            c.sleep_screen.enabled = !c.sleep_screen.enabled;
                        },
                    ),
                    entry(
                        Row::new("Overlay layout").value(s.layout.label()),
                        Act::Edit(edit(move |c| c.sleep_screen.layout = next_layout)),
                    ),
                    toggle("Show book title", "", s.show_title, |c| {
                        c.sleep_screen.show_title = !c.sleep_screen.show_title
                    }),
                    toggle("Show author", "", s.show_author, |c| {
                        c.sleep_screen.show_author = !c.sleep_screen.show_author
                    }),
                    toggle("Show reading progress bar", "", s.show_progress, |c| {
                        c.sleep_screen.show_progress = !c.sleep_screen.show_progress;
                    }),
                    toggle("Show reading stats & streak", "", s.show_stats, |c| {
                        c.sleep_screen.show_stats = !c.sleep_screen.show_stats;
                    }),
                    toggle("Show battery level", "", s.show_battery, |c| {
                        c.sleep_screen.show_battery = !c.sleep_screen.show_battery;
                    }),
                    toggle("Show clock", "", s.show_clock, |c| c.sleep_screen.show_clock = !c.sleep_screen.show_clock),
                    toggle("Dark banner", "Invert overlay colors", s.invert_banner, |c| {
                        c.sleep_screen.invert_banner = !c.sleep_screen.invert_banner;
                    }),
                    entry(
                        noted(
                            "Custom note",
                            if s.custom_note.is_empty() { "Tap to add a message" } else { &s.custom_note },
                        )
                        .chevron(),
                        Act::Ask(Name::SleepNote),
                    ),
                ];
                if s.source == SleepSource::Pokedex && poke_count == 0 {
                    rows[0].row = Row::new("Sleep background")
                        .sub("Download the Pokédex pack below to activate")
                        .value(s.source.label());
                }
                rows
            }
            Place::PickSleepFolder => {
                use crate::zen::sleep_screen::{self, SleepSource};
                let mut rows = vec![entry(
                    Row::new("Type custom folder path")
                        .sub("Relative to /mnt/us (e.g. screensavers/pokedex) or full path")
                        .icon(Icon::Folder)
                        .chevron(),
                    Act::Ask(Name::SleepFolder),
                )];
                for (folder, count) in sleep_screen::discover_image_folders(&self.store) {
                    let chosen = c.sleep_screen.custom_folder == folder && c.sleep_screen.source == SleepSource::Folder;
                    let f_clone = folder.clone();
                    let row = Row::new(folder).sub(format!("{count} images")).icon(Icon::Folder);
                    rows.push(entry(
                        if chosen { row.check() } else { row },
                        Act::Edit(edit(move |c| {
                            c.sleep_screen.custom_folder = f_clone.clone();
                            c.sleep_screen.source = SleepSource::Folder;
                        })),
                    ));
                }
                rows
            }
            Place::Schedule => {
                let s = &c.schedule;
                vec![
                    toggle("Night mode in the evening", "", s.night, |c| c.schedule.night = !c.schedule.night),
                    toggle("Brightness by the clock", "", s.brightness, |c| {
                        c.schedule.brightness = !c.schedule.brightness
                    }),
                    toggle("Warmth by the clock", "", s.warmth, |c| c.schedule.warmth = !c.schedule.warmth),
                    toggle("Follow night mode instead", "Evening light while night mode is on", s.with_dark, |c| {
                        c.schedule.with_dark = !c.schedule.with_dark
                    }),
                    number("Evening starts", "15 minutes a step", time(s.from), |c, by| {
                        later(&mut c.schedule.from, by)
                    }),
                    number("Evening ends", "15 minutes a step", time(s.until), |c, by| {
                        later(&mut c.schedule.until, by)
                    }),
                    level("Brightness by day", s.day.0, |c| &mut c.schedule.day.0),
                    level("Brightness in the evening", s.evening.0, |c| &mut c.schedule.evening.0),
                    level("Warmth by day", s.day.1, |c| &mut c.schedule.day.1),
                    level("Warmth in the evening", s.evening.1, |c| &mut c.schedule.evening.1),
                ]
            }
            Place::Lockdown => {
                let l = c.lockdown;
                vec![
                    entry(
                        Row::new("Turn Lockdown on now")
                            .sub("Hold its button in Controls to unlock")
                            .icon(Icon::SquareCheck),
                        Act::Open(Do::Lockdown),
                    ),
                    toggle("Lock settings", "Only Controls stays in the menu", l.settings, |c| {
                        c.lockdown.settings = !c.lockdown.settings
                    }),
                    toggle("Lock book menus", "Holding a book does nothing", l.context, |c| {
                        c.lockdown.context = !c.lockdown.context
                    }),
                    toggle("Buttons need a hold", "Taps on the round buttons do nothing", l.hold, |c| {
                        c.lockdown.hold = !c.lockdown.hold
                    }),
                    toggle("Lock the swipe up", "In a book", l.swipe, |c| c.lockdown.swipe = !c.lockdown.swipe),
                    toggle("Single words only", "No passages can be selected", l.passages, |c| {
                        c.lockdown.passages = !c.lockdown.passages
                    }),
                    toggle("Larger books", "Fewer, bigger covers and rows", l.magnify, |c| {
                        c.lockdown.magnify = !c.lockdown.magnify
                    }),
                    toggle("Lock lookups", "Holding a word does nothing", l.lookup, |c| {
                        c.lockdown.lookup = !c.lockdown.lookup
                    }),
                ]
            }
            Place::Extras => vec![
                toggle(
                    "Incognito",
                    "Books read stay out of History and statistics",
                    c.incognito,
                    Config::toggle_incognito,
                ),
                small("Incognito ends after", "Minutes", c.incognito_mins.into(), "never", 15, 720, |c, v| {
                    c.incognito_mins = v as u16
                }),
                go("Lockdown", "Hand the Kindle to someone else", Icon::SquareCheck, Place::Lockdown),
                entry(Row::new("Import, backup and restore").icon(Icon::FolderInput).chevron(), Act::Setup),
                page("Calibre", "", PageId::Calibre),
            ],
            Place::Search => {
                let words = self.field.value().trim().to_lowercase();
                if words.is_empty() {
                    return Vec::new();
                }
                let mut found = Vec::new();
                for place in Place::SEARCHED {
                    for mut e in self.rows(place) {
                        if e.row.label.to_lowercase().contains(&words) {
                            e.row = Row::new(e.row.label.clone()).sub(format!("In {}", place.title())).chevron();
                            if !matches!(e.act, Act::Page(_) | Act::Go(_) | Act::Setup | Act::Networks | Act::Plugins) {
                                e.act = Act::Go(place);
                            }
                            (e.lead, e.up, e.down) = (None, None, None);
                            found.push(e);
                        }
                    }
                }
                let l10n = crate::i18n::L10n::default();
                for id in PageId::ALL {
                    let title = id.title(l10n).into_owned();
                    let known = |e: &Entry| matches!(e.act, Act::Page(p) if p == id);
                    if title.to_lowercase().contains(&words) && !found.iter().any(known) {
                        found.push(page(&title, "", id));
                    }
                }
                found
            }
        }
    }
    fn buttons(&mut self, set: Set) -> Vec<Entry> {
        let l10n = crate::i18n::L10n::default();
        let c = self.config.clone();
        let mut rows = vec![go("Add a button", "", Icon::ZoomIn, Place::Add(set))];
        if set == Set::Launcher {
            rows.push(entry(Row::new("Add a folder").icon(Icon::FolderPlus).chevron(), Act::Ask(Name::Folder)));
            rows.push(entry(
                Row::new("Add a new row").sub("With a title over it, or a space for none").icon(Icon::List).chevron(),
                Act::Ask(Name::Break),
            ));
            rows.push(toggle("Books read last", "Under the buttons", c.launcher_books, |c| {
                c.launcher_books = !c.launcher_books
            }));
            rows.push(toggle(
                "Book covers",
                "Show cover thumbnails for Books read last (ZenOS style)",
                c.launcher_book_covers,
                |c| c.launcher_book_covers = !c.launcher_book_covers,
            ));
            let n = c.launcher.len();
            for (i, launch) in c.launcher.iter().enumerate() {
                let (row, act) = match launch {
                    Launch::Button(d) => (
                        Row::new(d.label(&c, l10n)).sub("Tap to change icon, circle to remove").icon(c.icon(*d)),
                        Act::Go(Place::PickIcon(IconSlot::Button(*d))),
                    ),
                    Launch::Break(title) => (Row::new(format!("— {title}")).sub("Starts a new row"), Act::None),
                    Launch::Folder { title, items, icon } => (
                        Row::new(&**title)
                            .sub(format!("{} buttons, tap to open", items.len()))
                            .icon(folder_icon(icon.as_deref())),
                        Act::Go(Place::Buttons(Set::Folder(i))),
                    ),
                };
                let drop = edit(move |c| {
                    c.launcher.remove(i);
                });
                rows.push(listed(row, act, i, n, |c, i, by| swap(&mut c.launcher, i, by), drop));
            }
            return rows;
        }
        if let Set::Folder(i) = set {
            let icon = match c.launcher.get(i) {
                Some(Launch::Folder { icon, .. }) => folder_icon(icon.as_deref()),
                _ => Icon::Folder,
            };
            rows.push(go(
                "Folder icon",
                "Tap to choose an icon for this folder",
                icon,
                Place::PickIcon(IconSlot::Folder(i)),
            ));
        }
        if set == Set::Controls {
            rows.push(toggle("Names under the buttons", "", c.look.button_labels, |c| {
                c.look.button_labels = !c.look.button_labels
            }));
            rows.push(toggle("Light slider", "", c.look.light_slider, |c| c.look.light_slider = !c.look.light_slider));
        }
        let all = match set {
            Set::Folder(i) => match c.launcher.get(i) {
                Some(Launch::Folder { items, .. }) => items.clone(),
                _ => Vec::new(),
            },
            _ => {
                let all = c.controls(&self.store);
                // From here on they are kept here, not in Verso's drawer list.
                if c.controls.is_none() {
                    let chosen = all.clone();
                    self.config = Config::update(&self.store, |c| c.controls = Some(chosen));
                }
                all
            }
        };
        let n = all.len();
        for (i, d) in all.into_iter().enumerate() {
            let shift = move |c: &mut Config, i: usize, by: isize| {
                if let Some(list) = buttons(c, set) {
                    swap(list, i, by);
                }
            };
            let drop = edit(move |c| {
                if let Some(list) = buttons(c, set)
                    && i < list.len()
                {
                    list.remove(i);
                }
            });
            rows.push(listed(
                Row::new(d.label(&c, l10n)).sub("Tap to change icon, circle to remove").icon(c.icon(d)),
                Act::Go(Place::PickIcon(IconSlot::Button(d))),
                i,
                n,
                shift,
                drop,
            ));
        }
        rows
    }

    fn update(&mut self, t: &Theme, change: impl FnOnce(&mut Config)) {
        self.config = Config::update(&self.store, change);
        self.show(t, false);
    }
    fn back(&mut self, t: &Theme) -> bool {
        if self.asking.take().is_none() && self.path.len() > 1 {
            self.path.pop();
        } else if self.path.len() <= 1 && !self.keyboard.visible {
            return false;
        }
        self.show(t, true);
        true
    }
    fn act(&mut self, act: Act, cx: &mut EventCx) -> Action {
        let t = cx.theme;
        let (store, waker) = (self.store.clone(), self.waker.clone());
        match act {
            Act::None => {}
            Act::Go(place) => {
                if place == Place::Search {
                    self.field = TextField::new("What to change");
                    self.field.focused = true;
                    self.keyboard.set_submit("Search");
                } else if self.place() == Place::Search {
                    self.path.pop();
                }
                self.path.push(place);
                self.show(t, true);
            }
            Act::Page(page) => return Action::OpenSettings(Some(page)),
            Act::Edit(change) => {
                if self.place() == Place::Tabs && self.config.tabs.len() >= MAX_TABS {
                    let before = self.config.tabs.len();
                    let mut after = self.config.clone();
                    change(&mut after);
                    if after.tabs.len() > before {
                        cx.toast(format!("The bar holds {MAX_TABS} tabs. Take one out first."), None);
                        return Action::None;
                    }
                }
                self.update(t, |c| change(c));
            }
            Act::Add(set, d) => {
                self.path.pop();
                self.update(t, |c| match set {
                    Set::Launcher => c.launcher.push(Launch::Button(d)),
                    set => {
                        if let Some(list) = buttons(c, set) {
                            list.push(d);
                        }
                    }
                });
                self.show(t, true);
            }
            Act::Shortcut(custom) => {
                self.path.pop();
                self.update(t, |c| c.customs.push(custom));
                self.show(t, true);
                cx.toast("Made. Add it in Tab bar, Controls or Launcher.", Some(Icon::Check));
            }
            Act::Source(strip, source) => {
                self.path.pop();
                self.update(t, |c| if strip { c.strip.push(source) } else { c.featured = source });
                self.show(t, true);
            }
            Act::Theme(night, theme) => {
                if let Some(font) = theme.font.clone()
                    && let Err(e) = store.update_settings(|s| s.typography.font = font)
                {
                    log::warn!("saving the theme's font: {e:#}");
                }
                self.update(t, |c| if night { c.themes.1 = theme.tone } else { c.themes.0 = theme.tone });
            }
            Act::Ask(name) => {
                self.field = TextField::new("Name");
                self.field.focused = true;
                if let Name::Shortcut(i) = name
                    && let Some(c) = self.config.customs.get(usize::from(i))
                {
                    self.field.edit(&TextInput::Insert(c.title.clone()));
                }
                if name == Name::StatusText {
                    self.field.edit(&TextInput::Insert(self.config.look.status_text.clone()));
                }
                if let Name::BookendsLine(i) = name
                    && let Some(line) = self.config.bookends.lines.get(i)
                {
                    self.field.edit(&TextInput::Insert(line.format.clone()));
                }
                if name == Name::SleepNote {
                    self.field.edit(&TextInput::Insert(self.config.sleep_screen.custom_note.clone()));
                }
                if name == Name::SleepFolder {
                    self.field.edit(&TextInput::Insert(self.config.sleep_screen.custom_folder.clone()));
                }
                if let Name::FloatActionLabel(a) = name {
                    self.field.edit(&TextInput::Insert(self.config.floatdict.action_label(a).to_string()));
                }
                self.keyboard.set_submit("Save");
                self.asking = Some(name);
                self.show(t, true);
            }
            Act::DropCollection(name) => {
                let mut shelves = Shelves::load(&store);
                shelves.0.retain(|c| c.name != name);
                shelves.save(&store.root());
                self.show(t, false);
                cx.toast(format!("Deleted {name}. Its books stay in the library."), None);
            }
            Act::ClearKindleCache => match crate::zen::kindle_lib::clear_cache(&store) {
                Ok(n) => cx.toast(format!("Cleared {n} cached Kindle files"), Some(Icon::Check)),
                Err(e) => cx.toast(format!("Couldn't clear cache: {e:#}"), None),
            },
            Act::ClearFloatDictHistory => {
                crate::zen::floatdict::LookupHistory::clear(&store);
                self.show(t, false);
                cx.toast("Cleared lookup history", Some(Icon::Check));
            }
            Act::DownloadPokedex => {
                if self.pokedex_job.is_some() {
                    cx.toast("Pokédex download already in progress…", None);
                    return Action::None;
                }
                cx.toast("Downloading Pokédex (All 1,025 Pokémon, ~37 MB)…", None);
                let wifi = store.wifi();
                let dl_store = store.clone();
                self.pokedex_job = Some(Job::start(&waker, move || {
                    let hold = wifi.hold("pokedex");
                    let _ = hold.wait_connected(std::time::Duration::from_secs(25));
                    let _ = crate::platform::awake::postpone_sleep();
                    crate::zen::sleep_screen::download_pokedex_pack(&dl_store)
                }));
                self.show(t, false);
            }
            Act::Open(what) => return Action::Run(what),
            Act::Setup => return Action::Push(Box::new(setup::Setup::new(t, self.screen, store, waker))),
            Act::Plugins => return Action::Push(Box::new(plugins::Plugins::new(t, self.screen, store, waker))),
            Act::Networks => return Action::Push(Box::new(networks::Networks::new(t, self.screen, store, waker))),
        }
        Action::None
    }
    fn named(&mut self, name: Name, text: String, cx: &mut EventCx) {
        self.asking = None;
        match name {
            Name::Collection => {
                let mut shelves = Shelves::load(&self.store);
                if shelves.0.iter().any(|c| c.name == text) {
                    cx.toast("There is one with that name already", None);
                } else {
                    shelves.0.push(Collection { name: text, books: Vec::new() });
                    shelves.save(&self.store.root());
                }
            }
            name => {
                let font = self.store.settings().typography.font;
                self.config = Config::update(&self.store, |c| match name {
                    Name::Break => c.launcher.push(Launch::Break(text)),
                    Name::StatusText => c.look.status_text = text,
                    Name::BookendsLine(i) => {
                        if let Some(line) = c.bookends.lines.get_mut(i) {
                            line.format = text;
                        }
                    }
                    Name::SleepNote => c.sleep_screen.custom_note = text,
                    Name::SleepFolder => {
                        c.sleep_screen.custom_folder = text;
                        c.sleep_screen.source = crate::zen::sleep_screen::SleepSource::Folder;
                    }
                    Name::Theme => c.saved_themes.push(ReaderTheme { name: text, tone: c.themes.0, font: Some(font) }),
                    Name::Preset => {
                        let home = c.home.clone();
                        c.presets.retain(|p| p.name != text);
                        c.presets.push(Preset { name: text, home });
                    }
                    Name::Folder => c.launcher.push(Launch::Folder { title: text, items: Vec::new(), icon: None }),
                    Name::Shortcut(i) => {
                        if let Some(custom) = c.customs.get_mut(usize::from(i)) {
                            custom.title = text;
                        }
                    }
                    Name::FloatActionLabel(a) => c.floatdict.set_action_label(a, Some(&text)),
                    Name::Collection => {}
                });
            }
        }
        self.show(cx.theme, true);
    }
}
fn picks(found: Vec<(String, Target)>, icon: Icon) -> Vec<Entry> {
    if found.is_empty() {
        return vec![entry(Row::new("Nothing to choose from yet").dim(), Act::None)];
    }
    found
        .into_iter()
        .map(|(title, target)| {
            entry(Row::new(&*title).icon(icon), Act::Shortcut(Custom { title: title.clone(), target, icon: 0 }))
        })
        .collect()
}
fn level(name: &str, value: u8, at: fn(&mut Config) -> &mut u8) -> Entry {
    number(name, "0 to 24", value.to_string(), move |c, by| {
        let v = at(c);
        *v = (i32::from(*v) + by).clamp(0, 24) as u8;
    })
}
fn hidden_note(c: &Config) -> String {
    match c.hidden_formats.len() {
        0 => "Every format shows".into(),
        1 => "1 format hidden".into(),
        n => format!("{n} formats hidden"),
    }
}
fn schedule_note(c: &Config) -> &'static str {
    if c.schedule.on() { "On" } else { "Off" }
}

impl Screen for Settings {
    fn name(&self) -> &'static str {
        "ZenSettings"
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if self.place() == Place::Root {
            self.search.draw(cx);
        }
        if self.keyboard.visible || self.place() == Place::Search {
            self.field.draw(cx);
        }
        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.place() == Place::Root && !self.keyboard.visible && self.search.on_gesture(&g) {
            return self.act(Act::Go(Place::Search), cx);
        }
        if self.page.top.on_gesture(&g) {
            self.keyboard.visible &= self.asking.is_some() || self.path.len() > 1;
            return if self.back(cx.theme) { Action::None } else { Action::Pop };
        }
        if self.place() == Place::Search && self.field.on_gesture(&g) {
            self.keyboard.visible = true;
            return Action::None;
        }
        if self.keyboard.visible {
            if let Some(input) = self.keyboard.on_gesture(&g, cx.theme) {
                self.on_text_input(&input, cx);
            }
            return Action::None;
        }
        let Some(event) = self.page.on_gesture(&g, cx) else { return Action::None };
        let of = |i: usize| self.entries.get(i);
        let act = match event {
            ListEvent::Tapped(i) => of(i).map(|e| e.act.clone()),
            ListEvent::Lead(i) => of(i).and_then(|e| e.lead.clone()).map(Act::Edit),
            ListEvent::Up(i) => of(i).and_then(|e| e.up.clone()).map(Act::Edit),
            ListEvent::Down(i) => of(i).and_then(|e| e.down.clone()).map(Act::Edit),
            ListEvent::LongPressed(_) => None,
        };
        self.act(act.unwrap_or(Act::None), cx)
    }
    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if !self.keyboard.visible {
            return false;
        }
        cx.redraw();
        if !matches!(input, TextInput::Submit) {
            self.field.edit(input);
            return true;
        }
        let text = self.field.value().trim().to_owned();
        match self.asking {
            Some(name)
                if !text.is_empty()
                    || matches!(name, Name::Break | Name::StatusText | Name::SleepNote | Name::FloatActionLabel(_)) =>
            {
                self.named(name, text, cx)
            }
            Some(_) => {}
            None => {
                self.show(cx.theme, false);
                self.keyboard.visible = false;
            }
        }
        true
    }
    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }
    fn on_background(&mut self, cx: &mut EventCx) {
        let Some(res) = self.pokedex_job.as_ref().and_then(Job::take) else { return };
        self.pokedex_job = None;
        match res {
            Ok(n) => {
                self.config = Config::update(&self.store, |c| {
                    c.sleep_screen.source = crate::zen::sleep_screen::SleepSource::Pokedex;
                });
                cx.toast(format!("Pokédex ready ({n} greyscale plates)"), Some(Icon::Check));
            }
            Err(e) => cx.toast(format!("Pokédex download failed: {}", failed(&e)), None),
        }
        self.show(cx.theme, false);
        cx.redraw();
    }
    fn busy(&self) -> bool {
        self.pokedex_job.is_some()
    }
    fn on_return(&mut self, cx: &mut EventCx) {
        self.config = Config::load(&self.store);
        self.show(cx.theme, false);
        cx.redraw();
    }
}
