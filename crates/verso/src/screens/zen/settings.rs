//! The settings window: ZenOS's sections in one full screen, with search.
//! A place in it (`Place`) is a list of rows built from `zen.json`; Verso's
//! own pages open over it.
use super::{Page, networks, plugins, setup};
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
use crate::zen::collections::{Collection, FAVORITES, Shelves};
use crate::zen::{
    Config, Custom, Do, Launch, MAX_TABS, Placed, Preset, SIZES, Stat, Tab, Target, Widget, formats, menu,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Root,
    Home,
    Presets,
    Quotes,
    Library,
    Formats,
    Shelves,
    Badges,
    Reader,
    Themes,
    Interface,
    Tabs,
    Buttons(Set),
    Add(Set),
    Shortcuts,
    /// Choosing what a new shortcut opens.
    PickPlugin,
    PickFolder,
    PickGenre,
    PickCollection,
    General,
    Schedule,
    Lockdown,
    Extras,
    Search,
}
impl Place {
    /// Those Search looks through.
    const SEARCHED: [Place; 16] = [
        Place::Root,
        Place::Home,
        Place::Presets,
        Place::Quotes,
        Place::Library,
        Place::Formats,
        Place::Shelves,
        Place::Badges,
        Place::Reader,
        Place::Themes,
        Place::Interface,
        Place::Tabs,
        Place::Shortcuts,
        Place::General,
        Place::Schedule,
        Place::Extras,
    ];
    fn title(self) -> &'static str {
        match self {
            Place::Root => "Settings",
            Place::Home => "Home",
            Place::Presets => "Home presets",
            Place::Quotes => "Quotes",
            Place::Library => "Library",
            Place::Formats => "Formats to show",
            Place::Shelves => "Collections",
            Place::Badges => "Badges",
            Place::Reader => "Reader",
            Place::Themes => "Reader themes",
            Place::Interface => "Interface",
            Place::Tabs => "Tab bar",
            Place::Buttons(Set::Controls) => "Controls",
            Place::Buttons(Set::Launcher) => "Launcher",
            Place::Buttons(Set::Folder(_)) => "Launcher folder",
            Place::Add(_) => "Add a button",
            Place::Shortcuts => "Your shortcuts",
            Place::PickPlugin => "Which plugin?",
            Place::PickFolder => "Which folder?",
            Place::PickGenre => "Which genre?",
            Place::PickCollection => "Which collection?",
            Place::General => "General",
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
    Ask(Name),
    DropCollection(String),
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
fn listed(row: Row, act: Act, i: usize, n: usize, shift: impl Fn(&mut Config, usize, isize) + Clone + 'static, drop: Edit) -> Entry {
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
    fn place(&self) -> Place {
        *self.path.last().unwrap_or(&Place::Root)
    }
    fn show(&mut self, t: &Theme, fresh: bool) {
        let place = self.place();
        let typing = place == Place::Search || self.asking.is_some();
        if fresh {
            let reserved = if typing { t.target + t.mm(5.0) } else { 0 };
            self.page = Page::new(t, self.screen, place.title(), reserved);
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
                entry(Row::new("KOReader").sub("Its plugins and its own menu").icon(Icon::Plug).chevron(), Act::Plugins),
                page("About", "Version and device", PageId::About),
            ],
            Place::Home => {
                let mut rows = vec![
                    go("Presets", "Save this Home and switch between several", Icon::Layout, Place::Presets),
                    go("Quotes", "Where they come from and their size", Icon::Highlighter, Place::Quotes),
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
                let mut rows = vec![entry(Row::new("Save this Home as a preset").icon(Icon::Pin).chevron(), Act::Ask(Name::Preset))];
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
            Place::Quotes => vec![
                toggle("Built-in quotes", "", c.quote_bundled, |c| c.quote_bundled = !c.quote_bundled),
                toggle("Your own quotes", "From ZenOS's quotes.lua", c.quote_own, |c| c.quote_own = !c.quote_own),
                toggle("Your highlights", "", c.quote_highlights, |c| c.quote_highlights = !c.quote_highlights),
                number("Largest size", "Points", format!("{}", c.quote_size), |c, by| c.quote_size += by as f32),
            ],
            Place::Library => vec![
                go("Formats to show", &hidden_note(&c), Icon::List, Place::Formats),
                go("Collections", "Make and delete them", Icon::Library, Place::Shelves),
                go("Badges", "Marks on covers", Icon::Bookmark, Place::Badges),
                toggle("A view for each tab", "Tiles, spines or list, remembered separately", c.view_per_tab, |c| {
                    c.view_per_tab = !c.view_per_tab;
                }),
                toggle("Series as folders", "Books of one series share a tile in a folder", c.series_folders, |c| {
                    c.series_folders = !c.series_folders;
                }),
                page("Library folders", "Where books are looked for", PageId::LibraryFolders),
                page("Covers", "", PageId::Covers),
                page("Progress bars", "", PageId::ProgressBars),
                page("Catalogs", "Your OPDS servers", PageId::Catalogs),
                page("More library settings", "Series, formats and text files", PageId::Library),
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
                let mut rows = vec![entry(Row::new("New collection").icon(Icon::FolderPlus).chevron(), Act::Ask(Name::Collection))];
                for c in Shelves::load(&self.store).0 {
                    let fixed = c.name == FAVORITES;
                    let sub = format!("{} books{}", c.books.len(), if fixed { "" } else { " · tap to delete" });
                    let act = if fixed { Act::None } else { Act::DropCollection(c.name.clone()) };
                    rows.push(entry(Row::new(c.name).sub(sub).icon(Icon::Library), act));
                }
                rows
            }
            Place::Badges => vec![
                toggle("Favorites", "A mark on books in Favorites", c.badge_favorite, |c| c.badge_favorite = !c.badge_favorite),
                toggle("New books", "A mark on books never opened", c.badge_new, |c| c.badge_new = !c.badge_new),
                page("Series numbers and formats", "", PageId::Library),
            ],
            Place::Reader => vec![
                page("Text", "Font, size and spacing", PageId::Text),
                page("Page layout", "Margins, header and footer", PageId::PageLayout),
                go("Reader themes", "Page and text tones by day and at night", Icon::Moon, Place::Themes),
                page("Page turns", "", PageId::Pages),
                page("Tap zones", "", PageId::TapZones),
                page("Highlights", "", PageId::Highlights),
                page("Dictionary and lookup", "", PageId::Lookup),
                page("Translate", "", PageId::Translate),
                page("Full refresh", "", PageId::Refresh),
                page("Progress sync", "", PageId::ProgressSync),
                page("More reading settings", "", PageId::Reading),
            ],
            Place::Themes => {
                let tone = |name: &str, at: fn(&mut Config) -> &mut u8, now: u8| {
                    number(name, "0 is black, 100 is white", now.to_string(), move |c, by| {
                        let v = at(c);
                        *v = (i32::from(*v) + by * 5).clamp(0, 100) as u8;
                    })
                };
                vec![
                    tone("Page by day", |c| &mut c.themes.0.paper, c.themes.0.paper),
                    tone("Text by day", |c| &mut c.themes.0.ink, c.themes.0.ink),
                    tone("Page at night", |c| &mut c.themes.1.paper, c.themes.1.paper),
                    tone("Text at night", |c| &mut c.themes.1.ink, c.themes.1.ink),
                    entry(Row::new("Back to plain black and white").icon(Icon::Refresh), Act::Edit(edit(|c| c.themes = crate::zen::plain_themes()))),
                    page("Night mode", "", PageId::DarkMode),
                ]
            }
            Place::Interface => vec![
                go("Tab bar", "Which tabs, and their order", Icon::Layout, Place::Tabs),
                go("Controls", "The round buttons in the menu", Icon::ZenControls, Place::Buttons(Set::Controls)),
                go("Launcher", "Buttons and folders", Icon::Launcher, Place::Buttons(Set::Launcher)),
                go("Your shortcuts", "To a plugin, folder, genre or collection", Icon::Pin, Place::Shortcuts),
                page("Interface font", "", PageId::InterfaceFont),
                page("Language", "", PageId::Language),
                page("Keyboard layouts", "", PageId::KeyboardLayouts),
                entry(
                    Row::new("Custom icons").sub(format!(
                        "Put .svg files in zenverso/data/icons, named as in ZenOS. {} in use",
                        IconRenderer::custom_count()
                    )),
                    Act::None,
                ),
                page("More interface settings", "", PageId::Interface),
            ],
            Place::Tabs => {
                let n = c.tabs.len();
                let mut rows = vec![toggle("Tab names", "Under the icons", c.tab_labels, |c| c.tab_labels = !c.tab_labels)];
                for (i, tab) in c.tabs.iter().copied().enumerate() {
                    let row = Row::new(c.tab_label(tab)).icon(tab.icon());
                    let drop = edit(move |c| c.tabs.retain(|t| *t != tab));
                    let mut e = listed(row, Act::None, i, n, |c, i, by| swap(&mut c.tabs, i, by), drop.clone());
                    if tab == Tab::Home {
                        e.row = e.row.pinned(i + 1);
                        e.lead = None;
                    } else {
                        e.act = Act::Edit(drop);
                    }
                    rows.push(e);
                }
                let own = (0..c.customs.len() as u8).map(Tab::Custom);
                for tab in Tab::ALL.into_iter().chain(own).filter(|t| !c.tabs.contains(t)) {
                    let add = edit(move |c| c.tabs.push(tab));
                    let row = Row::new(c.tab_label(tab)).sub("Off").icon(tab.icon()).rank(None);
                    rows.push(Entry { lead: Some(add.clone()), ..entry(row, Act::Edit(add)) });
                }
                rows
            }
            Place::Buttons(set) => self.buttons(set),
            Place::Add(set) => {
                let now: Vec<Do> = match set {
                    Set::Controls => c.controls(&self.store),
                    Set::Launcher => {
                        c.launcher.iter().filter_map(|l| if let Launch::Button(d) = l { Some(*d) } else { None }).collect()
                    }
                    Set::Folder(i) => match c.launcher.get(i) {
                        Some(Launch::Folder { items, .. }) => items.clone(),
                        _ => Vec::new(),
                    },
                };
                let l10n = crate::i18n::L10n::default();
                let row = |d: Do| entry(Row::new(d.label(&c, l10n)).icon(d.icon()), Act::Add(set, d));
                Do::all(&c).into_iter().filter(|d| !now.contains(d)).map(row).collect()
            }
            Place::Shortcuts => {
                let mut rows = vec![
                    go("New: open a plugin", "", Icon::Plug, Place::PickPlugin),
                    go("New: open a folder", "", Icon::Folder, Place::PickFolder),
                    go("New: open a genre", "", Icon::Tags, Place::PickGenre),
                    go("New: open a collection", "", Icon::Library, Place::PickCollection),
                ];
                for (i, custom) in c.customs.iter().enumerate() {
                    let i = i as u8;
                    let row = Row::new(&*custom.title).sub("Tap to rename, tap the circle to delete").rank(Some(usize::from(i) + 1));
                    let drop = edit(move |c| c.remove_custom(i));
                    rows.push(Entry { lead: Some(drop), ..entry(row, Act::Ask(Name::Shortcut(i))) });
                }
                rows
            }
            Place::PickPlugin => {
                let menu = menu::load(&self.store);
                let mut found: Vec<(String, Target)> = menu
                    .iter()
                    .filter(|e| !e.plugin.is_empty())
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
                entry(Row::new("Wi-Fi networks").sub("Choose, join or forget one").icon(Icon::ZenWifi).chevron(), Act::Networks),
                page("Wi-Fi and transfer", "", PageId::Wifi),
                go("Light and night mode by the clock", schedule_note(&c), Icon::ZenSun, Place::Schedule),
                page("Screen and sleep", "", PageId::Display),
                page("Sleep screen", "", PageId::SleepScreen),
                page("Updates", "Look for a new ZenVerso", PageId::Updates),
                page("Help", "", PageId::Help),
                page("Advanced", "", PageId::Advanced),
            ],
            Place::Schedule => {
                let s = &c.schedule;
                vec![
                    toggle("Night mode in the evening", "", s.night, |c| c.schedule.night = !c.schedule.night),
                    toggle("Brightness by the clock", "", s.brightness, |c| c.schedule.brightness = !c.schedule.brightness),
                    toggle("Warmth by the clock", "", s.warmth, |c| c.schedule.warmth = !c.schedule.warmth),
                    number("Evening starts", "15 minutes a step", time(s.from), |c, by| later(&mut c.schedule.from, by)),
                    number("Evening ends", "15 minutes a step", time(s.until), |c, by| later(&mut c.schedule.until, by)),
                    level("Brightness by day", s.day.0, |c| &mut c.schedule.day.0),
                    level("Brightness in the evening", s.evening.0, |c| &mut c.schedule.evening.0),
                    level("Warmth by day", s.day.1, |c| &mut c.schedule.day.1),
                    level("Warmth in the evening", s.evening.1, |c| &mut c.schedule.evening.1),
                ]
            }
            Place::Lockdown => {
                let l = c.lockdown;
                vec![
                    entry(Row::new("Turn Lockdown on now").sub("Hold its button in Controls to unlock").icon(Icon::SquareCheck), Act::Open(Do::Lockdown)),
                    toggle("Lock settings", "Only Controls stays in the menu", l.settings, |c| c.lockdown.settings = !c.lockdown.settings),
                    toggle("Lock book menus", "Holding a book does nothing", l.context, |c| c.lockdown.context = !c.lockdown.context),
                    toggle("Lock lookups", "Holding a word does nothing", l.lookup, |c| c.lockdown.lookup = !c.lockdown.lookup),
                ]
            }
            Place::Extras => vec![
                toggle("Incognito", "Books read stay out of History and statistics", c.incognito, |c| c.incognito = !c.incognito),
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
            rows.push(toggle("Books read last", "Under the buttons", c.launcher_books, |c| c.launcher_books = !c.launcher_books));
            let n = c.launcher.len();
            for (i, launch) in c.launcher.iter().enumerate() {
                let (row, act) = match launch {
                    Launch::Button(d) => (Row::new(d.label(&c, l10n)).icon(d.icon()), Act::None),
                    Launch::Folder { title, items } => (
                        Row::new(&**title).sub(format!("{} buttons, tap to open", items.len())).icon(Icon::Folder),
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
            rows.push(listed(Row::new(d.label(&c, l10n)).icon(d.icon()), Act::None, i, n, shift, drop));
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
            Act::Ask(name) => {
                self.field = TextField::new("Name");
                self.field.focused = true;
                if let Name::Shortcut(i) = name
                    && let Some(c) = self.config.customs.get(usize::from(i))
                {
                    self.field.edit(&TextInput::Insert(c.title.clone()));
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
                self.config = Config::update(&self.store, |c| match name {
                    Name::Preset => {
                        let home = c.home.clone();
                        c.presets.retain(|p| p.name != text);
                        c.presets.push(Preset { name: text, home });
                    }
                    Name::Folder => c.launcher.push(Launch::Folder { title: text, items: Vec::new() }),
                    Name::Shortcut(i) => {
                        if let Some(custom) = c.customs.get_mut(usize::from(i)) {
                            custom.title = text;
                        }
                    }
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
        .map(|(title, target)| entry(Row::new(&*title).icon(icon), Act::Shortcut(Custom { title: title.clone(), target })))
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
            Some(name) if !text.is_empty() => self.named(name, text, cx),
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
    fn on_return(&mut self, cx: &mut EventCx) {
        self.config = Config::load(&self.store);
        self.show(cx.theme, false);
        cx.redraw();
    }
}
