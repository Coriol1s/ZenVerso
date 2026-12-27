//! How the app looks beyond what Verso's settings cover: grids, the tab bar,
//! the status line, the page counter and the wallpaper. Part of `zen.json`.
use serde::{Deserialize, Serialize};

/// How the open tab is marked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Active {
    #[default]
    Underline,
    Filled,
    Outlined,
}
/// How a list shows which page it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paging {
    #[default]
    Number,
    Dots,
    Bar,
}
/// A part of the status line over Home.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Time,
    Date,
    Battery,
    Wifi,
    Disk,
    Memory,
    Incognito,
    /// `Look::status_text`.
    Text,
}
impl Slot {
    pub const ALL: [Slot; 8] =
        [Slot::Time, Slot::Date, Slot::Battery, Slot::Wifi, Slot::Disk, Slot::Memory, Slot::Incognito, Slot::Text];
    pub fn label(self) -> &'static str {
        match self {
            Slot::Time => "Time",
            Slot::Date => "Date",
            Slot::Battery => "Battery",
            Slot::Wifi => "Wi-Fi",
            Slot::Disk => "Free space",
            Slot::Memory => "Free memory",
            Slot::Incognito => "Incognito",
            Slot::Text => "Your own text",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Library covers across and down, upright and on its side; 0 fits them
    /// to the screen. Then the rows of the list.
    pub grid: (u8, u8),
    pub grid_wide: (u8, u8),
    pub list_rows: u8,
    pub round_covers: bool,
    pub dim_finished: bool,
    pub badge_pages: bool,
    pub paging: Paging,
    pub active: Active,
    pub bar_border: bool,
    pub bar_icons: bool,
    /// 1 to 3.
    pub bar_icon_size: u8,
    /// Names under the round buttons.
    pub button_labels: bool,
    pub light_slider: bool,
    /// The menu's tabs run from right to left.
    pub mirrored: bool,
    /// The menu opens on the Launcher.
    pub launcher_first: bool,
    /// Lines behind the open menu.
    pub hatch: bool,
    /// Strength of `wallpaper.jpg` or `.png` in percent; 0 is off.
    pub wallpaper: u8,
    pub status: bool,
    /// What the status line shows at the left, middle and right.
    pub slots: [Option<Slot>; 3],
    pub status_text: String,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            grid: (0, 0),
            grid_wide: (0, 0),
            list_rows: 0,
            round_covers: false,
            dim_finished: false,
            badge_pages: false,
            paging: Paging::Number,
            active: Active::Underline,
            bar_border: false,
            bar_icons: true,
            bar_icon_size: 2,
            button_labels: true,
            light_slider: true,
            mirrored: false,
            launcher_first: false,
            hatch: false,
            wallpaper: 0,
            status: false,
            slots: [Some(Slot::Time), None, Some(Slot::Battery)],
            status_text: String::new(),
        }
    }
}

/// `wallpaper.jpg` or `.png` in the data folder, filling `w` by `h` in gray
/// and paled to `strength` percent.
pub fn wallpaper(dir: &std::path::Path, (w, h): (u32, u32), strength: u8) -> Option<Vec<u8>> {
    let path = ["wallpaper.jpg", "wallpaper.jpeg", "wallpaper.png"].iter().map(|n| dir.join(n)).find(|p| p.is_file())?;
    let picture = picture(&path, (w, h))?;
    let strength = u32::from(strength.min(100));
    Some(picture.into_iter().map(|v| (255 - (255 - u32::from(v)) * strength / 100) as u8).collect())
}
/// A picture file filling `w` by `h` in gray, its overflow cropped.
pub fn picture(path: &std::path::Path, (w, h): (u32, u32)) -> Option<Vec<u8>> {
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (pw, ph) = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
    if u64::from(pw) * u64::from(ph) > 40_000_000 || w == 0 || h == 0 {
        log::warn!("picture too large: {pw}x{ph}");
        return None;
    }
    let picture = reader.decode().inspect_err(|e| log::warn!("reading a picture: {e}")).ok()?;
    Some(picture.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_luma8().into_raw())
}
