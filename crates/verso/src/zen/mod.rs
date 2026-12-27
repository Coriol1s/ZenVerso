//! What ZenVerso adds to Verso: the ZenOS-style Home and tab bar
//! (`zen.json`), KOReader plugins (`host`, `plugins`), bringing over an
//! existing Verso and ZenOS setup (`import`), and settings backups (`backup`).
//! Its screens are in `screens/zen`.
pub mod backup;
pub mod host;
pub mod import;
pub mod plugins;
pub mod sources;

/// The launcher script starts the app again on this exit code.
pub const RESTART: i32 = verso_update::launcher::EXIT_RESTART;

use crate::gfx::Icon;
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
}
impl Tab {
    pub const ALL: [Tab; 13] = [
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
            Tab::Settings => Icon::Settings,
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
        config
    }
    /// Home is always reachable, the bar never overflows, and nothing shows twice.
    fn fix(&mut self) {
        let mut seen = Vec::new();
        self.tabs.retain(|t| !seen.contains(t) && { seen.push(*t); true });
        if !self.tabs.contains(&Tab::Home) {
            self.tabs.insert(0, Tab::Home);
        }
        self.tabs.truncate(MAX_TABS);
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
        edit(&mut config);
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
}
