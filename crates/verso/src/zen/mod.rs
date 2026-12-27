//! What ZenVerso adds to Verso: the ZenOS-style Home and tab bar
//! (`zen.json`), KOReader plugins (`host`, `plugins`), bringing over an
//! existing Verso and ZenOS setup (`import`), and settings backups (`backup`).
//! Its screens are in `screens/zen`.
pub mod backup;
pub mod collections;
pub mod details;
pub mod formats;
pub mod host;
pub mod import;
pub mod menu;
pub mod network;
pub mod plugins;
pub mod sources;

/// The launcher script starts the app again on this exit code.
pub const RESTART: i32 = verso_update::launcher::EXIT_RESTART;

use crate::gfx::Icon;
use crate::screens::top_drawer::Tile;
use crate::store::Store;
use serde::{Deserialize, Serialize};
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
    /// `Config::customs[i]`.
    Custom(u8),
}
impl Tab {
    pub const ALL: [Tab; 19] = [
        Tab::Home,
        Tab::Library,
        Tab::Books,
        Tab::Authors,
        Tab::Series,
        Tab::Genres,
        Tab::Search,
        Tab::Online,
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
        }
    }
    /// Everything there is to add, the reader's own shortcuts last.
    pub fn all(config: &Config) -> Vec<Do> {
        let tiles = Tile::ALL.into_iter().filter(|t| *t != Tile::Settings).map(Do::Tile);
        let views = Tab::ALL.into_iter().filter(|t| *t != Tab::Launcher).map(Do::View);
        let own = (0..config.customs.len() as u8).map(|i| Do::View(Tab::Custom(i)));
        tiles.chain([Do::Networks, Do::Incognito, Do::Lockdown, Do::Koreader]).chain(views).chain(own).collect()
    }
}

/// A shortcut the reader made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Custom {
    pub title: String,
    pub target: Target,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A plugin's menu, by its folder name.
    Plugin(String),
    /// An entry of KOReader's menu, by its id.
    Menu(String),
    Folder(PathBuf),
    /// A genre's key in `Groups`.
    Genre(String),
    Collection(String),
}

/// One thing in the Launcher.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Launch {
    Button(Do),
    Folder { title: String, items: Vec<Do> },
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
}
impl Default for Lockdown {
    fn default() -> Self {
        Self { on: false, settings: true, context: true, lookup: false }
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

/// What code far from any `Store` asks about the configuration.
#[derive(Clone, Debug, Default)]
struct Live {
    hidden: Vec<String>,
    incognito: bool,
    lockdown: Lockdown,
    themes: (Tone, Tone),
}
static LIVE: std::sync::RwLock<Option<Live>> = std::sync::RwLock::new(None);
fn live<T>(read: impl FnOnce(&Live) -> T) -> Option<T> {
    LIVE.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(read)
}
/// The Library leaves this book's format out.
pub fn is_hidden(path: &std::path::Path) -> bool {
    live(|l| !l.hidden.is_empty() && formats::kind(path).is_some_and(|k| l.hidden.iter().any(|h| h == k))) == Some(true)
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
pub fn take_schedule_changed() -> bool {
    SCHEDULE.swap(false, std::sync::atomic::Ordering::Relaxed)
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
    pub customs: Vec<Custom>,
    #[serde(deserialize_with = "known")]
    pub presets: Vec<Preset>,
    pub schedule: Schedule,
    pub lockdown: Lockdown,
    pub incognito: bool,
    /// Formats left out of the Library (`formats::KINDS`).
    pub hidden_formats: Vec<String>,
    /// Library's look is kept for each view on its own, in `views`.
    pub view_per_tab: bool,
    pub views: std::collections::BTreeMap<String, crate::store::LibraryView>,
    /// In a folder, books of one series share a tile.
    pub series_folders: bool,
    pub badge_favorite: bool,
    pub badge_new: bool,
    /// The page's tones by day and at night.
    pub themes: (Tone, Tone),
    /// Plugins pinned to the launcher, by folder name.
    pub pinned: Vec<String>,
    /// The setup import ran or was turned down.
    pub import_offered: bool,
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
            customs: Vec::new(),
            presets: Vec::new(),
            schedule: Schedule::default(),
            lockdown: Lockdown::default(),
            incognito: false,
            hidden_formats: Vec::new(),
            view_per_tab: false,
            views: Default::default(),
            series_folders: false,
            badge_favorite: true,
            badge_new: false,
            themes: plain_themes(),
            tab_labels: true,
            clock_24h: false,
            pinned: Vec::new(),
            import_offered: false,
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
        config.publish();
        config
    }
    fn publish(&self) {
        let live = Live { hidden: self.hidden_formats.clone(), incognito: self.incognito, lockdown: self.lockdown, themes: self.themes };
        *LIVE.write().unwrap_or_else(|e| e.into_inner()) = Some(live);
    }
    pub fn tab_label(&self, tab: Tab) -> String {
        match tab {
            Tab::Custom(i) => self.customs.get(usize::from(i)).map_or_else(String::new, |c| c.title.clone()),
            tab => tab.label().into(),
        }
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
            Launch::Folder { items, .. } => {
                items.retain_mut(kept);
                true
            }
        });
    }
    /// Home is always reachable, the bar never overflows, and nothing shows twice.
    fn fix(&mut self) {
        let mut seen = Vec::new();
        self.tabs.retain(|t| !seen.contains(t) && { seen.push(*t); true });
        if !self.tabs.contains(&Tab::Home) {
            self.tabs.insert(0, Tab::Home);
        }
        self.tabs.truncate(MAX_TABS);
        let customs = self.customs.len();
        self.tabs.retain(|t| !matches!(t, Tab::Custom(i) if usize::from(*i) >= customs));
        self.stats.truncate(3);
        self.quote_size = self.quote_size.clamp(6.0, 40.0);
        let mut seen = Vec::new();
        self.home.retain(|p| !seen.contains(&p.widget) && { seen.push(p.widget); true });
        for p in &mut self.home {
            p.size = p.size.clamp(1, SIZES);
        }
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
        let schedule = config.schedule.clone();
        edit(&mut config);
        if config.schedule != schedule {
            SCHEDULE.store(true, std::sync::atomic::Ordering::Relaxed);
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
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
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
        let custom = |t: &str| Custom { title: t.into(), target: Target::Plugin(t.into()) };
        let mut c = Config { customs: vec![custom("a"), custom("b")], ..Config::default() };
        c.tabs = vec![Tab::Home, Tab::Custom(0), Tab::Custom(1)];
        c.controls = Some(vec![Do::View(Tab::Custom(1))]);
        c.remove_custom(0);
        assert_eq!(c.tabs, [Tab::Home, Tab::Custom(0)]);
        assert_eq!((c.tab_label(Tab::Custom(0)), c.controls), ("b".into(), Some(vec![Do::View(Tab::Custom(0))])));
    }
}
