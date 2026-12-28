//! What ZenVerso adds to Verso: the ZenOS-style Home and tab bar
//! (`zen.json`), KOReader plugins (`host`, `plugins`), bringing over an
//! existing Verso and ZenOS setup (`import`), and settings backups (`backup`).
//! Its screens are in `screens/zen`.
pub mod annas;
pub mod backup;
pub mod battery;
pub mod bookbasket;
pub mod bookends;
pub mod collections;
pub mod details;
pub mod filesync;
pub mod floatdict;
pub mod formats;
pub mod host;
pub mod import;
pub mod kindle_lib;
pub mod look;
pub mod menu;
pub mod network;
pub mod plugins;
pub mod rakuyomi;
pub mod sleep_screen;
pub mod sources;
pub mod word_review;
pub mod xray;
pub mod zlibrary;

/// The launcher script starts the app again on this exit code.
pub const RESTART: i32 = verso_update::launcher::EXIT_RESTART;

pub use look::{Active, Look, Paging, Slot};

use crate::gfx::Icon;
use crate::screens::top_drawer::Tile;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A tab in the bar under Home and Library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Home,
    Library,
    Books,
    Authors,
    Series,
    Genres,
    Search,
    Online,
    ZLibrary,
    AnnasArchive,
    BookBasket,
    KindleLibrary,
    XRay,
    WordReview,
    FileSync,
    Manga,
    Highlights,
    Stats,
    Plugins,
    Launcher,
    Settings,
    History,
    Favorites,
    Collections,
    Languages,
    Status,
    /// The book last read.
    Continue,
    /// The collection of books to read next.
    ToRead,
    Unread,
    Reading,
    Finished,
    OnHold,
    /// Turn the Library's page.
    Previous,
    Next,
    /// `Config::customs[i]`.
    Custom(u8),
}
impl Tab {
    pub const ALL: [Tab; 34] = [
        Tab::Home,
        Tab::Library,
        Tab::Books,
        Tab::Authors,
        Tab::Series,
        Tab::Genres,
        Tab::Search,
        Tab::Online,
        Tab::ZLibrary,
        Tab::AnnasArchive,
        Tab::BookBasket,
        Tab::KindleLibrary,
        Tab::XRay,
        Tab::WordReview,
        Tab::FileSync,
        Tab::Manga,
        Tab::Highlights,
        Tab::Stats,
        Tab::Plugins,
        Tab::Launcher,
        Tab::Settings,
        Tab::History,
        Tab::Favorites,
        Tab::Collections,
        Tab::Languages,
        Tab::Status,
        Tab::Continue,
        Tab::ToRead,
        Tab::Unread,
        Tab::Reading,
        Tab::Finished,
        Tab::OnHold,
        Tab::Previous,
        Tab::Next,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Library => "Library",
            Tab::Books => "All books",
            Tab::Authors => "Authors",
            Tab::Series => "Series",
            Tab::Genres => "Genres",
            Tab::Search => "Search",
            Tab::Online => "Get books",
            Tab::ZLibrary => "Z-Library",
            Tab::AnnasArchive => "Anna's Archive",
            Tab::BookBasket => "IRCHighway",
            Tab::KindleLibrary => "Kindle Library",
            Tab::XRay => "X-Ray",
            Tab::WordReview => "Word Review",
            Tab::FileSync => "FileSync",
            Tab::Manga => "Manga",
            Tab::Highlights => "Highlights",
            Tab::Stats => "Stats",
            Tab::Plugins => "Plugins",
            Tab::Launcher => "Launcher",
            Tab::Settings => "Settings",
            Tab::History => "History",
            Tab::Favorites => "Favorites",
            Tab::Collections => "Collections",
            Tab::Languages => "Languages",
            Tab::Status => "Status",
            Tab::Continue => "Continue",
            Tab::ToRead => "To read",
            Tab::Unread => "Unread",
            Tab::Reading => "Reading",
            Tab::Finished => "Finished",
            Tab::OnHold => "On hold",
            Tab::Previous => "Previous",
            Tab::Next => "Next",
            Tab::Custom(_) => "Shortcut",
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Tab::Home => Icon::ZenHome,
            Tab::Library => Icon::ZenLibrary,
            Tab::Books => Icon::Shelves,
            Tab::Authors => Icon::Authors,
            Tab::Series => Icon::Series,
            Tab::Genres => Icon::Tags,
            Tab::Search => Icon::Search,
            Tab::Online => Icon::Globe,
            Tab::ZLibrary => Icon::BookOpen,
            Tab::AnnasArchive => Icon::Globe,
            Tab::BookBasket => Icon::Globe,
            Tab::KindleLibrary => Icon::Library,
            Tab::XRay => Icon::Search,
            Tab::WordReview => Icon::Bookmark,
            Tab::FileSync => Icon::Transfer,
            Tab::Manga => Icon::Portrait,
            Tab::Highlights => Icon::Highlighter,
            Tab::Stats => Icon::Stats,
            Tab::Plugins => Icon::Plug,
            Tab::Launcher => Icon::Launcher,
            Tab::Settings => Icon::ZenGear,
            Tab::History => Icon::List,
            Tab::Favorites => Icon::Bookmark,
            Tab::Collections => Icon::Library,
            Tab::Languages => Icon::Globe,
            Tab::Status => Icon::SquareCheck,
            Tab::Continue => Icon::BookOpen,
            Tab::ToRead => Icon::ClipboardPaste,
            Tab::Unread => Icon::Shelves,
            Tab::Reading => Icon::BookOpen,
            Tab::Finished => Icon::Check,
            Tab::OnHold => Icon::ZenSleep,
            Tab::Previous => Icon::ChevronLeft,
            Tab::Next => Icon::ChevronRight,
            Tab::Custom(_) => Icon::Pin,
        }
    }
}

/// A widget on Home.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Widget {
    Clock,
    Featured,
    Stats,
    Goal,
    Strip,
    Quote,
    Random,
}
impl Widget {
    pub const ALL: [Widget; 7] =
        [Widget::Clock, Widget::Featured, Widget::Stats, Widget::Goal, Widget::Strip, Widget::Quote, Widget::Random];
    pub fn label(self) -> &'static str {
        match self {
            Widget::Clock => "Date and time",
            Widget::Featured => "Featured book",
            Widget::Stats => "Reading stats",
            Widget::Goal => "Reading goal",
            Widget::Strip => "Book strip",
            Widget::Quote => "Quote",
            Widget::Random => "Random unread book",
        }
    }
    /// Height at size 1, and what each size step adds, in millimetres.
    fn height(self) -> (f32, f32) {
        match self {
            Widget::Clock => (19.0, 4.0),
            Widget::Featured => (41.9, 7.2),
            Widget::Stats => (13.3, 2.5),
            Widget::Goal => (8.0, 2.0),
            Widget::Strip => (30.0, 6.0),
            Widget::Quote => (13.0, 6.0),
            Widget::Random => (18.0, 6.0),
        }
    }
    pub fn height_mm(self, size: u8) -> f32 {
        let (base, step) = self.height();
        base + step * f32::from(size.clamp(1, SIZES) - 1)
    }
}
/// Widget sizes run from 1 to this.
pub const SIZES: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub widget: Widget,
    pub size: u8,
}

/// A number in the reading stats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stat {
    TodayPages,
    TodayDuration,
    Streak,
    WeekPages,
    WeekDuration,
}

/// What a button in Controls or the Launcher does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Do {
    /// Any screen or Library view.
    View(Tab),
    Tile(Tile),
    Incognito,
    Lockdown,
    Networks,
    Koreader,
    Battery,
}
impl Do {
    pub fn tile(self) -> Option<Tile> {
        if let Do::Tile(tile) = self { Some(tile) } else { None }
    }
    pub fn label(self, config: &Config, l10n: crate::i18n::L10n) -> String {
        match self {
            Do::View(tab) => config.tab_label(tab),
            Do::Tile(tile) => tile.label(l10n).into_owned(),
            Do::Incognito => "Incognito".into(),
            Do::Lockdown => "Lockdown".into(),
            Do::Networks => "Networks".into(),
            Do::Koreader => "KOReader".into(),
            Do::Battery => "Battery".into(),
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Do::View(tab) => tab.icon(),
            Do::Tile(Tile::Wifi) | Do::Networks => Icon::ZenWifi,
            Do::Tile(Tile::Exit) => Icon::ZenExit,
            Do::Tile(Tile::Sleep) => Icon::ZenSleep,
            Do::Tile(Tile::Restart) => Icon::ZenRestart,
            Do::Tile(tile) => tile.icon(),
            Do::Incognito => Icon::PinOff,
            Do::Lockdown => Icon::SquareCheck,
            Do::Koreader => Icon::BookOpen,
            Do::Battery => Icon::ZenSun,
        }
    }
    /// Everything there is to add, the reader's own shortcuts last.
    pub fn all(config: &Config) -> Vec<Do> {
        let tiles = Tile::ALL.into_iter().filter(|t| *t != Tile::Settings).map(Do::Tile);
        let views = Tab::ALL.into_iter().filter(|t| *t != Tab::Launcher).map(Do::View);
        let own = (0..config.customs.len() as u8).map(|i| Do::View(Tab::Custom(i)));
        tiles
            .chain([Do::Networks, Do::Incognito, Do::Lockdown, Do::Koreader, Do::Battery])
            .chain(views)
            .chain(own)
            .collect()
    }
}

/// A shortcut the reader made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Custom {
    pub title: String,
    pub target: Target,
    /// Its place in `ICONS`.
    #[serde(default)]
    pub icon: u8,
}
/// The parts of a book's Details that can be left out.
pub const DETAILS: [(&str, &str); 7] = [
    ("author", "Author"),
    ("series", "Series"),
    ("language", "Language"),
    ("status", "Status"),
    ("format", "Format"),
    ("file", "File"),
    ("stats", "Reading statistics"),
];
/// The icons a shortcut can have (legacy index table kept for `Custom::icon`).
pub const ICONS: [Icon; 16] = [
    Icon::Pin,
    Icon::BookOpen,
    Icon::Library,
    Icon::Folder,
    Icon::Bookmark,
    Icon::Tags,
    Icon::Globe,
    Icon::Search,
    Icon::Stats,
    Icon::Highlighter,
    Icon::Plug,
    Icon::Sync,
    Icon::Launcher,
    Icon::ZenTools,
    Icon::Moon,
    Icon::List,
];

/// Full built-in icon palette available for customizing any tab, control,
/// launcher button, or shortcut. Each entry is `(stable_key, label, Icon)`.
pub const ICON_CHOICES: &[(&str, &str, Icon)] = &[
    ("zen_home", "Home (Zen)", Icon::ZenHome),
    ("home", "Home", Icon::Home),
    ("zen_library", "Library (Zen)", Icon::ZenLibrary),
    ("library", "Library", Icon::Library),
    ("shelves", "Bookshelf", Icon::Shelves),
    ("book_open", "Open book", Icon::BookOpen),
    ("authors", "Authors", Icon::Authors),
    ("series", "Series", Icon::Series),
    ("tags", "Tags / Genres", Icon::Tags),
    ("search", "Search", Icon::Search),
    ("zen_search", "Search (Zen)", Icon::ZenSearch),
    ("globe", "Globe / Web", Icon::Globe),
    ("transfer", "Transfer / FileSync", Icon::Transfer),
    ("portrait", "Manga / Portrait", Icon::Portrait),
    ("landscape", "Landscape", Icon::Landscape),
    ("highlighter", "Highlights", Icon::Highlighter),
    ("bookmark", "Bookmark", Icon::Bookmark),
    ("bookmark_filled", "Bookmark (filled)", Icon::BookmarkFilled),
    ("pin", "Pin", Icon::Pin),
    ("pin_off", "Pin off / Incognito", Icon::PinOff),
    ("stats", "Reading stats", Icon::Stats),
    ("bar_chart", "Bar chart", Icon::BarChart),
    ("plug", "Plugins", Icon::Plug),
    ("launcher", "Launcher", Icon::Launcher),
    ("zen_gear", "Settings (Zen)", Icon::ZenGear),
    ("settings", "Settings", Icon::Settings),
    ("zen_tools", "Tools", Icon::ZenTools),
    ("zen_controls", "Controls", Icon::ZenControls),
    ("zen_files", "Files", Icon::ZenFiles),
    ("folder", "Folder", Icon::Folder),
    ("folder_plus", "New folder", Icon::FolderPlus),
    ("folder_input", "Import folder", Icon::FolderInput),
    ("clipboard_paste", "Clipboard / To read", Icon::ClipboardPaste),
    ("list", "List / History", Icon::List),
    ("menu", "Menu", Icon::Menu),
    ("layout", "Layout", Icon::Layout),
    ("check", "Checkmark", Icon::Check),
    ("square_check", "Checkbox / Status", Icon::SquareCheck),
    ("flame", "Flame / Streak", Icon::Flame),
    ("zen_flame", "Flame (Zen)", Icon::ZenFlame),
    ("sun", "Sun / Light", Icon::Sun),
    ("zen_sun", "Sun (Zen)", Icon::ZenSun),
    ("moon", "Moon / Dark mode", Icon::Moon),
    ("zen_sleep", "Sleep (Zen)", Icon::ZenSleep),
    ("power", "Power", Icon::Power),
    ("zen_wifi", "Wi-Fi (Zen)", Icon::ZenWifi),
    ("wifi", "Wi-Fi", Icon::Wifi),
    ("bluetooth", "Bluetooth", Icon::Bluetooth),
    ("sync", "Sync", Icon::Sync),
    ("refresh", "Refresh", Icon::Refresh),
    ("camera", "Camera / Screenshot", Icon::Camera),
    ("terminal", "Terminal / SSH", Icon::Terminal),
    ("battery", "Battery", Icon::Battery),
    ("info", "Info", Icon::Info),
    ("crop", "Crop", Icon::Crop),
    ("rotate", "Rotate", Icon::Rotate),
    ("zen_exit", "Exit (Zen)", Icon::ZenExit),
    ("zen_restart", "Restart (Zen)", Icon::ZenRestart),
];

pub fn icon_by_key(key: &str) -> Option<Icon> {
    ICON_CHOICES.iter().find(|(k, _, _)| *k == key).map(|(_, _, icon)| *icon)
}

pub fn do_icon_key(d: Do) -> String {
    match d {
        Do::View(Tab::Custom(i)) => format!("custom:{i}"),
        Do::View(tab) => serde_json::to_value(tab)
            .ok()
            .and_then(|v| v.as_str().map(|s| format!("tab:{s}")))
            .unwrap_or_else(|| format!("tab:{tab:?}")),
        Do::Tile(tile) => serde_json::to_value(tile)
            .ok()
            .and_then(|v| v.as_str().map(|s| format!("tile:{s}")))
            .unwrap_or_else(|| format!("tile:{tile:?}")),
        Do::Incognito => "incognito".to_owned(),
        Do::Lockdown => "lockdown".to_owned(),
        Do::Networks => "networks".to_owned(),
        Do::Koreader => "koreader".to_owned(),
        Do::Battery => "battery".to_owned(),
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A plugin's menu, by its folder name.
    Plugin(String),
    /// An entry of KOReader's menu, by its id.
    Menu(String),
    /// One of KOReader's actions, by its id.
    Action(String),
    Folder(PathBuf),
    /// A genre's key in `Groups`.
    Genre(String),
    Collection(String),
}

/// Top-drawer menu tab names and default icons (in tab order).
pub const DRAWER_TABS: [(&str, Icon); 9] = [
    ("Top menu: Controls", Icon::ZenControls),
    ("Top menu: Launcher", Icon::Launcher),
    ("Top menu: Files", Icon::ZenFiles),
    ("Top menu: Settings", Icon::ZenGear),
    ("Top menu: Tools", Icon::ZenTools),
    ("Top menu: Search", Icon::ZenSearch),
    ("Top menu: Main", Icon::ZenMenu),
    ("Top menu: Quick", Icon::ZenRing),
    ("Top menu: Home", Icon::ZenHome),
];

pub fn folder_icon(key: Option<&str>) -> Icon {
    key.and_then(icon_by_key).unwrap_or(Icon::Folder)
}

/// One thing in the Launcher.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Launch {
    Button(Do),
    /// Starts a new row, under a title if it has one.
    Break(String),
    Folder {
        title: String,
        items: Vec<Do>,
        #[serde(default)]
        icon: Option<String>,
    },
}

/// A saved Home: its widgets, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(deserialize_with = "known")]
    pub home: Vec<Placed>,
}

/// Lights and night mode by the clock, in minutes after midnight. A level
/// of `None` leaves that light alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub night: bool,
    pub brightness: bool,
    pub warmth: bool,
    /// When the evening starts and ends.
    pub from: u16,
    pub until: u16,
    /// Brightness and warmth by day and in the evening.
    pub day: (u8, u8),
    pub evening: (u8, u8),
    /// Evening is when night mode is on, not a time.
    pub with_dark: bool,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            night: false,
            brightness: false,
            warmth: false,
            from: 20 * 60,
            until: 7 * 60,
            day: (12, 4),
            evening: (6, 16),
            with_dark: false,
        }
    }
}
impl Schedule {
    pub fn on(&self) -> bool {
        self.night || self.brightness || self.warmth
    }
    /// Whether `minute` of the day is in the evening, which may cross midnight.
    pub fn is_evening(&self, minute: u16) -> bool {
        if self.from <= self.until {
            (self.from..self.until).contains(&minute)
        } else {
            minute >= self.from || minute < self.until
        }
    }
}

/// What Lockdown keeps from being changed while it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lockdown {
    pub on: bool,
    /// Only Controls shows in the menu, and Settings doesn't open.
    pub settings: bool,
    /// Holding a book does nothing.
    pub context: bool,
    /// Holding a word does nothing.
    pub lookup: bool,
    /// The round buttons work only held.
    pub hold: bool,
    /// Swiping up in a book does nothing.
    pub swipe: bool,
    /// Only single words can be selected.
    pub passages: bool,
    /// Library covers and rows are larger.
    pub magnify: bool,
}
impl Default for Lockdown {
    fn default() -> Self {
        Self {
            on: false,
            settings: true,
            context: true,
            lookup: false,
            hold: false,
            swipe: false,
            passages: false,
            magnify: false,
        }
    }
}

/// A reader page's tones, in percent of white. Dark mode turns the screen
/// over afterwards, so at night these are what is seen, not what is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tone {
    pub paper: u8,
    pub ink: u8,
}
impl Default for Tone {
    fn default() -> Self {
        Self { paper: 100, ink: 0 }
    }
}

pub fn plain_themes() -> (Tone, Tone) {
    (Tone::default(), Tone { paper: 0, ink: 100 })
}

/// Where a Home widget's books come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Recent,
    /// A `ReadingStatus` key.
    Status(String),
    Collection(String),
    Genre(String),
    Folder(PathBuf),
}
impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Recent => "Recent".into(),
            Source::Status(key) => match key.as_str() {
                "unread" => "Unread".into(),
                "reading" => "Reading".into(),
                "finished" => "Finished".into(),
                _ => "On hold".into(),
            },
            Source::Collection(name) | Source::Genre(name) => name.clone(),
            Source::Folder(path) => path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
        }
    }
}
/// Reading goals beyond Verso's daily one; 0 is off. Times are in minutes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Goals {
    pub week_pages: u32,
    pub week_mins: u32,
    pub month_pages: u32,
    pub month_mins: u32,
    pub month_books: u32,
    pub year_pages: u32,
    pub year_mins: u32,
    pub year_books: u32,
}
/// What swiping up from the bottom opens in a book.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwipeUp {
    #[default]
    Menu,
    Pages,
    Nothing,
}
/// A reader theme to pick by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub tone: Tone,
    /// The book font it sets; None leaves the font.
    pub font: Option<String>,
}

/// What code far from any `Store` asks about the configuration.
#[derive(Clone, Debug, Default)]
struct Live {
    hidden: Vec<String>,
    details: Vec<String>,
    incognito: bool,
    lockdown: Lockdown,
    themes: (Tone, Tone),
    look: Look,
    swipe_up: SwipeUp,
    comic_flash: bool,
    clock_24h: bool,
    bookends: bookends::BookendsConfig,
}
static LIVE: std::sync::RwLock<Option<Live>> = std::sync::RwLock::new(None);
fn live<T>(read: impl FnOnce(&Live) -> T) -> Option<T> {
    LIVE.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(read)
}
pub fn bookends() -> Option<bookends::BookendsConfig> {
    live(|l| l.bookends.clone())
}
pub fn clock_24h() -> bool {
    live(|l| l.clock_24h) == Some(true)
}
/// The Library leaves this book's format out.
pub fn is_hidden(path: &std::path::Path) -> bool {
    live(|l| !l.hidden.is_empty() && formats::kind(path).is_some_and(|k| l.hidden.iter().any(|h| h == k))) == Some(true)
}
/// A book's Details leave this part out.
pub fn hides_detail(key: &str) -> bool {
    live(|l| l.details.iter().any(|d| d == key)) == Some(true)
}
/// Reading leaves no trace in History and the statistics.
pub fn incognito() -> bool {
    live(|l| l.incognito) == Some(true)
}
static SCHEDULE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(!cfg!(test));
/// The schedule was edited, or not looked at since the start.
pub fn schedule_changed() -> bool {
    SCHEDULE.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn check_schedule() {
    if !cfg!(test) {
        SCHEDULE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
pub fn take_schedule_changed() -> bool {
    SCHEDULE.swap(false, std::sync::atomic::Ordering::Relaxed)
}
/// Covers across and down in the Library, and its list's rows, where chosen.
pub fn grid(wide: bool) -> (Option<usize>, Option<usize>) {
    let some = |n: u8| (n > 0).then_some(usize::from(n));
    if lockdown().is_some_and(|l| l.magnify) {
        return (Some(if wide { 3 } else { 2 }), Some(2));
    }
    live(|l| if wide { l.look.grid_wide } else { l.look.grid }).map_or((None, None), |(c, r)| (some(c), some(r)))
}
pub fn list_rows() -> Option<i32> {
    if lockdown().is_some_and(|l| l.magnify) {
        return Some(4);
    }
    live(|l| i32::from(l.look.list_rows)).filter(|n| *n > 0)
}
/// What a swipe up in a book opens.
pub fn swipe_up() -> SwipeUp {
    if lockdown().is_some_and(|l| l.swipe) {
        return SwipeUp::Nothing;
    }
    live(|l| l.swipe_up).unwrap_or_default()
}
pub fn comic_flash() -> bool {
    live(|l| l.comic_flash) == Some(true)
}
pub fn paging() -> Paging {
    live(|l| l.look.paging).unwrap_or_default()
}
/// The reader page's tones, unless they are plain black on white.
pub fn tone(dark: bool) -> Option<Tone> {
    let of = |t: (Tone, Tone)| if dark { t.1 } else { t.0 };
    live(|l| of(l.themes)).filter(|t| *t != of(plain_themes()))
}
/// Lockdown, while it is on.
pub fn lockdown() -> Option<Lockdown> {
    live(|l| l.lockdown).filter(|l| l.on)
}

/// `zen.json`. A list with an entry this build doesn't know drops that entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(deserialize_with = "known")]
    pub tabs: Vec<Tab>,
    #[serde(deserialize_with = "known")]
    pub home: Vec<Placed>,
    pub tab_labels: bool,
    pub clock_24h: bool,
    #[serde(deserialize_with = "known")]
    pub stats: Vec<Stat>,
    /// Where the quote comes from: the bundled list, the reader's own
    /// `quotes.lua`, and highlights.
    pub quote_bundled: bool,
    pub quote_own: bool,
    pub quote_highlights: bool,
    /// The quote's largest size, in points.
    pub quote_size: f32,
    /// Controls' buttons. None until chosen here: Verso's Top Drawer tiles.
    pub controls: Option<Vec<Do>>,
    #[serde(deserialize_with = "known")]
    pub launcher: Vec<Launch>,
    /// The Launcher lists the last books read.
    pub launcher_books: bool,
    /// Show cover thumbnails for the last books read in the Launcher (ZenOS style).
    #[serde(default)]
    pub launcher_book_covers: bool,
    pub customs: Vec<Custom>,
    #[serde(deserialize_with = "known")]
    pub presets: Vec<Preset>,
    pub schedule: Schedule,
    pub lockdown: Lockdown,
    pub incognito: bool,
    /// Parts left out of a book's Details (`DETAILS`).
    pub hidden_details: Vec<String>,
    /// Formats left out of the Library (`formats::KINDS`).
    pub hidden_formats: Vec<String>,
    /// Library's look is kept for each view on its own, in `views`.
    pub view_per_tab: bool,
    pub views: std::collections::BTreeMap<String, crate::store::LibraryView>,
    /// In a folder, books of one series share a tile.
    pub series_folders: bool,
    pub sorts: std::collections::BTreeMap<String, crate::library::sort::Sort>,
    /// A folder lists the books of the folders inside it too.
    pub flatten: bool,
    /// A `ReadingStatus` key: folders and All books show only those.
    pub filter: Option<String>,
    pub double_tap: bool,
    /// With `double_tap`: one tap opens the book's menu.
    pub tap_menu: bool,
    /// Unread books count as To read.
    pub new_to_read: bool,
    /// A book whose file changed since it was read is marked New.
    pub updated_new: bool,
    pub look: Look,
    /// The view the app opens on.
    pub start: Tab,
    pub featured: Source,
    pub featured_text: bool,
    #[serde(deserialize_with = "known")]
    pub strip: Vec<Source>,
    pub goals: Goals,
    /// Minutes until Incognito ends by itself, and when it does (Unix time).
    pub incognito_mins: u16,
    pub incognito_until: u64,
    /// Seconds before a screenshot.
    pub countdown: u8,
    pub swipe_up: SwipeUp,
    /// Comics flash at every page.
    pub comic_flash: bool,
    #[serde(deserialize_with = "known")]
    pub saved_themes: Vec<Theme>,
    pub badge_favorite: bool,
    pub badge_new: bool,
    /// The page's tones by day and at night.
    pub themes: (Tone, Tone),
    /// Plugins pinned to the launcher, by folder name.
    pub pinned: Vec<String>,
    /// The setup import ran or was turned down.
    pub import_offered: bool,
    /// Native Bookends reader overlays.
    pub bookends: bookends::BookendsConfig,
    /// Native Customisable Sleep Screen overlays.
    pub sleep_screen: sleep_screen::SleepScreenConfig,
    /// Native FloatDict floating dictionary & Word Review settings.
    #[serde(default)]
    pub floatdict: floatdict::FloatDictConfig,
    /// User-chosen icon overrides for any button/tab (`do_icon_key(Do)` -> `ICON_CHOICES` key).
    #[serde(default)]
    pub button_icons: BTreeMap<String, String>,
}
impl Default for Config {
    fn default() -> Self {
        let at = |widget, size| Placed { widget, size };
        Self {
            tabs: vec![Tab::Home, Tab::Library],
            home: vec![at(Widget::Clock, 1), at(Widget::Featured, 3), at(Widget::Stats, 1), at(Widget::Quote, 1)],
            stats: vec![Stat::TodayPages, Stat::TodayDuration, Stat::Streak],
            quote_bundled: true,
            quote_own: true,
            quote_highlights: false,
            quote_size: 14.0,
            controls: None,
            launcher: [Tab::Online, Tab::Highlights, Tab::Stats, Tab::History, Tab::Plugins]
                .map(|t| Launch::Button(Do::View(t)))
                .to_vec(),
            launcher_books: true,
            launcher_book_covers: false,
            customs: Vec::new(),
            presets: Vec::new(),
            schedule: Schedule::default(),
            lockdown: Lockdown::default(),
            incognito: false,
            hidden_formats: Vec::new(),
            hidden_details: Vec::new(),
            view_per_tab: false,
            views: Default::default(),
            series_folders: false,
            sorts: Default::default(),
            flatten: false,
            filter: None,
            double_tap: false,
            tap_menu: false,
            new_to_read: true,
            updated_new: false,
            look: Look::default(),
            start: Tab::Home,
            featured: Source::Recent,
            featured_text: false,
            strip: vec![Source::Recent],
            goals: Goals::default(),
            incognito_mins: 0,
            incognito_until: 0,
            countdown: 3,
            swipe_up: SwipeUp::Menu,
            comic_flash: false,
            saved_themes: Vec::new(),
            badge_favorite: true,
            badge_new: false,
            themes: plain_themes(),
            tab_labels: true,
            clock_24h: false,
            pinned: Vec::new(),
            import_offered: false,
            bookends: bookends::BookendsConfig::default(),
            sleep_screen: sleep_screen::SleepScreenConfig::default(),
            floatdict: floatdict::FloatDictConfig::default(),
            button_icons: BTreeMap::new(),
        }
    }
}
/// The most tabs the bar holds, as in ZenOS.
pub const MAX_TABS: usize = 7;

fn known<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let values = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(values.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

impl Config {
    fn path(store: &Store) -> PathBuf {
        store.root().join("zen.json")
    }
    pub fn load(store: &Store) -> Self {
        let mut config: Self =
            std::fs::read(Self::path(store)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        config.fix();
        if config.incognito && config.incognito_until > 0 && crate::update::unix_now() >= config.incognito_until {
            config.incognito = false;
        }
        config.publish();
        config
    }
    fn publish(&self) {
        let live = Live {
            hidden: self.hidden_formats.clone(),
            details: self.hidden_details.clone(),
            incognito: self.incognito,
            lockdown: self.lockdown,
            themes: self.themes,
            look: self.look.clone(),
            swipe_up: self.swipe_up,
            comic_flash: self.comic_flash,
            clock_24h: self.clock_24h,
            bookends: self.bookends.clone(),
        };
        *LIVE.write().unwrap_or_else(|e| e.into_inner()) = Some(live);
    }
    pub fn tab_label(&self, tab: Tab) -> String {
        match tab {
            Tab::Custom(i) => self.customs.get(usize::from(i)).map_or_else(String::new, |c| c.title.clone()),
            tab => tab.label().into(),
        }
    }
    pub fn icon(&self, d: Do) -> Icon {
        if let Some(icon) = self.button_icons.get(&do_icon_key(d)).and_then(|k| icon_by_key(k)) {
            return icon;
        }
        match d {
            Do::View(tab) => self.tab_icon(tab),
            d => d.icon(),
        }
    }
    pub fn tab_icon(&self, tab: Tab) -> Icon {
        if let Some(icon) = self.button_icons.get(&do_icon_key(Do::View(tab))).and_then(|k| icon_by_key(k)) {
            return icon;
        }
        match tab {
            Tab::Custom(i) => {
                let icon = self.customs.get(usize::from(i)).map_or(0, |c| usize::from(c.icon));
                ICONS.get(icon).copied().unwrap_or(Icon::Pin)
            }
            tab => tab.icon(),
        }
    }
    pub fn button_icon_key(&self, d: Do) -> Option<&str> {
        self.button_icons.get(&do_icon_key(d)).map(String::as_str)
    }
    pub fn set_button_icon(&mut self, d: Do, key: Option<&str>) {
        let slot = do_icon_key(d);
        match key {
            Some(k) => {
                self.button_icons.insert(slot, k.to_owned());
            }
            None => {
                self.button_icons.remove(&slot);
                if let Do::View(Tab::Custom(i)) = d
                    && let Some(custom) = self.customs.get_mut(usize::from(i))
                {
                    custom.icon = 0;
                }
            }
        }
    }
    pub fn drawer_tab_icon(&self, idx: usize) -> Icon {
        if let Some(icon) = self.button_icons.get(&format!("drawer_tab:{idx}")).and_then(|k| icon_by_key(k)) {
            return icon;
        }
        DRAWER_TABS.get(idx).map_or(Icon::ZenMenu, |(_, icon)| *icon)
    }
    pub fn drawer_tab_icon_key(&self, idx: usize) -> Option<&str> {
        self.button_icons.get(&format!("drawer_tab:{idx}")).map(String::as_str)
    }
    pub fn set_drawer_tab_icon(&mut self, idx: usize, key: Option<&str>) {
        let slot = format!("drawer_tab:{idx}");
        match key {
            Some(k) => {
                self.button_icons.insert(slot, k.to_owned());
            }
            None => {
                self.button_icons.remove(&slot);
            }
        }
    }
    pub fn icon_override_count(&self) -> usize {
        self.button_icons.len()
            + self.launcher.iter().filter(|l| matches!(l, Launch::Folder { icon: Some(_), .. })).count()
    }
    pub fn reset_all_button_icons(&mut self) {
        self.button_icons.clear();
        for custom in &mut self.customs {
            custom.icon = 0;
        }
        for launch in &mut self.launcher {
            if let Launch::Folder { icon, .. } = launch {
                *icon = None;
            }
        }
    }
    /// Turns Incognito on or off, with its own end when one is set.
    pub fn toggle_incognito(&mut self) {
        self.incognito = !self.incognito;
        let mins = u64::from(self.incognito_mins);
        self.incognito_until = if mins > 0 { crate::update::unix_now() + mins * 60 } else { 0 };
    }
    /// Controls' buttons, from the drawer's tiles until they are chosen here.
    pub fn controls(&self, store: &Store) -> Vec<Do> {
        self.controls.clone().unwrap_or_else(|| {
            let tiles = store.settings().drawer_tiles;
            tiles.into_iter().filter(|t| *t != Tile::Settings).map(Do::Tile).collect()
        })
    }
    /// Takes shortcut `i` out, with every button and tab that opens it.
    pub fn remove_custom(&mut self, i: u8) {
        if usize::from(i) >= self.customs.len() {
            return;
        }
        self.customs.remove(usize::from(i));
        let mut shifted = BTreeMap::new();
        for (k, v) in std::mem::take(&mut self.button_icons) {
            if let Some(n) = k.strip_prefix("custom:").and_then(|s| s.parse::<u8>().ok()) {
                if n == i {
                    continue;
                }
                let next = n - u8::from(n > i);
                shifted.insert(format!("custom:{next}"), v);
            } else {
                shifted.insert(k, v);
            }
        }
        self.button_icons = shifted;
        let keep = |tab: &mut Tab| match tab {
            Tab::Custom(n) if *n == i => false,
            Tab::Custom(n) => {
                *n -= u8::from(*n > i);
                true
            }
            _ => true,
        };
        let kept = |d: &mut Do| if let Do::View(tab) = d { keep(tab) } else { true };
        self.tabs.retain_mut(keep);
        self.controls.iter_mut().for_each(|c| c.retain_mut(kept));
        self.launcher.retain_mut(|l| match l {
            Launch::Button(d) => kept(d),
            Launch::Break(_) => true,
            Launch::Folder { items, .. } => {
                items.retain_mut(kept);
                true
            }
        });
    }
    /// Home is always reachable, the bar never overflows, and nothing shows twice.
    fn fix(&mut self) {
        let mut seen = Vec::new();
        self.tabs.retain(|t| {
            !seen.contains(t) && {
                seen.push(*t);
                true
            }
        });
        if !self.tabs.contains(&Tab::Home) {
            self.tabs.insert(0, Tab::Home);
        }
        self.tabs.truncate(MAX_TABS);
        let customs = self.customs.len();
        self.tabs.retain(|t| !matches!(t, Tab::Custom(i) if usize::from(*i) >= customs));
        self.stats.truncate(3);
        if self.strip.is_empty() {
            self.strip.push(Source::Recent);
        }
        self.strip.truncate(7);
        self.look.bar_icon_size = self.look.bar_icon_size.clamp(1, 3);
        self.quote_size = self.quote_size.clamp(6.0, 40.0);
        let mut seen = Vec::new();
        self.home.retain(|p| {
            !seen.contains(&p.widget) && {
                seen.push(p.widget);
                true
            }
        });
        for p in &mut self.home {
            p.size = p.size.clamp(1, SIZES);
        }
        self.floatdict.fix();
    }
    pub fn save(&self, store: &Store) {
        let mut fixed = self.clone();
        fixed.fix();
        let bytes = serde_json::to_vec_pretty(&fixed).expect("plain data");
        if let Err(e) = crate::store::atomic_bytes(&Self::path(store), &bytes) {
            log::warn!("saving zen.json: {e:#}");
        }
    }
    pub fn update(store: &Store, edit: impl FnOnce(&mut Self)) -> Self {
        let mut config = Self::load(store);
        let before = (config.schedule.clone(), config.incognito_until);
        edit(&mut config);
        if (config.schedule.clone(), config.incognito_until) != before {
            check_schedule();
        }
        config.save(store);
        Self::load(store)
    }
}

/// The hour and minute here, without AM or PM, and the date in words.
pub fn clock(unix: u64, twenty_four: bool) -> (String, String) {
    let local = unix as i64 + i64::from(crate::clock::utc_offset(unix).unwrap_or(0));
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (hour, minute) = (secs / 3600, secs % 3600 / 60);
    let time =
        if twenty_four { format!("{hour:02}:{minute:02}") } else { format!("{}:{minute:02}", (hour + 11) % 12 + 1) };
    const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let (_, month, date) = crate::clock::civil_from_days(day);
    let month = MONTHS[(month as usize).clamp(1, 12) - 1];
    (time, format!("{}, {month} {date}", DAYS[day.rem_euclid(7) as usize]))
}
/// The time in the menu's status row.
pub fn clock_text(store: &Store) -> String {
    let now = crate::update::unix_now();
    let twenty_four = Config::load(store).clock_24h;
    let time = clock(now, twenty_four).0;
    if twenty_four {
        return time;
    }
    let local = now as i64 + i64::from(crate::clock::utc_offset(now).unwrap_or(0));
    format!("{time} {}", if local.rem_euclid(86_400) < 43_200 { "AM" } else { "PM" })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_clock_reads_like_zenos() {
        let (time, date) = super::clock(0, false);
        assert!(!time.contains('M') && date.contains(", "), "{time} {date}");
    }
    use super::*;

    #[test]
    fn unknown_entries_drop_and_home_stays() {
        let c: Config = serde_json::from_str(
            r#"{"tabs":["series","from_the_future","series"],"home":[{"widget":"clock","size":9},{"widget":"x","size":1}]}"#,
        )
        .unwrap();
        let mut c = c;
        c.fix();
        assert_eq!(c.tabs, [Tab::Home, Tab::Series]);
        assert_eq!(c.home, [Placed { widget: Widget::Clock, size: SIZES }]);
    }

    #[test]
    fn the_evening_crosses_midnight() {
        let s = super::Schedule::default();
        assert!(s.is_evening(21 * 60) && s.is_evening(60) && !s.is_evening(12 * 60));
    }

    #[test]
    fn a_removed_shortcut_leaves_the_others_in_place() {
        let custom = |t: &str| Custom { title: t.into(), target: Target::Plugin(t.into()), icon: 0 };
        let mut c = Config { customs: vec![custom("a"), custom("b")], ..Config::default() };
        c.tabs = vec![Tab::Home, Tab::Custom(0), Tab::Custom(1)];
        c.controls = Some(vec![Do::View(Tab::Custom(1))]);
        c.remove_custom(0);
        assert_eq!(c.tabs, [Tab::Home, Tab::Custom(0)]);
        assert_eq!((c.tab_label(Tab::Custom(0)), c.controls), ("b".into(), Some(vec![Do::View(Tab::Custom(0))])));
    }

    #[test]
    fn button_icons_override_all_slots_persist_and_reset() {
        let custom = |t: &str| Custom { title: t.into(), target: Target::Plugin(t.into()), icon: 0 };
        let mut c = Config {
            customs: vec![custom("first"), custom("second")],
            launcher: vec![Launch::Folder {
                title: "Tools".into(),
                items: vec![Do::Battery],
                icon: Some("flame".into()),
            }],
            ..Config::default()
        };

        // Override tab, tile, action, shortcut, and top-drawer menu tab icons.
        c.set_button_icon(Do::View(Tab::ZLibrary), Some("flame"));
        c.set_button_icon(Do::Tile(Tile::Wifi), Some("globe"));
        c.set_button_icon(Do::Battery, Some("sun"));
        c.set_button_icon(Do::View(Tab::Custom(1)), Some("moon"));
        c.set_drawer_tab_icon(0, Some("bookmark"));

        assert_eq!(c.tab_icon(Tab::ZLibrary), Icon::Flame);
        assert_eq!(c.icon(Do::View(Tab::ZLibrary)), Icon::Flame);
        assert_eq!(c.icon(Do::Tile(Tile::Wifi)), Icon::Globe);
        assert_eq!(c.icon(Do::Battery), Icon::Sun);
        assert_eq!(c.tab_icon(Tab::Custom(1)), Icon::Moon);
        assert_eq!(c.drawer_tab_icon(0), Icon::Bookmark);
        assert_eq!(folder_icon(Some("flame")), Icon::Flame);
        assert_eq!(c.icon_override_count(), 6);

        // JSON persistence round-trip preserves overrides.
        let json = serde_json::to_string(&c).unwrap();
        let mut loaded: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.tab_icon(Tab::ZLibrary), Icon::Flame);
        assert_eq!(loaded.icon(Do::Tile(Tile::Wifi)), Icon::Globe);
        assert_eq!(loaded.drawer_tab_icon(0), Icon::Bookmark);

        // Removing custom(0) shifts custom:1 icon override down to custom:0.
        loaded.remove_custom(0);
        assert_eq!(loaded.tab_icon(Tab::Custom(0)), Icon::Moon);

        // Resetting single button restores its default.
        loaded.set_button_icon(Do::Battery, None);
        assert_eq!(loaded.icon(Do::Battery), Do::Battery.icon());

        // Resetting all icons clears everything including folder icons.
        loaded.reset_all_button_icons();
        assert_eq!(loaded.icon_override_count(), 0);
        assert_eq!(loaded.tab_icon(Tab::ZLibrary), Tab::ZLibrary.icon());
        assert_eq!(loaded.drawer_tab_icon(0), DRAWER_TABS[0].1);
        assert!(matches!(loaded.launcher[0], Launch::Folder { icon: None, .. }));
    }

    #[test]
    fn launcher_book_covers_defaults_off_and_persists() {
        let mut c = Config::default();
        assert!(!c.launcher_book_covers);
        c.launcher_book_covers = true;
        let json = serde_json::to_string(&c).unwrap();
        let loaded: Config = serde_json::from_str(&json).unwrap();
        assert!(loaded.launcher_book_covers);
    }
}
