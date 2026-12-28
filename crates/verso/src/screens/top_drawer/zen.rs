//! ZenOS's look for the drawer: a row of nine tabs, with Controls (round
//! buttons and one slider for brightness and warmth) under the first and
//! plain lists under the others. Controls is the drawer itself, placed and
//! drawn differently: its tiles, sliders and rotation panel take their
//! touches in `input.rs`.
use super::*;
use crate::gfx::{TextStyle, Weight};
use crate::screens::settings::PageId;
use crate::store::Store;
use crate::ui::theme::INK3;
use crate::zen::menu::{self, Entry};
use crate::zen::{Config, Do, Launch, Tab, host, plugins};

/// Where a list entry leads when the drawer has no event of its own for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Home,
    /// Library, in one of its views.
    View(Tab),
    Search,
    LastBook,
    Rescan,
    Online,
    ZLibrary,
    AnnasArchive,
    BookBasket,
    XRay,
    WordReview,
    FloatDictSettings,
    FileSync,
    Manga,
    Bookends,
    SleepScreenSettings,
    Highlights,
    Stats,
    Plugins,
    /// The settings window.
    Settings,
    /// Its page of formats to show.
    Formats,
    Networks,
    /// The nth book in the Launcher.
    Recent(usize),
    /// `TopDrawer::entry(i)`.
    Entry(usize),
    /// KOReader's own screens: its file list, or one entry of its menu with
    /// the panel's title.
    Koreader,
    Menu(&'static str, &'static str),
    /// `TopDrawer::plugin(i)`.
    Plugin(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Do(DrawerEvent),
    Open(Sub),
    Tab(usize),
    Back,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sub {
    /// KOReader's More tools.
    More,
    /// A folder in the Launcher.
    Folder(usize),
    Views,
    Help,
    Exit,
}
#[derive(Clone, Debug)]
struct Item {
    label: String,
    act: Act,
    /// Shown as a round button (Launcher).
    icon: Option<Icon>,
    /// Only words over what follows.
    heading: bool,
    more: bool,
    check: Option<bool>,
    /// A line under it.
    ends: bool,
}
fn item(label: impl Into<String>, act: Act) -> Item {
    Item { label: label.into(), act, icon: None, heading: false, more: false, check: None, ends: false }
}
fn go(label: &str, go: Go) -> Item {
    item(label, Act::Do(DrawerEvent::Zen(go)))
}
fn page(label: &str, page: PageId) -> Item {
    item(label, Act::Do(DrawerEvent::OpenSettings(page))).more()
}
impl Item {
    fn more(mut self) -> Self {
        self.more = true;
        self
    }
    fn ends(mut self) -> Self {
        self.ends = true;
        self
    }
}

const TABS: [Icon; 9] = [
    Icon::ZenControls,
    Icon::Launcher,
    Icon::ZenFiles,
    Icon::ZenGear,
    Icon::ZenTools,
    Icon::ZenSearch,
    Icon::ZenMenu,
    Icon::ZenRing,
    Icon::ZenHome,
];
const CONTROLS: usize = 0;
const LAUNCHER: usize = 1;
const FILES: usize = 2;
const GEAR: usize = 3;
const TOOLS: usize = 4;
const SEARCH: usize = 5;
const MAIN: usize = 6;
const RING: usize = 7;
const HOME: usize = 8;
/// Books listed in the Launcher.
pub(crate) const RECENT: usize = 3;

/// KOReader's own order for Tools; other plugins follow by name.
const ORDER: [&str; 12] = [
    "readtimer",
    "storefront",
    "calibre",
    "exporter",
    "statistics",
    "cloudstorage",
    "movetoarchive",
    "wallabag",
    "newsdownloader",
    "texteditor",
    "profiles",
    "qrclipboard",
];
/// Part of KOReader's device or file list, which ZenVerso replaces: they add
/// nothing here.
const ELSEWHERE: [&str; 17] = [
    "autodim",
    "autostandby",
    "autosuspend",
    "autowarmth",
    "autofrontlight",
    "batterystat",
    "coverbrowser",
    "coverimage",
    "externalkeyboard",
    "gestures",
    "hello",
    "hotkeys",
    "keepalive",
    "opds",
    "SSH",
    "systemstat",
    "vocabbuilder",
];

const TAB_MM: f32 = 9.1;
const ROW_MM: f32 = 9.0;
const FOOT_MM: f32 = 8.6;
const ROWS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Tab(usize),
    Row(usize),
    /// `ZenMenu::controls[i]`.
    Control(usize),
    /// `ZenMenu::recent[i]` cover tile in the Launcher.
    Recent(usize),
    Previous,
    Next,
    Handle,
    Less,
    More,
    /// The switch: brightness (false) or warmth.
    Side(bool),
}

struct RecentBook {
    title: String,
    author: String,
    progress: u16,
    cover: Option<crate::library::covers::CoverImage>,
}

pub(super) struct ZenMenu {
    store: Store,
    tab: usize,
    sub: Option<Sub>,
    items: Vec<Item>,
    page: usize,
    /// Folder name and title, in the order Tools shows them.
    plugins: Option<Vec<(String, String)>>,
    pinned: Vec<(String, String)>,
    /// KOReader's menu, plugins in the places they have there.
    menu: Vec<Entry>,
    config: Config,
    /// Controls' buttons that this device has.
    controls: Vec<Do>,
    recent: Vec<RecentBook>,
    /// The book last opened and how far it is read.
    current: String,
    /// Lockdown leaves only Controls.
    locked: bool,
    pressed: Option<Hit>,
    /// The slider moves warmth.
    warm: bool,
    places: Vec<(Hit, Rect)>,
    level: Rect,
    text: TextStyle,
}

impl ZenMenu {
    fn load_plugins(&mut self) {
        if self.plugins.is_some() {
            return;
        }
        let pinned = &self.config.pinned;
        let mut all: Vec<_> = plugins::installed(&self.store)
            .into_iter()
            .filter(|p| p.enabled && !ELSEWHERE.contains(&p.name.as_str()) && !plugins::is_native_port(&p.name))
            .map(|p| (p.name, p.title))
            .collect();
        let place = |name: &str| ORDER.iter().position(|o| *o == name).unwrap_or(ORDER.len());
        all.sort_by_key(|(name, title)| (place(name), title.to_lowercase()));
        self.pinned = pinned
            .iter()
            .filter(|name| !plugins::is_native_port(name))
            .filter_map(|name| all.iter().find(|(n, _)| n == name).cloned())
            .collect();
        self.plugins = Some(all);
    }
    fn plugin(&self, name: &str) -> Option<usize> {
        self.plugins.as_ref()?.iter().position(|(n, _)| n == name)
    }

    /// KOReader's entries in `tab`, or in one menu inside it: those of its
    /// own that `own` knows, and every non-replaced plugin's.
    fn entries(&self, tab: &str, inside: Option<&str>, own: impl Fn(&Entry) -> Option<Item>) -> Vec<Item> {
        let here = |e: &&Entry| e.tab == tab && inside.map_or(e.inside != "more_tools", |m| e.inside == m);
        let from = |e: &Entry| {
            // Never show a second (KOReader Lua) instance of any natively ported plugin.
            if plugins::is_native_port(&e.plugin) || plugins::is_native_port(&e.id) || plugins::is_native_port(&e.title)
            {
                return None;
            }
            own(e).or_else(|| {
                let skip = matches!(tab, "setting" | "filemanager_settings") && ELSEWHERE.contains(&e.plugin.as_str());
                let at = self.menu.iter().position(|x| x == e)?;
                (!e.plugin.is_empty() && !skip).then(|| go(&e.title, Go::Entry(at)).more())
            })
        };
        self.menu.iter().filter(here).filter_map(from).collect()
    }
    fn list(&self, dark: bool, book: Option<&TopDrawerBook>) -> Vec<Item> {
        let koreader = host::koreader().is_some();
        let view = |tab: Tab| go(tab.label(), Go::View(tab));
        if let Some(sub) = self.sub {
            let (title, rows) = match sub {
                Sub::Views => (
                    "Library view",
                    std::iter::once(go("Folders", Go::View(Tab::Library)))
                        .chain(
                            [
                                Tab::Books,
                                Tab::Authors,
                                Tab::Series,
                                Tab::Genres,
                                Tab::Status,
                                Tab::Languages,
                                Tab::Collections,
                                Tab::History,
                                Tab::KindleLibrary,
                            ]
                            .map(view),
                        )
                        .collect(),
                ),
                Sub::Help => (
                    "Help",
                    vec![
                        page("User guide and gestures", PageId::Help).ends(),
                        item("Save a problem report", Act::Do(DrawerEvent::Report)),
                        page("About", PageId::About),
                    ],
                ),
                Sub::Exit => (
                    "Exit",
                    vec![
                        item("Sleep", Act::Do(DrawerEvent::Sleep)),
                        item("Restart ZenVerso", Act::Do(DrawerEvent::Restart)),
                        item("Exit to the Kindle", Act::Do(DrawerEvent::Exit)),
                    ],
                ),
                Sub::More => ("More tools", self.entries("tools", Some("more_tools"), |_| None)),
                Sub::Folder(_) => return Vec::new(),
            };
            return std::iter::once(item(format!("‹  {title}"), Act::Back).ends()).chain(rows).collect();
        }
        let mut rows = match self.tab {
            FILES => vec![
                item("Library view", Act::Open(Sub::Views)).more(),
                go("Formats to show", Go::Formats).more().ends(),
                go("Rescan the Kindle for books", Go::Rescan),
                page("Library folders", PageId::LibraryFolders),
                page("Covers", PageId::Covers),
                page("Progress bars", PageId::ProgressBars).ends(),
                go("FileSync (wireless file manager)", Go::FileSync),
                item("Send books over Wi-Fi", Act::Do(DrawerEvent::Transfer)),
            ],
            GEAR => vec![
                item("Frontlight", Act::Tab(CONTROLS)),
                Item { check: Some(dark), ..item("Night mode", Act::Do(DrawerEvent::DarkMode(!dark))) }.ends(),
                go("Wi-Fi networks", Go::Networks).more(),
                page("Network", PageId::Wifi),
                page("Screen", PageId::Display).ends(),
                page("Taps and gestures", PageId::TapZones),
                page("Navigation", PageId::Pages),
                page("Document", PageId::Reading).ends(),
                page("Language", PageId::Language),
                page("Device", PageId::Advanced),
            ],
            TOOLS => vec![
                go("BookBasket (IRCHighway)", Go::BookBasket).more(),
                go("X-Ray", Go::XRay).more(),
                go("Bookends", Go::Bookends).more(),
                go("Custom sleep screen", Go::SleepScreenSettings).more().ends(),
                go("Browse and install plugins", Go::Plugins),
            ],
            MAIN => vec![
                view(Tab::History),
                go("Open last document", Go::LastBook).ends(),
                view(Tab::Favorites),
                view(Tab::Collections),
                go("Bookmark browser", Go::Highlights).ends(),
                page("Update", PageId::Updates),
                item("Help", Act::Open(Sub::Help)).more().ends(),
                item("Exit", Act::Open(Sub::Exit)).more(),
            ],
            _ => Vec::new(),
        };
        // Verso does these itself.
        let native = |id: &str, title: &str| match id {
            "calibre" => Some(item(title, Act::Do(DrawerEvent::Calibre)).more()),
            "statistics" => Some(go(title, Go::Stats).more()),
            _ => None,
        };
        let at = |id: &str| self.menu.iter().position(|e| e.id == id);
        match self.tab {
            TOOLS if self.menu.is_empty() => {
                // KOReader hasn't been asked for its menu yet.
                for (i, (name, title)) in self.plugins.iter().flatten().enumerate() {
                    rows.push(native(name, title).unwrap_or_else(|| go(title, Go::Plugin(i)).more()));
                }
            }
            TOOLS => rows.extend(self.entries("tools", None, |e| match e.id.as_str() {
                "more_tools" => Some(item(&e.title, Act::Open(Sub::More)).more()),
                "cloud_storage" => Some(go(&e.title, Go::Entry(at(&e.id)?)).more()),
                id => native(id, &e.title),
            })),
            SEARCH => {
                if self.menu.is_empty() {
                    rows.push(page("Settings", PageId::Lookup));
                    rows.push(go("File search", Go::Search));
                    if koreader {
                        let ids = [
                            ("dictionary_lookup", "Dictionary lookup"),
                            ("vocabbuilder", "Vocabulary builder"),
                            ("wikipedia_lookup", "Wikipedia lookup"),
                            ("opds", "OPDS catalog"),
                        ];
                        rows.extend(ids.map(|(id, title)| go(title, Go::Menu(id, title))));
                    }
                } else {
                    rows = self.entries("search", None, |e| match e.id.as_str() {
                        "search_settings" => Some(page(&e.title, PageId::Lookup)),
                        "file_search" => Some(go(&e.title, Go::Search)),
                        "file_search_results" => None,
                        id if e.inside.is_empty() => Some(go(&e.title, Go::Entry(at(id)?))),
                        _ => None,
                    });
                }
                if book.is_some_and(|b| b.searchable) {
                    rows.insert(1.min(rows.len()), item("Search in this book", Act::Do(DrawerEvent::Search)));
                }
                rows.push(go("Find books online", Go::Online));
                rows.push(go("Z-Library", Go::ZLibrary));
                rows.push(go("Anna's Archive", Go::AnnasArchive));
                rows.push(go("IRCHighway (BookBasket)", Go::BookBasket));
                rows.push(go("Manga (Rakuyomi)", Go::Manga));
                rows.push(page("My catalogs", PageId::Catalogs));
            }
            FILES => rows.extend(self.entries("filemanager_settings", None, |_| None)),
            GEAR => rows.extend(self.entries("setting", None, |_| None)),
            MAIN => {
                let at = rows.len() - 3;
                rows.splice(at..at, self.entries("main", None, |_| None));
            }
            _ => {}
        }
        if self.tab == FILES && koreader {
            rows.push(go("Browse files", Go::Koreader));
        }
        rows
    }
    /// The Launcher: its buttons (or an open folder's), pinned plugins, then
    /// the last books read.
    fn launcher(&self, l10n: L10n, book: Option<&TopDrawerBook>) -> Vec<Item> {
        let button = |icon, item: Item| Item { icon: Some(icon), ..item };
        let heading = |text: &str| Item { heading: true, ..item(text, Act::Back) };
        let of = |d: Do| button(self.config.icon(d), item(d.label(&self.config, l10n), Act::Do(DrawerEvent::Do(d))));
        if let Some(Sub::Folder(i)) = self.sub
            && let Some(Launch::Folder { items, .. }) = self.config.launcher.get(i)
        {
            let back = button(Icon::ArrowLeft, item("Back", Act::Back));
            return std::iter::once(back).chain(items.iter().copied().map(of)).collect();
        }
        let mut all: Vec<Item> = self
            .config
            .launcher
            .iter()
            .enumerate()
            .map(|(i, launch)| match launch {
                Launch::Button(d) => of(*d),
                Launch::Break(title) => heading(title),
                Launch::Folder { title, icon, .. } => {
                    button(crate::zen::folder_icon(icon.as_deref()), item(title, Act::Open(Sub::Folder(i))))
                }
            })
            .collect();
        all.extend(
            self.pinned
                .iter()
                .filter_map(|(name, title)| Some(button(Icon::Pin, go(title, Go::Plugin(self.plugin(name)?))))),
        );
        if book.is_some() && !self.current.is_empty() {
            all.insert(0, heading(&self.current));
        }
        if !self.config.launcher_book_covers {
            all.extend(self.recent.iter().enumerate().map(|(i, b)| go(&b.title, Go::Recent(i))));
        }
        all
    }
    fn pages(&self) -> usize {
        self.items.len().div_ceil(ROWS).max(1)
    }
}

/// `n` round buttons in rows of at most five, the first row the longest.
fn buttons(t: &Theme, area: Rect, n: usize) -> (Vec<Rect>, i32) {
    let (h, gap) = (t.mm(17.0), t.mm(2.0));
    let per_row = if n <= 5 { n.max(1) } else { n.div_ceil(n.div_ceil(5)) };
    let w = area.w / per_row as i32;
    let cell = |i: usize| {
        let (row, column) = ((i / per_row) as i32, (i % per_row) as i32);
        Rect::new(area.x + column * w, area.y + row * (h + gap), w, h)
    };
    let rows = n.div_ceil(per_row) as i32;
    ((0..n).map(cell).collect(), rows * (h + gap) - gap)
}
fn draw_button(cx: &mut DrawCx, r: Rect, icon: Icon, label: &str, on: bool, pressed: bool, pending: bool) {
    let t = cx.theme;
    let radius = t.mm(5.5);
    let (x, y) = (r.center().x, r.y + radius);
    let dark = on != pressed;
    if dark {
        cx.canvas.fill_circle(x as f32, y as f32, radius as f32, INK);
    }
    cx.canvas.stroke_circle(x as f32, y as f32, radius as f32, t.border as f32, if pending { LINE } else { INK });
    let size = t.mm(5.4);
    let ink = if dark {
        PAPER
    } else if pending {
        INK3
    } else {
        INK
    };
    cx.icon(icon, Rect::new(x - size / 2, y - size / 2, size, size), size, ink);
    let text = Rect::new(r.x + 2, y + radius + t.mm(0.6), r.w - 4, t.mm(4.8));
    let style = crate::ui::widgets::button::shrink_to(cx.text, label, t.small, text.w, 0.75);
    cx.line(label, style, text, HAlign::Center);
    if pressed {
        cx.hint(r, RefreshMode::Fast);
    }
}

impl TopDrawer {
    pub fn with_zen(mut self, t: &Theme, store: Store) -> Self {
        let config = Config::load(&store);
        let home = store.home_summary();
        let current = home
            .as_ref()
            .and_then(|h| h.resume())
            .map_or_else(String::new, |e| format!("{} · {}%", e.book.metadata.title, (e.status.progress + 50) / 100));
        let thumb_w = t.mm(22.0).max(1) as u32;
        let thumb_h = (thumb_w * 3 / 2).max(1);
        let load_covers = config.launcher_book_covers;
        let recent = home.filter(|_| config.launcher_books).map_or_else(Vec::new, |home| {
            home.recents(RECENT)
                .iter()
                .map(|e| RecentBook {
                    title: e.book.metadata.title.clone(),
                    author: e.book.metadata.authors.clone(),
                    progress: ((e.status.progress + 50) / 100) as u16,
                    cover: if load_covers {
                        crate::library::covers::load_fitted(&store, &e.book.cover, thumb_w, thumb_h)
                    } else {
                        None
                    },
                })
                .collect()
        });
        let first = config.look.launcher_first;
        let locked = crate::zen::lockdown().is_some_and(|l| l.settings);
        let text = TextStyle::new(t.mm(3.75) as f32, Weight::Regular, crate::gfx::Family::Sans);
        self.zen = Some(ZenMenu {
            menu: menu::load(&store),
            config,
            controls: Vec::new(),
            recent,
            current,
            locked,
            tab: if first && !locked { LAUNCHER } else { CONTROLS },
            store,
            sub: None,
            items: Vec::new(),
            page: 0,
            plugins: None,
            pinned: Vec::new(),
            pressed: None,
            warm: false,
            places: Vec::new(),
            level: Rect::default(),
            text,
        });
        self.place(t);
        self
    }
    pub fn plugin(&self, i: usize) -> Option<(String, String)> {
        self.zen.as_ref()?.plugins.as_ref()?.get(i).cloned()
    }
    pub fn entry(&self, i: usize) -> Option<Entry> {
        self.zen.as_ref()?.menu.get(i).cloned()
    }
    /// What a touch changed without an event.
    pub(crate) fn zen_state(&self) -> impl PartialEq + use<> {
        self.zen.as_ref().map(|z| (z.pressed, z.tab, z.page, z.sub, z.warm))
    }

    /// Puts the open tab in the layout's place.
    pub(super) fn zen_place(&mut self, t: &Theme) {
        let kinds = self.tile_kinds();
        let Some(zen) = &mut self.zen else { return };
        zen.controls = zen.config.controls(&zen.store);
        zen.controls.retain(|d| !matches!(d, Do::Tile(tile) if !kinds.contains(tile)));
        if crate::zen::lockdown().is_some() && !zen.controls.contains(&Do::Lockdown) {
            zen.controls.push(Do::Lockdown);
        }
        let screen = self.screen;
        let tab_h = t.mm(TAB_MM);
        zen.places.clear();
        let n = TABS.len() as i32;
        for i in 0..TABS.len() {
            let at = if zen.config.look.mirrored { n - 1 - i as i32 } else { i as i32 };
            let (a, b) = (screen.w * at / n, screen.w * (at + 1) / n);
            if zen.locked && i != CONTROLS {
                continue;
            }
            zen.places.push((Hit::Tab(i), Rect::new(screen.x + a, screen.y, b - a, tab_h)));
        }
        if matches!(zen.tab, TOOLS | LAUNCHER) {
            zen.load_plugins();
        }
        let out = Rect::new(-4000, -4000, 1, 1);
        let m = t.mm(2.6);
        let area = Rect::new(screen.x + m, screen.y + tab_h, screen.w - 2 * m, screen.h - tab_h);
        let layout = &mut self.layout;
        layout.dividers.clear();
        layout.ssh_note = None;
        layout.status = Rect { h: t.mm(6.0), y: area.y + t.mm(1.0), ..area };
        for s in [&mut self.light, &mut self.warmth].into_iter().flatten() {
            s.place(out, t);
        }
        (self.switch_hits, self.auto_rect, self.auto_hit) = ([out; 2], None, out);
        (self.back, self.search) = (None, None);
        let mut y;
        if zen.tab == CONTROLS && self.rotation_open {
            y = area.y + t.mm(3.0);
            let h = RotationPanel::height(t, self.auto_rotate.is_some()).max(t.mm(30.0));
            let r = Rect { x: screen.x + t.margin, w: screen.w - 2 * t.margin, y, h };
            layout.tiles = vec![out; self.tiles.len()];
            self.rotation = RotationPanel::new(t, r, self.orientation, self.auto_rotate, self.l10n);
            y += h;
        } else if zen.tab == CONTROLS {
            y = layout.status.bottom() + t.mm(2.0);
            let (rects, h) = buttons(t, Rect { y, ..area }, zen.controls.len());
            layout.tiles = vec![out; self.tiles.len()];
            zen.places.extend(rects.into_iter().enumerate().map(|(i, r)| (Hit::Control(i), r)));
            y += h;
            let side = zen.warm && self.warmth.is_some();
            let has_warmth = self.warmth.is_some();
            let sliders = zen.config.look.light_slider;
            let slider = if side { self.warmth.as_mut() } else { self.light.as_mut() };
            if let Some(slider) = slider.filter(|_| sliders) {
                y += t.mm(3.0);
                let row = Rect::new(screen.x + t.margin, y, screen.w - 2 * t.margin, t.target);
                let switch_w = t.mm(22.0);
                let mut right = row.right();
                if has_warmth {
                    let half = Rect::new(right - switch_w, row.y, switch_w / 2, row.h);
                    zen.places.push((Hit::Side(false), half));
                    zen.places.push((Hit::Side(true), Rect { x: half.right(), ..half }));
                    right = half.x - t.mm(3.0);
                }
                if self.auto_button.is_some() && !side {
                    let r = Rect::new(right - t.mm(15.0), row.y + t.mm(1.2), t.mm(15.0), row.h - t.mm(2.4));
                    self.auto_rect = Some(r);
                    self.auto_hit = r.at_least(t.target, t.target);
                    right = r.x - t.mm(3.0);
                }
                zen.level = Rect { w: right - row.x, ..row };
                self.switch_hits[usize::from(side)] = zen.level;
                y += t.target + t.mm(1.0);
                let ends = Rect { y, w: t.target, ..row };
                zen.places.push((Hit::Less, ends));
                zen.places.push((Hit::More, Rect { x: row.right() - t.target, ..ends }));
                let x = ends.right() + t.mm(3.0);
                let h = t.mm(6.0);
                slider.place(Rect::new(x, ends.center().y - h / 2, row.right() - t.target - t.mm(3.0) - x, h), t);
                y += t.target;
            }
        } else if zen.tab == LAUNCHER {
            y = area.y + t.mm(4.0);
            zen.items = zen.launcher(self.l10n, self.book.as_ref());
            let mut i = 0;
            while i < zen.items.len() {
                // Buttons up to the next heading or row go together.
                let n = zen.items[i..].iter().take_while(|i| i.icon.is_some()).count();
                if n > 0 {
                    let (rects, h) = buttons(t, Rect { y, ..area }, n);
                    zen.places.extend(rects.into_iter().enumerate().map(|(k, r)| (Hit::Row(i + k), r)));
                    y += h + t.mm(2.0);
                    i += n;
                    continue;
                }
                let empty = zen.items[i].heading && zen.items[i].label.is_empty();
                let h = if empty { t.mm(1.0) } else { t.mm(ROW_MM) };
                zen.places.push((Hit::Row(i), Rect::new(area.x, y, area.w, h)));
                y += h;
                i += 1;
            }
            if zen.sub.is_none() && zen.config.launcher_book_covers && !zen.recent.is_empty() {
                let gap = t.mm(3.0);
                let count = zen.recent.len() as i32;
                let max_cover_w = t.mm(22.0);
                let cell_w = ((area.w - (count - 1) * gap) / count).min(t.mm(30.0));
                let cover_w = (cell_w - t.mm(2.0)).min(max_cover_w).max(t.mm(14.0));
                let cover_h = cover_w * 3 / 2;
                let label_h = t.mm(8.0);
                let card_h = cover_h + t.mm(1.2) + label_h;
                let total_w = count * cell_w + (count - 1) * gap;
                let start_x = area.center().x - total_w / 2;
                y += t.mm(2.0);
                for idx in 0..zen.recent.len() {
                    let x = start_x + idx as i32 * (cell_w + gap);
                    zen.places.push((Hit::Recent(idx), Rect::new(x, y, cell_w, card_h)));
                }
                y += card_h + t.mm(1.5);
            }
        } else {
            zen.items = zen.list(self.dark, self.book.as_ref());
            zen.page = zen.page.min(zen.pages() - 1);
            y = area.y;
            let row_h = t.mm(ROW_MM);
            // Every page is as tall as a full one, so the arrows stay put.
            let shown = if zen.pages() > 1 { ROWS } else { zen.items.len() };
            for i in 0..zen.items.len().saturating_sub(zen.page * ROWS).min(ROWS) {
                let r = Rect::new(area.x, y + i as i32 * row_h, area.w, row_h);
                zen.places.push((Hit::Row(zen.page * ROWS + i), r));
            }
            y += shown as i32 * row_h;
        }
        let foot = Rect { y, h: t.mm(FOOT_MM), ..screen };
        if zen.tab > LAUNCHER && zen.pages() > 1 {
            let next = Rect { x: area.right() - t.target, w: t.target, ..foot };
            zen.places.push((Hit::Next, next));
            zen.places.push((Hit::Previous, Rect { x: next.x - t.mm(24.0) - t.target, ..next }));
        }
        let w = t.mm(16.0);
        let handle = Rect::new(screen.center().x - w / 2, foot.y, w, foot.h);
        zen.places.push((Hit::Handle, handle));
        self.layout.handle = handle;
        self.layout.panel = Rect { h: (foot.bottom() - screen.y).min(screen.h), ..screen };
    }

    /// A touch on the tabs or a list. None leaves it to the rest of
    /// `on_gesture`: Controls' buttons and sliders, swipes that close, and
    /// touches below the drawer.
    pub(super) fn zen_gesture(&mut self, g: &Gesture) -> Option<Option<DrawerEvent>> {
        let zen = self.zen.as_mut()?;
        if let Gesture::Down(p) = *g {
            zen.pressed = zen.places.iter().find(|(_, r)| r.contains(p)).map(|(hit, _)| *hit);
            return zen.pressed.is_some().then_some(None);
        }
        if let Gesture::Swipe { dir, .. } = *g
            && zen.tab > LAUNCHER
            && !self.outside
            && matches!(dir, Direction::Left | Direction::Right)
        {
            let next = if dir == Direction::Left { zen.page + 1 } else { zen.page.saturating_sub(1) };
            (zen.page, zen.pressed) = (next.min(zen.pages() - 1), None);
            self.replace = true;
            return Some(None);
        }
        let hit = zen.pressed?;
        if let (Gesture::LongPress(_), Hit::Less) = (g, hit) {
            // Held, minus goes all the way.
            zen.pressed = None;
            let slider = if zen.warm && self.warmth.is_some() { &mut self.warmth } else { &mut self.light };
            slider.as_mut()?.value = 0.0;
            return Some(Some(DrawerEvent::Light(self.light_levels())));
        }
        let held = crate::zen::lockdown().is_some_and(|l| l.hold);
        if let (Gesture::LongPress(_), Hit::Control(i)) = (g, hit)
            && held
        {
            zen.pressed = None;
            return Some(match *zen.controls.get(i)? {
                Do::Lockdown => Some(DrawerEvent::Unlock),
                Do::Tile(tile) => self.activate(tile),
                other => Some(DrawerEvent::Do(other)),
            });
        }
        if let (Gesture::LongPress(_), Hit::Control(i)) = (g, hit) {
            zen.pressed = None;
            return Some(match zen.controls.get(i)? {
                Do::Lockdown if crate::zen::lockdown().is_some() => Some(DrawerEvent::Unlock),
                _ if zen.locked => None,
                Do::Tile(Tile::Wifi) | Do::Networks => Some(DrawerEvent::Zen(Go::Networks)),
                Do::Tile(tile) => tile.settings_page().map(DrawerEvent::OpenSettings),
                _ => Some(DrawerEvent::Zen(Go::Settings)),
            });
        }
        if !g.ends_touch() {
            return Some(None);
        }
        zen.pressed = None;
        if !matches!(g, Gesture::Tap(_)) {
            // A swipe up from a row still closes.
            return None;
        }
        self.outside = false;
        self.replace = true;
        let event = match hit {
            Hit::Control(_) if held => None,
            Hit::Control(i) => match *zen.controls.get(i)? {
                Do::Tile(tile) => self.activate(tile),
                other => Some(DrawerEvent::Do(other)),
            },
            Hit::Tab(RING) => Some(DrawerEvent::Zen(Go::Settings)),
            Hit::Tab(HOME) => Some(DrawerEvent::Zen(Go::Home)),
            Hit::Tab(i) => {
                self.show_tab(i);
                None
            }
            Hit::Handle => Some(DrawerEvent::Close),
            Hit::Previous => {
                zen.page = zen.page.saturating_sub(1);
                None
            }
            Hit::Next => {
                zen.page = (zen.page + 1).min(zen.pages() - 1);
                None
            }
            Hit::Side(warm) => {
                zen.warm = warm;
                None
            }
            Hit::Less | Hit::More => {
                let warm = zen.warm && self.warmth.is_some();
                let (slider, max) =
                    if warm { (&mut self.warmth, self.range.warmth) } else { (&mut self.light, self.range.brightness) };
                let slider = slider.as_mut()?;
                let step = if hit == Hit::More { 1.0 } else { -1.0 };
                slider.value = (slider.value + step).clamp(0.0, f32::from(max));
                let on = (slider.value > 0.0).then_some(slider.value as u8);
                let kept = if warm { &mut self.warmth_on } else { &mut self.light_on };
                *kept = on.or(*kept);
                Some(DrawerEvent::Light(self.light_levels()))
            }
            Hit::Recent(i) => Some(DrawerEvent::Zen(Go::Recent(i))),
            Hit::Row(i) if zen.items.get(i)?.heading => None,
            Hit::Row(i) => match zen.items.get(i)?.act {
                Act::Do(event) => Some(event),
                Act::Open(sub) => {
                    (zen.sub, zen.page) = (Some(sub), 0);
                    None
                }
                Act::Back => {
                    zen.sub = None;
                    None
                }
                Act::Tab(i) => {
                    self.show_tab(i);
                    None
                }
            },
        };
        Some(event)
    }
    fn show_tab(&mut self, i: usize) {
        self.rotation_open = false;
        if let Some(zen) = &mut self.zen {
            (zen.tab, zen.sub, zen.page) = (i, None, 0);
        }
    }
    /// Places the drawer again after a touch that changed what it shows.
    pub(crate) fn settle(&mut self, t: &Theme) {
        if self.zen.is_some() && std::mem::take(&mut self.replace) {
            self.zen_place(t);
        }
    }

    pub(super) fn zen_draw(&self, cx: &mut DrawCx) {
        let Some(zen) = &self.zen else { return };
        let t = cx.theme;
        let panel = self.layout.panel;
        let (line, round) = (t.hairline as f32, t.mm(1.0));
        let extra = 4 * round;
        let shape = Rect::new(panel.x, panel.y - extra, panel.w, panel.h + extra);
        if zen.config.look.hatch {
            cx.canvas.hatch(self.screen, t.mm(2.4), t.hairline, INK3);
        }
        cx.canvas.fill_rounded_rect(shape, round as f32, PAPER);
        cx.canvas.stroke_rounded_rect(shape, round as f32, line, INK);
        // The open tab is the gap between two boxes that hang from the top.
        let tab_h = t.mm(TAB_MM);
        let place = |hit: Hit| zen.places.iter().find(|(h, _)| *h == hit).map(|(_, r)| *r);
        let open = place(Hit::Tab(zen.tab)).unwrap_or_default();
        let top = panel.y - extra;
        if open.x > panel.x {
            let left = Rect::new(panel.x - extra, top, open.x - panel.x + extra, tab_h + extra);
            cx.canvas.stroke_rounded_rect(left, round as f32, line, INK);
        }
        if open.right() < panel.right() {
            let right = Rect::new(open.right(), top, panel.right() - open.right() + extra, tab_h + extra);
            cx.canvas.stroke_rounded_rect(right, round as f32, line, INK);
        }
        for i in 0..TABS.len() {
            let Some(r) = place(Hit::Tab(i)) else { continue };
            if zen.pressed == Some(Hit::Tab(i)) {
                cx.canvas.fill_rounded_rect(r.inset(t.mm(0.8)), t.radius, FILL);
                cx.hint(r, RefreshMode::Fast);
            }
            let size = t.mm(if matches!(i, CONTROLS | LAUNCHER | RING) { 6.2 } else { 5.6 });
            cx.icon(zen.config.drawer_tab_icon(i), r, size, INK);
        }
        match zen.tab {
            CONTROLS if self.rotation_open => self.draw_rotation(cx),
            CONTROLS => self.zen_controls(cx, zen, &place),
            _ => {
                for (i, row) in zen.items.iter().enumerate() {
                    let Some(r) = place(Hit::Row(i)) else { continue };
                    if let Some(icon) = row.icon {
                        let label = if zen.config.look.button_labels { &*row.label } else { "" };
                        draw_button(cx, r, icon, label, false, zen.pressed == Some(Hit::Row(i)), false);
                        continue;
                    }
                    if zen.pressed == Some(Hit::Row(i)) {
                        cx.fill(r.inset_xy(0, t.mm(0.4)), FILL);
                        cx.hint(r, RefreshMode::Fast);
                    }
                    if let Some(on) = row.check {
                        let size = t.mm(3.3);
                        let b = Rect::new(panel.x + t.mm(1.9), r.center().y - size / 2, size, size);
                        cx.canvas.stroke_rounded_rect(b, 0.0, line, INK2);
                        if on {
                            cx.icon(Icon::Check, b, size, INK);
                        }
                    }
                    if row.heading {
                        cx.line(&row.label, t.small.weight(Weight::SemiBold), r.inset_xy(t.mm(2.0), 0), HAlign::Left);
                        continue;
                    }
                    let text = Rect { x: panel.x + t.mm(6.85), w: panel.w - t.mm(13.0), ..r };
                    cx.line(&row.label, zen.text, text, HAlign::Left);
                    if row.more {
                        let x = text.x + (cx.text.width(&row.label, zen.text).ceil() as i32).min(text.w) + t.mm(1.4);
                        let (w, h, y) = (t.mm(1.3) as f32, t.mm(0.85) as f32, r.center().y as f32);
                        let x = x as f32;
                        cx.canvas.fill_polygon(&[(x, y - h), (x + w, y), (x, y + h)], INK);
                    }
                    if row.ends {
                        cx.hline(r.bottom() - t.hairline, r.x, r.right(), t.hairline, INK3);
                    }
                }
                if zen.tab == LAUNCHER && zen.sub.is_none() && zen.config.launcher_book_covers {
                    for (i, book) in zen.recent.iter().enumerate() {
                        let Some(card) = place(Hit::Recent(i)) else { continue };
                        let pressed = zen.pressed == Some(Hit::Recent(i));
                        let label_h = t.mm(8.0);
                        let cover_h = (card.h - label_h - t.mm(1.2)).max(1);
                        let cover_w = (cover_h * 2 / 3).min(card.w - t.mm(1.0)).max(1);
                        let cover_r = Rect::new(card.center().x - cover_w / 2, card.y, cover_w, cover_h);
                        if pressed {
                            cx.canvas.fill_rounded_rect(card, t.radius, FILL);
                            cx.hint(card, RefreshMode::Fast);
                        }
                        if let Some(img) = &book.cover {
                            img.blit_fitted(cx.canvas, cover_r);
                        } else {
                            cx.canvas.fill_rounded_rect(cover_r, t.radius, PAPER);
                            let inset = t.mm(1.4);
                            let tr = Rect::new(
                                cover_r.x + inset,
                                cover_r.y + cover_r.h / 7,
                                (cover_r.w - 2 * inset).max(1),
                                cover_r.h / 2,
                            );
                            cx.text.draw_lines(
                                cx.canvas,
                                &book.title,
                                t.caption.weight(Weight::SemiBold),
                                tr,
                                HAlign::Center,
                                3,
                            );
                            if !book.author.is_empty() {
                                let ar = Rect::new(
                                    cover_r.x + inset,
                                    cover_r.bottom() - cover_r.h / 4,
                                    (cover_r.w - 2 * inset).max(1),
                                    cover_r.h / 5,
                                );
                                cx.line(&book.author, t.caption.gray(INK2), ar, HAlign::Center);
                            }
                        }
                        cx.canvas.stroke_rounded_rect(
                            cover_r,
                            t.radius,
                            if pressed { (2 * t.border) as f32 } else { line },
                            INK,
                        );
                        let title_r = Rect::new(card.x + 2, cover_r.bottom() + t.mm(0.8), card.w - 4, label_h);
                        let sub = if book.progress > 0 {
                            format!("{} · {}%", book.title, book.progress)
                        } else {
                            book.title.clone()
                        };
                        cx.text.draw_lines(cx.canvas, &sub, t.caption, title_r, HAlign::Center, 2);
                    }
                }
            }
        }
        if let (Some(a), Some(b)) = (place(Hit::Previous), place(Hit::Next)) {
            let ink = |on: bool| if on { INK } else { INK3 };
            cx.icon(Icon::ChevronLeft, a, t.icon, ink(zen.page > 0));
            cx.icon(Icon::ChevronRight, b, t.icon, ink(zen.page + 1 < zen.pages()));
            let text = Rect { x: a.right(), w: b.x - a.right(), ..a };
            cx.line(&format!("Page {} of {}", zen.page + 1, zen.pages()), t.body, text, HAlign::Center);
        }
        cx.icon(Icon::ZenChevronUp, self.layout.handle, t.mm(9.5), INK);
    }

    fn zen_controls(&self, cx: &mut DrawCx, zen: &ZenMenu, place: &dyn Fn(Hit) -> Option<Rect>) {
        let t = cx.theme;
        let s = self.layout.status;
        let right = cx.battery_indicator_right(s.right(), s.y, s.h).unwrap_or(s.right());
        if self.net.wifi == Some(true) {
            cx.icon(Icon::ZenWifi, Rect::new(right - t.mm(6.0), s.y, t.mm(5.0), s.h), t.mm(4.4), INK);
        }
        cx.line(&crate::zen::clock_text(&zen.store), t.body, s, HAlign::Left);
        for (i, control) in zen.controls.iter().enumerate() {
            let Some(r) = place(Hit::Control(i)) else { continue };
            let (state, title) = match control {
                Do::Tile(tile) => {
                    let (state, _, title, _) = self.tile_view(*tile, cx.l10n);
                    (state, title.into_owned())
                }
                other => {
                    let on = match other {
                        Do::Incognito => crate::zen::incognito(),
                        Do::Lockdown => crate::zen::lockdown().is_some(),
                        _ => false,
                    };
                    let title = if *other == Do::Lockdown && on {
                        "Hold to unlock".into()
                    } else {
                        other.label(&zen.config, cx.l10n)
                    };
                    (if on { TileState::On } else { TileState::Off }, title)
                }
            };
            let pending = state == TileState::Pending;
            let pressed = zen.pressed == Some(Hit::Control(i)) && !pending;
            let title = if zen.config.look.button_labels { title } else { String::new() };
            draw_button(cx, r, zen.config.icon(*control), &title, state == TileState::On, pressed, pending);
        }
        let warm = zen.warm && self.warmth.is_some();
        let Some(slider) = (if warm { &self.warmth } else { &self.light }) else { return };
        let label = format!("{}: {}", if warm { "Warmth" } else { "Brightness" }, slider.value.round() as i32);
        cx.line(&label, t.body, zen.level, HAlign::Left);
        if let (Some(r), Some((on, press))) = (self.auto_rect, &self.auto_button) {
            self.draw_auto_button(cx, r, *on, press.is_down());
        }
        if let (Some(sun), Some(heat)) = (place(Hit::Side(false)), place(Hit::Side(true))) {
            let both = Rect { w: sun.w + heat.w, ..sun }.inset_xy(0, t.mm(0.8));
            cx.canvas.stroke_rounded_rect(both, t.radius, t.border as f32, INK);
            for (r, icon, on) in [(sun, Icon::ZenSun, !warm), (heat, Icon::ZenWarmth, warm)] {
                let r = Rect { y: both.y, h: both.h, ..r };
                if on {
                    cx.canvas.fill_rounded_rect(r, t.radius, INK_FILL);
                }
                cx.icon(icon, r, t.mm(4.2), if on { PAPER } else { INK });
            }
        }
        for (hit, icon) in [(Hit::Less, Icon::ZoomOut), (Hit::More, Icon::ZoomIn)] {
            if let Some(r) = place(hit) {
                if zen.pressed == Some(hit) {
                    cx.canvas.fill_circle(r.center().x as f32, r.center().y as f32, r.h as f32 / 2.0, FILL);
                    cx.hint(r, RefreshMode::Fast);
                }
                cx.icon(icon, r, t.icon, INK);
            }
        }
        slider.draw(cx);
    }
}
