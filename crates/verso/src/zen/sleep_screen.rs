//! Customisable Sleep Screen: renders book cover metadata, reading progress,
//! reading statistics (today's minutes/pages and streak), battery, clock, and
//! custom layout overlays directly during ZenVerso's sleep/suspend pass.
use crate::geom::Rect;
use crate::gfx::{Family, HAlign, Icon, TextStyle, Weight};
use crate::library::covers::CoverImage;
use crate::net::Client;
use crate::platform::Battery;
use crate::stats::aggregate::{Goal, History};
use crate::store::Store;
use crate::ui::theme::{INK, INK2, LINE, PAPER};
use crate::ui::widget::DrawCx;
use anyhow::{Context, Result, ensure};
use image::{GrayImage, imageops::FilterType};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Permanent release asset URL for the 1,025-Pokémon PW5 greyscale Pokédex sleep screen pack (~37 MB).
pub const POKEDEX_PACK_URL: &str =
    "https://github.com/Coriol1s/ZenVerso/releases/download/pokedex-1025/pokedex-all-1025-kindle-pw5.zip";
const POKEDEX_ZIP_LIMIT: u64 = 100 * 1024 * 1024;
const SLEEP_DIR_NAME: &str = "sleep-screens";
const POKEDEX_ZIP_NAME: &str = "pokedex-1025.zip";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepSource {
    #[default]
    Default,
    Pokedex,
    Folder,
}

impl SleepSource {
    pub const ALL: [SleepSource; 3] = [SleepSource::Default, SleepSource::Pokedex, SleepSource::Folder];

    pub fn label(self) -> &'static str {
        match self {
            SleepSource::Default => "Book cover / Verso default",
            SleepSource::Pokedex => "Pokédex (All 1,025 Pokémon)",
            SleepSource::Folder => "Custom image folder",
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepPickOrder {
    #[default]
    Random,
    InOrder,
}

impl SleepPickOrder {
    pub fn label(self) -> &'static str {
        match self {
            SleepPickOrder::Random => "Random",
            SleepPickOrder::InOrder => "In order",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            SleepPickOrder::Random => SleepPickOrder::InOrder,
            SleepPickOrder::InOrder => SleepPickOrder::Random,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PokedexGen {
    #[default]
    All,
    Gen1,
    Gen2,
    Gen3,
    Gen4,
    Gen5,
    Gen6,
    Gen7,
    Gen8,
    Gen9,
}

impl PokedexGen {
    pub const ALL: [PokedexGen; 10] = [
        PokedexGen::All,
        PokedexGen::Gen1,
        PokedexGen::Gen2,
        PokedexGen::Gen3,
        PokedexGen::Gen4,
        PokedexGen::Gen5,
        PokedexGen::Gen6,
        PokedexGen::Gen7,
        PokedexGen::Gen8,
        PokedexGen::Gen9,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PokedexGen::All => "All regions (#1–1025)",
            PokedexGen::Gen1 => "Gen I · Kanto (#1–151)",
            PokedexGen::Gen2 => "Gen II · Johto (#152–251)",
            PokedexGen::Gen3 => "Gen III · Hoenn (#252–386)",
            PokedexGen::Gen4 => "Gen IV · Sinnoh (#387–493)",
            PokedexGen::Gen5 => "Gen V · Unova (#494–649)",
            PokedexGen::Gen6 => "Gen VI · Kalos (#650–721)",
            PokedexGen::Gen7 => "Gen VII · Alola (#722–809)",
            PokedexGen::Gen8 => "Gen VIII · Galar (#810–905)",
            PokedexGen::Gen9 => "Gen IX · Paldea (#906–1025)",
        }
    }

    pub fn range(self) -> (u32, u32) {
        match self {
            PokedexGen::All => (1, 1025),
            PokedexGen::Gen1 => (1, 151),
            PokedexGen::Gen2 => (152, 251),
            PokedexGen::Gen3 => (252, 386),
            PokedexGen::Gen4 => (387, 493),
            PokedexGen::Gen5 => (494, 649),
            PokedexGen::Gen6 => (650, 721),
            PokedexGen::Gen7 => (722, 809),
            PokedexGen::Gen8 => (810, 905),
            PokedexGen::Gen9 => (906, 1025),
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|g| *g == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepLayout {
    #[default]
    FooterBar,
    TopAndBottom,
    CornerCard,
    CenteredCard,
}

impl SleepLayout {
    pub const ALL: [SleepLayout; 4] =
        [SleepLayout::FooterBar, SleepLayout::TopAndBottom, SleepLayout::CornerCard, SleepLayout::CenteredCard];

    pub fn label(self) -> &'static str {
        match self {
            SleepLayout::FooterBar => "Bottom banner",
            SleepLayout::TopAndBottom => "Top & bottom bars",
            SleepLayout::CornerCard => "Bottom card",
            SleepLayout::CenteredCard => "Centered card",
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SleepScreenConfig {
    pub enabled: bool,
    pub source: SleepSource,
    pub order: SleepPickOrder,
    pub pokedex_gen: PokedexGen,
    pub custom_folder: String,
    /// When false, Pokédex and custom art show clean full-screen without an overlay banner.
    pub overlay_on_art: bool,
    pub layout: SleepLayout,
    pub show_title: bool,
    pub show_author: bool,
    pub show_progress: bool,
    pub show_stats: bool,
    pub show_battery: bool,
    pub show_clock: bool,
    pub invert_banner: bool,
    pub custom_note: String,
}

impl Default for SleepScreenConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            source: SleepSource::Default,
            order: SleepPickOrder::Random,
            pokedex_gen: PokedexGen::All,
            custom_folder: String::new(),
            overlay_on_art: false,
            layout: SleepLayout::FooterBar,
            show_title: true,
            show_author: true,
            show_progress: true,
            show_stats: true,
            show_battery: true,
            show_clock: true,
            invert_banner: false,
            custom_note: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SleepContext {
    pub title: String,
    pub author: String,
    pub progress_pct: Option<u8>,
    pub today_mins: u64,
    pub today_pages: u64,
    pub streak_days: u32,
    pub battery: Option<Battery>,
    pub clock_24h: bool,
}

impl SleepContext {
    pub fn collect(store: &Store, battery: Option<Battery>, clock_24h: bool) -> Self {
        let mut ctx = Self { battery, clock_24h, ..Self::default() };
        if let Some(home) = store.home_summary()
            && let Some(entry) = home.resume()
        {
            ctx.title = entry.book.metadata.title.clone();
            ctx.author = entry.book.metadata.authors.clone();
            ctx.progress_pct =
                Some(if entry.status.finished { 100 } else { ((entry.status.progress + 50) / 100).min(100) as u8 });
        }
        let history = History::load(&store.root(), crate::stats::Day::today());
        let today = history.totals_on(history.today());
        let goal = Goal::from_settings(&store.settings());
        ctx.today_mins = today.secs / 60;
        ctx.today_pages = today.pages;
        ctx.streak_days = history.streaks(goal).current;
        ctx
    }
}

/// Draws the customisable sleep screen overlay onto `cx.canvas` over whatever
/// base cover/picture/title Verso just painted.
pub fn draw_overlay(cx: &mut DrawCx, cfg: &SleepScreenConfig, ctx: &SleepContext, bounds: Rect) {
    if !cfg.enabled {
        return;
    }
    let t = cx.theme;
    let bg = if cfg.invert_banner { INK } else { PAPER };
    let fg = if cfg.invert_banner { PAPER } else { INK };
    let fg_sub = if cfg.invert_banner { LINE } else { INK2 };
    let track = if cfg.invert_banner { INK2 } else { LINE };
    let border = if cfg.invert_banner { PAPER } else { INK };

    let status_line = format_status_line(cfg, ctx);
    let stats_line = format_stats_line(cfg, ctx);
    let title_line = if cfg.show_title { ctx.title.as_str() } else { "" };
    let author_line = if cfg.show_author { ctx.author.as_str() } else { "" };
    let note_line = cfg.custom_note.trim();
    let progress = cfg.show_progress.then_some(ctx.progress_pct).flatten();

    let pad = t.mm(4.0);

    match cfg.layout {
        SleepLayout::TopAndBottom => {
            if !status_line.is_empty() || !note_line.is_empty() {
                let top_h = t.mm(11.0);
                let top = Rect::new(bounds.x, bounds.y, bounds.w, top_h);
                cx.fill(top, bg);
                cx.fill(Rect::new(top.x, top.bottom() - t.hairline, top.w, t.hairline), border);
                let text = if !note_line.is_empty() && !status_line.is_empty() {
                    format!("{note_line}  ·  {status_line}")
                } else if !note_line.is_empty() {
                    note_line.to_owned()
                } else {
                    status_line.clone()
                };
                let style = TextStyle::new(t.small.size, Weight::SemiBold, Family::Sans).gray(fg);
                cx.line(&text, style, top.inset_xy(pad, 0), HAlign::Center);
            }
            let foot_h = t.mm(30.0);
            draw_footer_card(
                cx,
                Rect::new(bounds.x, bounds.bottom() - foot_h, bounds.w, foot_h),
                false,
                bg,
                fg,
                fg_sub,
                track,
                border,
                title_line,
                author_line,
                &stats_line,
                "",
                progress,
            );
        }
        SleepLayout::FooterBar => {
            let h = t.mm(32.0);
            let footer = Rect::new(bounds.x, bounds.bottom() - h, bounds.w, h);
            let second_line = join_non_empty(&[&status_line, note_line]);
            let (meta, note) = if stats_line.is_empty() {
                (second_line.as_str(), "")
            } else {
                (stats_line.as_str(), second_line.as_str())
            };
            draw_footer_card(
                cx,
                footer,
                false,
                bg,
                fg,
                fg_sub,
                track,
                border,
                title_line,
                author_line,
                meta,
                note,
                progress,
            );
        }
        SleepLayout::CornerCard => {
            let card_w = (bounds.w - 2 * t.mm(8.0)).min(t.mm(105.0));
            let card_h = t.mm(32.0);
            let card =
                Rect::new(bounds.x + (bounds.w - card_w) / 2, bounds.bottom() - card_h - t.mm(8.0), card_w, card_h);
            let extra = join_non_empty(&[&stats_line, &status_line]);
            draw_footer_card(
                cx,
                card,
                true,
                bg,
                fg,
                fg_sub,
                track,
                border,
                title_line,
                author_line,
                &extra,
                note_line,
                progress,
            );
        }
        SleepLayout::CenteredCard => {
            let card_w = (bounds.w - 2 * t.mm(10.0)).min(t.mm(110.0));
            let card_h = t.mm(34.0);
            let card =
                Rect::new(bounds.x + (bounds.w - card_w) / 2, bounds.y + (bounds.h - card_h) / 2, card_w, card_h);
            let extra = join_non_empty(&[&stats_line, &status_line]);
            draw_footer_card(
                cx,
                card,
                true,
                bg,
                fg,
                fg_sub,
                track,
                border,
                title_line,
                author_line,
                &extra,
                note_line,
                progress,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_footer_card(
    cx: &mut DrawCx,
    rect: Rect,
    rounded: bool,
    bg: u8,
    fg: u8,
    fg_sub: u8,
    track: u8,
    border: u8,
    title: &str,
    author: &str,
    meta: &str,
    note: &str,
    progress_pct: Option<u8>,
) {
    if title.is_empty() && author.is_empty() && meta.is_empty() && note.is_empty() && progress_pct.is_none() {
        return;
    }
    let t = cx.theme;
    if rounded {
        cx.canvas.fill_rounded_rect(rect, t.mm(2.2) as f32, bg);
        cx.canvas.stroke_rounded_rect(rect, t.mm(2.2) as f32, t.border as f32, border);
    } else {
        cx.fill(rect, bg);
        cx.fill(Rect::new(rect.x, rect.y, rect.w, t.border), border);
    }
    let inner = rect.inset_xy(t.mm(4.5), t.mm(2.5));
    let mut y = inner.y;
    let title_style = TextStyle::new(t.body.size, Weight::SemiBold, Family::Sans).gray(fg);
    let sub_style = TextStyle::new(t.small.size, Weight::Regular, Family::Sans).gray(fg_sub);

    if !title.is_empty() {
        let h = t.mm(5.5);
        cx.line(title, title_style, Rect::new(inner.x, y, inner.w, h), HAlign::Center);
        y += h;
    }
    if !author.is_empty() {
        let h = t.mm(4.5);
        cx.line(author, sub_style, Rect::new(inner.x, y, inner.w, h), HAlign::Center);
        y += h;
    }
    if let Some(pct) = progress_pct {
        y += t.mm(1.2);
        let bar_h = t.mm(1.3).max(3);
        let pct_w = t.mm(11.0);
        let bar = Rect::new(inner.x, y + (t.mm(4.0) - bar_h) / 2, (inner.w - pct_w - t.mm(2.0)).max(20), bar_h);
        cx.fill(bar, track);
        let fill_w = (bar.w as u32 * u32::from(pct.min(100)) / 100) as i32;
        if fill_w > 0 {
            cx.fill(Rect::new(bar.x, bar.y, fill_w, bar.h), fg);
        }
        cx.line(
            &format!("{pct}%"),
            TextStyle::new(t.caption.size, Weight::SemiBold, Family::Sans).gray(fg),
            Rect::new(bar.right() + t.mm(2.0), y, pct_w, t.mm(4.0)),
            HAlign::Right,
        );
        y += t.mm(4.5);
    }
    if !meta.is_empty() && y + t.mm(4.0) <= inner.bottom() {
        cx.line(meta, sub_style, Rect::new(inner.x, y, inner.w, t.mm(4.5)), HAlign::Center);
        y += t.mm(4.5);
    }
    if !note.is_empty() && y + t.mm(4.0) <= inner.bottom() {
        let icon_sz = t.mm(3.4);
        let _ = (Icon::Moon, icon_sz);
        cx.line(note, sub_style, Rect::new(inner.x, y, inner.w, t.mm(4.2)), HAlign::Center);
    }
}

pub fn format_status_line(cfg: &SleepScreenConfig, ctx: &SleepContext) -> String {
    let mut parts = Vec::new();
    if cfg.show_clock
        && let Some(now) = crate::clock::LocalTime::now()
    {
        if ctx.clock_24h {
            parts.push(format!("{:02}:{:02}", now.hour, now.minute));
        } else {
            let h12 = match now.hour % 12 {
                0 => 12,
                h => h,
            };
            parts.push(format!("{h12}:{:02} {}", now.minute, if now.hour < 12 { "AM" } else { "PM" }));
        }
    }
    if cfg.show_battery
        && let Some(b) = ctx.battery
    {
        parts.push(if b.charging {
            format!("Battery {}% (charging)", b.percent)
        } else {
            format!("Battery {}%", b.percent)
        });
    }
    parts.join(" · ")
}

pub fn format_stats_line(cfg: &SleepScreenConfig, ctx: &SleepContext) -> String {
    if !cfg.show_stats {
        return String::new();
    }
    let mut parts = Vec::new();
    if ctx.today_mins > 0 || ctx.today_pages > 0 {
        let dur = if ctx.today_mins >= 60 {
            format!("{}h {}m", ctx.today_mins / 60, ctx.today_mins % 60)
        } else {
            format!("{}m", ctx.today_mins)
        };
        parts.push(format!("Today: {dur}, {}p", ctx.today_pages));
    }
    if ctx.streak_days > 0 {
        parts.push(format!("{}d streak", ctx.streak_days));
    }
    parts.join(" · ")
}

fn join_non_empty(items: &[&str]) -> String {
    items.iter().copied().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn sleep_screens_dir(store: &Store) -> PathBuf {
    store.root().join(SLEEP_DIR_NAME)
}

pub fn pokedex_zip_path(store: &Store) -> PathBuf {
    sleep_screens_dir(store).join(POKEDEX_ZIP_NAME)
}

pub fn pokedex_dir_path(store: &Store) -> PathBuf {
    sleep_screens_dir(store).join("pokedex")
}

fn is_image_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    !name.starts_with('.')
        && !name.contains("/.")
        && (low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".bmp"))
}

fn dex_number_from_name(name: &str) -> Option<u32> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let digits: String = base.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
}

/// Counts installed Pokédex sleep screen plates (from `pokedex-1025.zip` or
/// extracted `sleep-screens/pokedex/` folder).
pub fn pokedex_count(store: &Store) -> usize {
    let zip_path = pokedex_zip_path(store);
    if let Ok(file) = std::fs::File::open(&zip_path)
        && let Ok(archive) = zip::ZipArchive::new(file)
    {
        return (0..archive.len())
            .filter(|&i| archive.name_for_index(i).and_then(Result::ok).is_some_and(|n| is_image_name(&n)))
            .count();
    }
    let dir = pokedex_dir_path(store);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        return rd.flatten().filter(|e| e.path().is_file() && is_image_name(&e.file_name().to_string_lossy())).count();
    }
    0
}

/// Downloads the greyscale all-1,025 Pokémon Pokédex pack (~37 MB, under 100 MB)
/// atomically into `zenverso/data/sleep-screens/pokedex-1025.zip`.
pub fn download_pokedex_pack(store: &Store) -> Result<usize> {
    let client = Client::new(Duration::from_secs(20), Duration::from_secs(600), true);
    let ans =
        client.get_headers_follow(POKEDEX_PACK_URL, &[], POKEDEX_ZIP_LIMIT).map_err(|e| anyhow::anyhow!("{e}"))?;
    ensure!(ans.status < 400 && !ans.body.is_empty(), "download failed (HTTP {})", ans.status);
    let count = {
        let cursor = std::io::Cursor::new(&ans.body);
        let archive = zip::ZipArchive::new(cursor).context("downloaded file is not a valid zip archive")?;
        (0..archive.len())
            .filter(|&i| archive.name_for_index(i).and_then(Result::ok).is_some_and(|n| is_image_name(&n)))
            .count()
    };
    ensure!(count > 0, "Pokédex zip contained no images");
    let dest = pokedex_zip_path(store);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::store::atomic_bytes(&dest, &ans.body)?;
    Ok(count)
}

/// Resolves a user-configured custom sleep image folder (absolute path or
/// relative to storage root, falling back to `store.root()` on desktop/tests).
pub fn resolve_folder_in(store: &Store, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    if p.is_absolute() {
        return Some(p);
    }
    let root = crate::store::storage_root().unwrap_or_else(|| store.root());
    Some(root.join(trimmed))
}

/// Discovers existing folders on storage that contain sleep screen images
/// (read-only scan; never modifies KOReader or system folders).
pub fn discover_image_folders(store: &Store) -> Vec<(String, usize)> {
    let root = crate::store::storage_root().unwrap_or_else(|| store.root());
    let mut candidates = vec![
        ("zenverso/sleep".to_owned(), root.join("zenverso/sleep")),
        ("zenverso/data/sleep-screens/pokedex".to_owned(), pokedex_dir_path(store)),
        ("screensavers".to_owned(), root.join("screensavers")),
        ("pictures".to_owned(), root.join("pictures")),
        ("koreader/screensavers".to_owned(), root.join("koreader/screensavers")),
        ("koreader/data/screensavers".to_owned(), root.join("koreader/data/screensavers")),
    ];
    // Also check one level inside `screensavers/` and `koreader/screensavers/` (e.g. pokedex subfolders).
    for parent_rel in ["screensavers", "koreader/screensavers", "zenverso/sleep"] {
        let parent = root.join(parent_rel);
        for entry in std::fs::read_dir(&parent).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with('.') {
                    candidates.push((format!("{parent_rel}/{name}"), p));
                }
            }
        }
    }
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (label, path) in candidates {
        if !seen.insert(path.clone()) || !path.is_dir() {
            continue;
        }
        let count = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file() && is_image_name(&e.file_name().to_string_lossy()))
            .count();
        if count > 0 {
            found.push((label, count));
        }
    }
    found
}

fn next_index(store: &Store, key: &str, len: usize, order: SleepPickOrder) -> usize {
    if len <= 1 {
        return 0;
    }
    let cursor_path = sleep_screens_dir(store).join(format!("cursor-{key}.txt"));
    let prev: usize =
        std::fs::read_to_string(&cursor_path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(usize::MAX);
    let idx = match order {
        SleepPickOrder::InOrder => prev.wrapping_add(1) % len,
        SleepPickOrder::Random => {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()) as u64;
            let mut pick = (nanos.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1) >> 17) as usize % len;
            if pick == prev {
                pick = (pick + 1) % len;
            }
            pick
        }
    };
    if let Some(parent) = cursor_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = crate::store::atomic_bytes(&cursor_path, idx.to_string().as_bytes());
    idx
}

fn decode_to_gray_fit(bytes: &[u8], target_w: u32, target_h: u32) -> Option<CoverImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let gray = img.into_luma8();
    let (iw, ih) = gray.dimensions();
    if iw == target_w && ih == target_h {
        return Some(CoverImage::Gray(gray));
    }
    if iw == 0 || ih == 0 || target_w == 0 || target_h == 0 {
        return None;
    }
    // Aspect-preserving fit centered on black (matches Pokédex outer frame & e-ink sleep art).
    let scale = (target_w as f32 / iw as f32).min(target_h as f32 / ih as f32);
    let nw = ((iw as f32 * scale).round() as u32).clamp(1, target_w);
    let nh = ((ih as f32 * scale).round() as u32).clamp(1, target_h);
    let resized = image::imageops::resize(&gray, nw, nh, FilterType::Triangle);
    let mut out = GrayImage::from_pixel(target_w, target_h, image::Luma([0]));
    let ox = (target_w - nw) / 2;
    let oy = (target_h - nh) / 2;
    image::imageops::overlay(&mut out, &resized, ox as i64, oy as i64);
    Some(CoverImage::Gray(out))
}

/// Picks and decodes the next Pokédex or custom-folder greyscale sleep screen
/// image at `(target_w, target_h)`. Returns `None` if source is `Default` or no
/// images are installed yet (falling back cleanly to Verso's sleep art).
pub fn pick_background_image(
    store: &Store,
    cfg: &SleepScreenConfig,
    target_w: u32,
    target_h: u32,
) -> Option<CoverImage> {
    match cfg.source {
        SleepSource::Default => None,
        SleepSource::Pokedex => pick_pokedex_image(store, cfg, target_w, target_h),
        SleepSource::Folder => {
            let dir = resolve_folder_in(store, &cfg.custom_folder)?;
            pick_folder_image(store, &dir, None, cfg.order, "folder", target_w, target_h)
        }
    }
}

fn pick_pokedex_image(store: &Store, cfg: &SleepScreenConfig, target_w: u32, target_h: u32) -> Option<CoverImage> {
    let range = cfg.pokedex_gen.range();
    let zip_path = pokedex_zip_path(store);
    if let Ok(file) = std::fs::File::open(&zip_path)
        && let Ok(mut archive) = zip::ZipArchive::new(file)
    {
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|i| {
                let name = archive.name_for_index(i)?.ok()?.into_owned();
                if !is_image_name(&name) {
                    return None;
                }
                if let Some(dex) = dex_number_from_name(&name)
                    && (dex < range.0 || dex > range.1)
                {
                    return None;
                }
                Some(name)
            })
            .collect();
        names.sort();
        if !names.is_empty() {
            let idx = next_index(store, "pokedex", names.len(), cfg.order);
            if let Ok(mut entry) = archive.by_name(&names[idx]) {
                let mut buf = Vec::with_capacity(entry.size() as usize);
                if entry.read_to_end(&mut buf).is_ok() {
                    return decode_to_gray_fit(&buf, target_w, target_h);
                }
            }
        }
    }
    let dir = pokedex_dir_path(store);
    pick_folder_image(store, &dir, Some(range), cfg.order, "pokedex", target_w, target_h)
}

fn pick_folder_image(
    store: &Store,
    dir: &Path,
    dex_range: Option<(u32, u32)>,
    order: SleepPickOrder,
    cursor_key: &str,
    target_w: u32,
    target_h: u32,
) -> Option<CoverImage> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            if !p.is_file() || !is_image_name(&name) {
                return false;
            }
            if let Some((lo, hi)) = dex_range
                && let Some(dex) = dex_number_from_name(&name)
            {
                return dex >= lo && dex <= hi;
            }
            true
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return None;
    }
    let idx = next_index(store, cursor_key, files.len(), order);
    let bytes = std::fs::read(&files[idx]).ok()?;
    decode_to_gray_fit(&bytes, target_w, target_h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn formats_stats_and_status_lines() {
        let cfg = SleepScreenConfig { show_clock: false, ..SleepScreenConfig::default() };
        let ctx = SleepContext {
            title: "Dune".into(),
            author: "Frank Herbert".into(),
            progress_pct: Some(45),
            today_mins: 75,
            today_pages: 42,
            streak_days: 7,
            battery: Some(Battery { percent: 88, charging: false }),
            clock_24h: true,
        };
        assert_eq!(format_stats_line(&cfg, &ctx), "Today: 1h 15m, 42p · 7d streak");
        assert_eq!(format_status_line(&cfg, &ctx), "Battery 88%");
    }

    #[test]
    fn picks_pokedex_plates_from_zip_by_generation_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_owned());
        let zip_path = pokedex_zip_path(&store);
        std::fs::create_dir_all(zip_path.parent().unwrap()).unwrap();

        let make_png = |shade: u8| {
            let img = GrayImage::from_pixel(4, 4, image::Luma([shade]));
            let mut buf = std::io::Cursor::new(Vec::new());
            img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
            buf.into_inner()
        };

        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, shade) in
            [("0001-bulbasaur.png", 32u8), ("0152-chikorita.png", 128u8), ("1025-pecharunt.png", 224u8)]
        {
            zw.start_file(name, opts).unwrap();
            zw.write_all(&make_png(shade)).unwrap();
        }
        zw.finish().unwrap();

        assert_eq!(pokedex_count(&store), 3);

        let cfg_gen9 = SleepScreenConfig {
            source: SleepSource::Pokedex,
            order: SleepPickOrder::InOrder,
            pokedex_gen: PokedexGen::Gen9,
            ..SleepScreenConfig::default()
        };
        let Some(CoverImage::Gray(img)) = pick_background_image(&store, &cfg_gen9, 4, 4) else {
            panic!("expected Gen9 Pokédex plate");
        };
        assert_eq!(img.get_pixel(0, 0).0[0], 224);
    }
}
