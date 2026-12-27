//! SVG icons, rendered with resvg at whatever size is needed so they stay
//! crisp at 300 dpi. Icons are drawn as a coverage mask, so they can be any gray.

use std::collections::HashMap;

use resvg::{tiny_skia, usvg};

use super::Canvas;
use crate::geom::Rect;

/// The Lucide icons in `assets/icons/`.
#[allow(dead_code)] // some are for screens still to come (library, settings)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    ArrowLeft,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    List,
    TextSize,
    Settings,
    Sun,
    Moon,
    Close,
    Check,
    BookOpen,
    Info,
    Menu,
    Exit,
    Folder,
    FolderPlus,
    Pencil,
    SquareCheck,
    FolderInput,
    ClipboardPaste,
    Search,
    Trash,
    Battery,
    BatteryCharging,
    Globe,
    Wifi,
    Bluetooth,
    Transfer,
    Home,
    Refresh,
    Flame,
    Terminal,
    Portrait,
    Landscape,
    Expand,
    Collapse,
    Highlighter,
    /// The highlight styles (Lucide `underline` and `strikethrough`); a
    /// fill is `Highlighter`.
    Underline,
    Strikethrough,
    Extend,
    Bookmark,
    BookmarkFilled,
    /// The library sort button (Lucide `arrow-down-up`).
    Sort,
    /// The mark on a bookmarked page: a filled ribbon about 3.4 × 5.5 mm,
    /// flat at the top so it hangs from the screen edge.
    BookmarkRibbon,
    /// The Top Drawer's Sleep tile.
    Power,
    /// The Top Drawer's Report tile (Lucide `triangle-alert`).
    Report,
    /// Home's Reading stats card (Lucide `bar-chart-2`).
    BarChart,
    /// The image viewer's zoom steps (Lucide `minus` and `plus`).
    ZoomOut,
    ZoomIn,
    /// The image viewer's quarter turn (Lucide `rotate-cw-square`).
    Rotate,
    /// The image viewer's blank-margin trim (Lucide `crop`).
    Crop,
    /// Page layout: a page with top and bottom bars.
    Layout,
    /// Pin / unpin a book in Home's Recent books row (Lucide `pin` / `pin-off`).
    Pin,
    PinOff,
    /// The Top Drawer's Sync tile (Lucide `refresh-cw`).
    Sync,
    /// The Top Drawer's Screenshot tile (Lucide `camera`).
    Camera,
    /// The top bar's Catalogs button (Lucide `library`).
    Library,
    // ZenOS's own icons, for its tabs.
    Authors,
    Series,
    Tags,
    Shelves,
    Launcher,
    Plug,
    Stats,
    // Its pull-down menu's tabs and Controls, and Home.
    ZenControls,
    ZenFiles,
    ZenGear,
    ZenTools,
    ZenSearch,
    ZenMenu,
    ZenRing,
    ZenHome,
    ZenLibrary,
    ZenFlame,
    ZenWifi,
    ZenExit,
    ZenSleep,
    ZenRestart,
    ZenSun,
    ZenWarmth,
    ZenChevronUp,
}

impl Icon {
    #[cfg(test)]
    pub const ALL: [Icon; 83] = [
        Icon::ArrowLeft,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::List,
        Icon::TextSize,
        Icon::Settings,
        Icon::Sun,
        Icon::Moon,
        Icon::Close,
        Icon::Check,
        Icon::BookOpen,
        Icon::Info,
        Icon::Menu,
        Icon::Exit,
        Icon::Folder,
        Icon::FolderPlus,
        Icon::Pencil,
        Icon::SquareCheck,
        Icon::FolderInput,
        Icon::ClipboardPaste,
        Icon::Search,
        Icon::Trash,
        Icon::Battery,
        Icon::BatteryCharging,
        Icon::Globe,
        Icon::Wifi,
        Icon::Bluetooth,
        Icon::Transfer,
        Icon::Home,
        Icon::Refresh,
        Icon::Flame,
        Icon::Terminal,
        Icon::Portrait,
        Icon::Landscape,
        Icon::Expand,
        Icon::Collapse,
        Icon::Highlighter,
        Icon::Underline,
        Icon::Strikethrough,
        Icon::Extend,
        Icon::Bookmark,
        Icon::BookmarkFilled,
        Icon::BookmarkRibbon,
        Icon::Sort,
        Icon::Power,
        Icon::Report,
        Icon::BarChart,
        Icon::ZoomOut,
        Icon::ZoomIn,
        Icon::Rotate,
        Icon::Crop,
        Icon::Layout,
        Icon::Pin,
        Icon::PinOff,
        Icon::Sync,
        Icon::Camera,
        Icon::Library,
        Icon::Authors,
        Icon::Series,
        Icon::Tags,
        Icon::Shelves,
        Icon::Launcher,
        Icon::Plug,
        Icon::Stats,
        Icon::ZenControls,
        Icon::ZenFiles,
        Icon::ZenGear,
        Icon::ZenTools,
        Icon::ZenSearch,
        Icon::ZenMenu,
        Icon::ZenRing,
        Icon::ZenHome,
        Icon::ZenLibrary,
        Icon::ZenFlame,
        Icon::ZenWifi,
        Icon::ZenExit,
        Icon::ZenSleep,
        Icon::ZenRestart,
        Icon::ZenSun,
        Icon::ZenWarmth,
        Icon::ZenChevronUp,
    ];

    /// The name a reader's own file replaces it under.
    fn file(self) -> &'static str {
        match self {
            Icon::Authors => "tab_authors",
            Icon::Series => "tab_series",
            Icon::Tags => "tab_tags",
            Icon::Shelves => "library_shelves",
            Icon::Launcher => "app_launcher",
            Icon::Plug => "settings_power_plug",
            Icon::Stats => "tab_stats",
            Icon::ZenControls => "quicksettings",
            Icon::ZenFiles => "settings_file_cabinet",
            Icon::ZenGear => "settings_cog",
            Icon::ZenTools => "settings_tools",
            Icon::ZenSearch => "quick_search",
            Icon::ZenMenu => "app_menu",
            Icon::ZenRing => "zen_ui",
            Icon::ZenHome => "home",
            Icon::ZenLibrary => "library",
            Icon::ZenFlame => "flame",
            Icon::ZenWifi => "quick_wifi",
            Icon::ZenExit => "quick_exit",
            Icon::ZenSleep => "quick_sleep",
            Icon::ZenRestart => "quick_restart",
            Icon::ZenSun => "sun",
            Icon::ZenWarmth => "warmth",
            Icon::ZenChevronUp => "large_chevron_up",
            Icon::ArrowLeft => "arrow-left",
            Icon::ChevronLeft => "chevron-left",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronUp => "chevron-up",
            Icon::List => "list",
            Icon::TextSize => "a-large-small",
            Icon::Settings => "settings",
            Icon::Sun => "sun",
            Icon::Moon => "moon",
            Icon::Close => "x",
            Icon::Check => "check",
            Icon::BookOpen => "book-open",
            Icon::Info => "info",
            Icon::Menu => "menu",
            Icon::Exit => "log-out",
            Icon::Search => "search",
            Icon::Folder => "folder",
            Icon::FolderPlus => "folder-plus",
            Icon::SquareCheck => "square-check",
            Icon::FolderInput => "folder-input",
            Icon::ClipboardPaste => "clipboard-paste",
            Icon::Pencil => "pencil",
            Icon::Trash => "trash-2",
            Icon::Battery => "battery",
            Icon::BatteryCharging => "battery-charging",
            Icon::Globe => "globe",
            Icon::Wifi => "wifi",
            Icon::Bluetooth => "bluetooth",
            Icon::Transfer => "arrow-left-right",
            Icon::Home => "house",
            Icon::Refresh => "rotate-cw",
            Icon::Flame => "flame",
            Icon::Terminal => "terminal",
            Icon::Portrait => "portrait",
            Icon::Landscape => "landscape",
            Icon::Expand => "maximize-2",
            Icon::Collapse => "minimize-2",
            Icon::Highlighter => "highlighter",
            Icon::Underline => "underline",
            Icon::Strikethrough => "strikethrough",
            Icon::Extend => "move-horizontal",
            Icon::Bookmark => "bookmark",
            Icon::BookmarkFilled => "bookmark-filled",
            Icon::BookmarkRibbon => "bookmark-ribbon",
            Icon::Sort => "arrow-down-up",
            Icon::Power => "power",
            Icon::Report => "triangle-alert",
            Icon::BarChart => "bar-chart-2",
            Icon::ZoomOut => "minus",
            Icon::ZoomIn => "plus",
            Icon::Rotate => "rotate-cw-square",
            Icon::Crop => "crop",
            Icon::Layout => "layout",
            Icon::Pin => "pin",
            Icon::PinOff => "pin-off",
            Icon::Sync => "refresh-cw",
            Icon::Camera => "camera",
            Icon::Library => "library",
        }
    }
    fn svg(self) -> &'static str {
        match self {
            Icon::Authors => include_str!("../../../../assets/icons/zen/tab_authors.svg"),
            Icon::Series => include_str!("../../../../assets/icons/zen/tab_series.svg"),
            Icon::Tags => include_str!("../../../../assets/icons/zen/tab_tags.svg"),
            Icon::Shelves => include_str!("../../../../assets/icons/zen/library_shelves.svg"),
            Icon::Launcher => include_str!("../../../../assets/icons/zen/app_launcher.svg"),
            Icon::Plug => include_str!("../../../../assets/icons/zen/settings_power_plug.svg"),
            Icon::Stats => include_str!("../../../../assets/icons/zen/tab_stats.svg"),
            Icon::ZenControls => include_str!("../../../../assets/icons/zen/quicksettings.svg"),
            Icon::ZenFiles => include_str!("../../../../assets/icons/zen/settings_file_cabinet.svg"),
            Icon::ZenGear => include_str!("../../../../assets/icons/zen/settings_cog.svg"),
            Icon::ZenTools => include_str!("../../../../assets/icons/zen/settings_tools.svg"),
            Icon::ZenSearch => include_str!("../../../../assets/icons/zen/quick_search.svg"),
            Icon::ZenMenu => include_str!("../../../../assets/icons/zen/app_menu.svg"),
            Icon::ZenRing => include_str!("../../../../assets/icons/zen/zen_ui.svg"),
            Icon::ZenHome => include_str!("../../../../assets/icons/zen/home.svg"),
            Icon::ZenLibrary => include_str!("../../../../assets/icons/zen/library.svg"),
            Icon::ZenFlame => include_str!("../../../../assets/icons/zen/flame.svg"),
            Icon::ZenWifi => include_str!("../../../../assets/icons/zen/quick_wifi.svg"),
            Icon::ZenExit => include_str!("../../../../assets/icons/zen/quick_exit.svg"),
            Icon::ZenSleep => include_str!("../../../../assets/icons/zen/quick_sleep.svg"),
            Icon::ZenRestart => include_str!("../../../../assets/icons/zen/quick_restart.svg"),
            Icon::ZenSun => include_str!("../../../../assets/icons/zen/sun.svg"),
            Icon::ZenWarmth => include_str!("../../../../assets/icons/zen/warmth.svg"),
            Icon::ZenChevronUp => include_str!("../../../../assets/icons/zen/large_chevron_up.svg"),
            Icon::ArrowLeft => include_str!("../../../../assets/icons/arrow-left.svg"),
            Icon::ChevronLeft => include_str!("../../../../assets/icons/chevron-left.svg"),
            Icon::ChevronRight => include_str!("../../../../assets/icons/chevron-right.svg"),
            Icon::ChevronDown => include_str!("../../../../assets/icons/chevron-down.svg"),
            Icon::ChevronUp => include_str!("../../../../assets/icons/chevron-up.svg"),
            Icon::List => include_str!("../../../../assets/icons/list.svg"),
            Icon::TextSize => include_str!("../../../../assets/icons/a-large-small.svg"),
            Icon::Settings => include_str!("../../../../assets/icons/settings.svg"),
            Icon::Sun => include_str!("../../../../assets/icons/sun.svg"),
            Icon::Moon => include_str!("../../../../assets/icons/moon.svg"),
            Icon::Close => include_str!("../../../../assets/icons/x.svg"),
            Icon::Check => include_str!("../../../../assets/icons/check.svg"),
            Icon::BookOpen => include_str!("../../../../assets/icons/book-open.svg"),
            Icon::Info => include_str!("../../../../assets/icons/info.svg"),
            Icon::Menu => include_str!("../../../../assets/icons/menu.svg"),
            Icon::Exit => include_str!("../../../../assets/icons/log-out.svg"),
            Icon::Search => include_str!("../../../../assets/icons/search.svg"),
            Icon::Folder => include_str!("../../../../assets/icons/folder.svg"),
            Icon::FolderPlus => include_str!("../../../../assets/icons/folder-plus.svg"),
            Icon::SquareCheck => include_str!("../../../../assets/icons/square-check.svg"),
            Icon::FolderInput => include_str!("../../../../assets/icons/folder-input.svg"),
            Icon::ClipboardPaste => include_str!("../../../../assets/icons/clipboard-paste.svg"),
            Icon::Pencil => include_str!("../../../../assets/icons/pencil.svg"),
            Icon::Trash => include_str!("../../../../assets/icons/trash-2.svg"),
            Icon::Battery => include_str!("../../../../assets/icons/battery.svg"),
            Icon::BatteryCharging => include_str!("../../../../assets/icons/battery-charging.svg"),
            Icon::Globe => include_str!("../../../../assets/icons/globe.svg"),
            Icon::Wifi => include_str!("../../../../assets/icons/wifi.svg"),
            Icon::Bluetooth => include_str!("../../../../assets/icons/bluetooth.svg"),
            Icon::Transfer => include_str!("../../../../assets/icons/arrow-left-right.svg"),
            Icon::Home => include_str!("../../../../assets/icons/house.svg"),
            Icon::Refresh => include_str!("../../../../assets/icons/rotate-cw.svg"),
            Icon::Flame => include_str!("../../../../assets/icons/flame.svg"),
            Icon::Terminal => include_str!("../../../../assets/icons/terminal.svg"),
            Icon::Portrait => include_str!("../../../../assets/icons/portrait.svg"),
            Icon::Landscape => include_str!("../../../../assets/icons/landscape.svg"),
            Icon::Expand => include_str!("../../../../assets/icons/maximize-2.svg"),
            Icon::Collapse => include_str!("../../../../assets/icons/minimize-2.svg"),
            Icon::Highlighter => include_str!("../../../../assets/icons/highlighter.svg"),
            Icon::Underline => include_str!("../../../../assets/icons/underline.svg"),
            Icon::Strikethrough => include_str!("../../../../assets/icons/strikethrough.svg"),
            Icon::Extend => include_str!("../../../../assets/icons/move-horizontal.svg"),
            Icon::Bookmark => include_str!("../../../../assets/icons/bookmark.svg"),
            Icon::BookmarkFilled => include_str!("../../../../assets/icons/bookmark-filled.svg"),
            Icon::BookmarkRibbon => include_str!("../../../../assets/icons/bookmark-ribbon.svg"),
            Icon::Sort => include_str!("../../../../assets/icons/arrow-down-up.svg"),
            Icon::Power => include_str!("../../../../assets/icons/power.svg"),
            Icon::Report => include_str!("../../../../assets/icons/triangle-alert.svg"),
            Icon::BarChart => include_str!("../../../../assets/icons/bar-chart-2.svg"),
            Icon::ZoomOut => include_str!("../../../../assets/icons/minus.svg"),
            Icon::ZoomIn => include_str!("../../../../assets/icons/plus.svg"),
            Icon::Rotate => include_str!("../../../../assets/icons/rotate-cw-square.svg"),
            Icon::Crop => include_str!("../../../../assets/icons/crop.svg"),
            Icon::Layout => include_str!("../../../../assets/icons/layout.svg"),
            Icon::Pin => include_str!("../../../../assets/icons/pin.svg"),
            Icon::PinOff => include_str!("../../../../assets/icons/pin-off.svg"),
            Icon::Sync => include_str!("../../../../assets/icons/refresh-cw.svg"),
            Icon::Camera => include_str!("../../../../assets/icons/camera.svg"),
            Icon::Library => include_str!("../../../../assets/icons/library.svg"),
        }
    }
}

#[derive(Default)]
pub struct IconRenderer {
    /// Rendered masks by icon and size, so redraws are just a blit.
    masks: HashMap<(Icon, u32, u32), Vec<u8>>,
}

/// The reader's own icons: `.svg` files in the data folder's `icons`, under
/// the names of ZenVerso's own files. Set once, at the start.
static CUSTOM: std::sync::OnceLock<std::collections::HashMap<String, String>> = std::sync::OnceLock::new();
pub fn load_custom(dir: &std::path::Path) {
    let read = |e: std::fs::DirEntry| {
        let name = e.file_name().to_string_lossy().strip_suffix(".svg")?.to_owned();
        let small = e.metadata().ok()?.len() < 256 * 1024;
        Some((name, std::fs::read_to_string(e.path()).ok().filter(|_| small)?))
    };
    let _ = CUSTOM.set(std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(read).collect());
}

impl IconRenderer {
    pub fn custom_count() -> usize {
        CUSTOM.get().map_or(0, |c| c.len())
    }
    /// Draws `icon` scaled to fit `rect`, centred.
    pub fn draw(&mut self, canvas: &mut Canvas, icon: Icon, rect: Rect, gray: u8) {
        if rect.is_empty() {
            return;
        }
        let (w, h) = (rect.w as u32, rect.h as u32);
        let mask = self.masks.entry((icon, w, h)).or_insert_with(|| render_mask(icon, w, h));
        canvas.blend_mask(rect.x, rect.y, w, h, mask, gray, rect);
    }
}

fn render_mask(icon: Icon, w: u32, h: u32) -> Vec<u8> {
    let options = usvg::Options::default();
    let custom = CUSTOM.get().and_then(|c| c.get(icon.file()));
    let custom = custom.and_then(|svg| usvg::Tree::from_str(svg, &options).ok());
    let tree = custom
        .unwrap_or_else(|| usvg::Tree::from_str(icon.svg(), &options).expect("bundled icon is valid SVG"));
    let size = tree.size();
    let scale = (w as f32 / size.width()).min(h as f32 / size.height());
    let dx = (w as f32 - size.width() * scale) / 2.0;
    let dy = (h as f32 - size.height() * scale) / 2.0;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).expect("icon size is non-zero");
    let transform = tiny_skia::Transform::from_translate(dx, dy).pre_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.pixels().iter().map(|p| p.alpha()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_render() {
        for icon in Icon::ALL {
            let mask = render_mask(icon, 48, 48);
            assert!(mask.iter().any(|&a| a > 200), "{icon:?} is blank");
        }
    }
}
