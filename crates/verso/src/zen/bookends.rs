//! Bookends: configurable reader overlays (tokens, inline `[icon=name]` icons,
//! per-line font size/weight/gray, odd/even page filtering, and per-line book
//! or chapter progress bars) drawn directly in Verso's reader render pass.
use crate::geom::Rect;
use crate::gfx::{Family, HAlign, Icon, TextStyle, Weight};
use crate::page_layout::PageGeometry;
use crate::reader::bars::BarData;
use crate::ui::theme::{INK, INK2, LINE, PAPER};
use crate::ui::widget::DrawCx;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    pub const ALL: [Anchor; 6] = [
        Anchor::TopLeft,
        Anchor::TopCenter,
        Anchor::TopRight,
        Anchor::BottomLeft,
        Anchor::BottomCenter,
        Anchor::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Anchor::TopLeft => "Top left",
            Anchor::TopCenter => "Top center",
            Anchor::TopRight => "Top right",
            Anchor::BottomLeft => "Bottom left",
            Anchor::BottomCenter => "Bottom center",
            Anchor::BottomRight => "Bottom right",
        }
    }

    pub fn is_top(self) -> bool {
        matches!(self, Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight)
    }

    pub fn align(self) -> HAlign {
        match self {
            Anchor::TopLeft | Anchor::BottomLeft => HAlign::Left,
            Anchor::TopCenter | Anchor::BottomCenter => HAlign::Center,
            Anchor::TopRight | Anchor::BottomRight => HAlign::Right,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageFilter {
    #[default]
    All,
    Odd,
    Even,
}

impl PageFilter {
    pub fn matches(self, page_1based: usize) -> bool {
        match self {
            PageFilter::All => true,
            PageFilter::Odd => page_1based % 2 == 1,
            PageFilter::Even => page_1based.is_multiple_of(2),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarMode {
    #[default]
    None,
    Book,
    Chapter,
}

impl BarMode {
    pub fn next(self) -> Self {
        match self {
            BarMode::None => BarMode::Book,
            BarMode::Book => BarMode::Chapter,
            BarMode::Chapter => BarMode::None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            BarMode::None => "Off",
            BarMode::Book => "Book progress",
            BarMode::Chapter => "Chapter progress",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayLine {
    pub anchor: Anchor,
    /// Format string supporting tokens (`%title`, `%author`, `%chapter`, `%c`,
    /// `%t`, `%left`, `%pct`, `%chap_left`, `%time_left`, `%chap_time`,
    /// `%clock`, `%battery`) and inline icons (`[icon=book]`, `[icon=battery]`,
    /// `[icon=clock]`, `[icon=bookmark]`, etc.).
    pub format: String,
    /// Font size in points (7..=18).
    pub size_pt: u8,
    pub bold: bool,
    /// Gray ink level (`0` = black, `90` = medium gray).
    pub gray: u8,
    pub page_filter: PageFilter,
    pub hide_if_empty: bool,
    pub bar: BarMode,
    pub bar_ticks: bool,
}

impl Default for OverlayLine {
    fn default() -> Self {
        Self {
            anchor: Anchor::BottomCenter,
            format: "%c / %t · %pct".to_owned(),
            size_pt: 9,
            bold: false,
            gray: INK2,
            page_filter: PageFilter::All,
            hide_if_empty: true,
            bar: BarMode::None,
            bar_ticks: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookendsConfig {
    pub enabled: bool,
    /// Suppresses Verso's stock top/bottom bars while Bookends is active.
    pub replace_stock_bars: bool,
    pub preset: String,
    pub lines: Vec<OverlayLine>,
}

impl Default for BookendsConfig {
    fn default() -> Self {
        Self { enabled: false, replace_stock_bars: true, preset: "Classic".to_owned(), lines: preset_lines("Classic") }
    }
}

pub const PRESETS: [&str; 4] = ["Minimal", "Classic", "Detailed", "Chapter Bar"];

pub fn preset_lines(name: &str) -> Vec<OverlayLine> {
    match name {
        "Minimal" => vec![OverlayLine {
            anchor: Anchor::BottomCenter,
            format: "%c / %t".to_owned(),
            size_pt: 9,
            ..OverlayLine::default()
        }],
        "Detailed" => vec![
            OverlayLine {
                anchor: Anchor::TopLeft,
                format: "[icon=book] %title".to_owned(),
                size_pt: 9,
                page_filter: PageFilter::Even,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::TopLeft,
                format: "%chapter".to_owned(),
                size_pt: 9,
                page_filter: PageFilter::Odd,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::TopRight,
                format: "%clock · %battery".to_owned(),
                size_pt: 9,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::BottomLeft,
                format: "%chap_left left · %chap_time".to_owned(),
                size_pt: 9,
                bar: BarMode::Book,
                bar_ticks: true,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::BottomRight,
                format: "p. %c/%t (%pct)".to_owned(),
                size_pt: 9,
                ..OverlayLine::default()
            },
        ],
        "Chapter Bar" => vec![
            OverlayLine {
                anchor: Anchor::TopCenter,
                format: "%chapter".to_owned(),
                size_pt: 9,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::BottomLeft,
                format: "%chap_left in chapter".to_owned(),
                size_pt: 9,
                bar: BarMode::Chapter,
                bar_ticks: false,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::BottomRight,
                format: "%pct · %time_left".to_owned(),
                size_pt: 9,
                ..OverlayLine::default()
            },
        ],
        _ => vec![
            OverlayLine {
                anchor: Anchor::TopCenter,
                format: "%title".to_owned(),
                size_pt: 9,
                page_filter: PageFilter::Even,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::TopCenter,
                format: "%chapter".to_owned(),
                size_pt: 9,
                page_filter: PageFilter::Odd,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::BottomLeft,
                format: "%c / %t".to_owned(),
                size_pt: 9,
                bar: BarMode::Book,
                bar_ticks: true,
                ..OverlayLine::default()
            },
            OverlayLine {
                anchor: Anchor::BottomRight,
                format: "%pct · %clock".to_owned(),
                size_pt: 9,
                ..OverlayLine::default()
            },
        ],
    }
}

#[derive(Clone, Debug, Default)]
pub struct TokenValues {
    pub title: String,
    pub author: String,
    pub chapter: String,
    pub page: usize,
    pub pages: usize,
    pub pct: f32,
    pub chap_left: usize,
    pub chap_pct: f32,
    pub time_left: String,
    pub chap_time: String,
    pub clock: String,
    pub battery: String,
}

impl TokenValues {
    pub fn from_bar_data(data: &BarData<'_>, clock_24h: bool) -> Self {
        let info = data.reading_info();
        let chapter = if info.chapter_tail.is_empty() {
            info.chapter_head.clone()
        } else if info.chapter_head.is_empty() {
            info.chapter_tail.clone()
        } else {
            format!("{} {}", info.chapter_head, info.chapter_tail)
        };
        let fmt_mins = |m: Option<u64>, est: bool| -> String {
            let Some(m) = m else { return String::new() };
            let prefix = if est { "~" } else { "" };
            if m < 60 { format!("{prefix}{m}m") } else { format!("{prefix}{}h {}m", m / 60, m % 60) }
        };
        let clock = data.clock.map_or_else(String::new, |c| {
            if clock_24h {
                format!("{:02}:{:02}", c.hour, c.minute)
            } else {
                let h12 = match c.hour % 12 {
                    0 => 12,
                    h => h,
                };
                format!("{h12}:{:02} {}", c.minute, if c.hour < 12 { "AM" } else { "PM" })
            }
        });
        let battery = data.battery.map_or_else(String::new, |b| {
            if b.charging { format!("{}%+", b.percent) } else { format!("{}%", b.percent) }
        });
        let page = data.page + 1;
        let pages = data.pages.max(1);
        let pct = (data.fraction() * 100.0).clamp(0.0, 100.0);
        // Estimate chapter progress from chapter page ratio if chapter_page is "a / b" or "[a/b]".
        let chap_pct = parse_chap_ratio(&info.chapter_page).unwrap_or(pct);
        Self {
            title: data.title.to_owned(),
            author: data.author.to_owned(),
            chapter,
            page,
            pages,
            pct,
            chap_left: info.left,
            chap_pct,
            time_left: fmt_mins(info.book_minutes, info.estimated),
            chap_time: fmt_mins(info.chapter_minutes, info.estimated),
            clock,
            battery,
        }
    }
}

fn parse_chap_ratio(s: &str) -> Option<f32> {
    let trimmed = s.trim().trim_matches(|c| matches!(c, '[' | ']' | '(' | ')'));
    let (a, b) = trimmed.split_once('/')?;
    let cur: f32 = a.trim().parse().ok()?;
    let tot: f32 = b.trim().parse().ok()?;
    if tot > 0.0 { Some((cur / tot * 100.0).clamp(0.0, 100.0)) } else { None }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Icon(Icon),
}

/// Expands tokens and `[icon=...]` tags into drawable segments.
pub fn expand(format_str: &str, v: &TokenValues) -> Vec<Segment> {
    let left = v.pages.saturating_sub(v.page);
    let pct_str = format!("{:.0}%", v.pct);
    let chap_pct_str = format!("{:.0}%", v.chap_pct);
    let expanded = format_str
        .replace("%chap_time", &v.chap_time)
        .replace("%chap_left", &v.chap_left.to_string())
        .replace("%chap_pct", &chap_pct_str)
        .replace("%time_left", &v.time_left)
        .replace("%chapter", &v.chapter)
        .replace("%battery", &v.battery)
        .replace("%author", &v.author)
        .replace("%title", &v.title)
        .replace("%pages", &v.pages.to_string())
        .replace("%page", &v.page.to_string())
        .replace("%left", &left.to_string())
        .replace("%clock", &v.clock)
        .replace("%pct", &pct_str)
        .replace("%c", &v.page.to_string())
        .replace("%t", &v.pages.to_string());

    let mut out = Vec::new();
    let mut rest = expanded.as_str();
    while let Some(pos) = rest.find("[icon=") {
        if pos > 0 {
            out.push(Segment::Text(rest[..pos].to_owned()));
        }
        let after = &rest[pos + 6..];
        if let Some(end) = after.find(']') {
            let name = after[..end].trim();
            if let Some(icon) = resolve_icon(name) {
                out.push(Segment::Icon(icon));
            }
            rest = &after[end + 1..];
        } else {
            out.push(Segment::Text(rest[pos..].to_owned()));
            rest = "";
            break;
        }
    }
    if !rest.is_empty() {
        out.push(Segment::Text(rest.to_owned()));
    }
    out
}

fn resolve_icon(name: &str) -> Option<Icon> {
    match name.to_ascii_lowercase().as_str() {
        "book" | "reading" => Some(Icon::BookOpen),
        "bookmark" | "mark" => Some(Icon::Bookmark),
        "sun" | "light" => Some(Icon::Sun),
        "moon" | "night" => Some(Icon::Moon),
        "wifi" => Some(Icon::Wifi),
        "search" => Some(Icon::Search),
        "stats" => Some(Icon::Stats),
        "pin" => Some(Icon::Pin),
        "check" => Some(Icon::Check),
        "tags" | "genre" => Some(Icon::Tags),
        "library" => Some(Icon::Library),
        _ => None,
    }
}

/// Draws configured Bookends overlays onto the active reader canvas.
pub fn draw(
    cx: &mut DrawCx,
    cfg: &BookendsConfig,
    screen: Rect,
    geometry: &PageGeometry,
    data: &BarData<'_>,
    rtl: bool,
    clock_24h: bool,
) {
    if !cfg.enabled {
        return;
    }
    let t = cx.theme;
    let vals = TokenValues::from_bar_data(data, clock_24h);
    let page_1based = vals.page;
    let pad_x = t.margin.min(screen.w / 10);
    let top_band = geometry
        .top_bar
        .unwrap_or_else(|| Rect::new(screen.x + pad_x, screen.y + t.mm(1.2), screen.w - 2 * pad_x, t.mm(5.5)));
    let bot_band = geometry.bottom_bar.unwrap_or_else(|| {
        let h = t.mm(5.5);
        Rect::new(screen.x + pad_x, screen.bottom() - h - t.mm(1.2), screen.w - 2 * pad_x, h)
    });

    // Clear ONLY the bar bands (never spilling into book body text above/below!).
    let has_top = cfg.lines.iter().any(|l| l.anchor.is_top());
    let has_bot = cfg.lines.iter().any(|l| !l.anchor.is_top());
    if cfg.replace_stock_bars {
        if has_top {
            cx.fill(Rect::new(screen.x, screen.y, screen.w, (top_band.bottom() - screen.y).max(0)), PAPER);
        }
        if has_bot {
            cx.fill(Rect::new(screen.x, bot_band.y, screen.w, (screen.bottom() - bot_band.y).max(0)), PAPER);
        }
    }

    // Reserve progress bar strips strictly inside top_band / bot_band so neither
    // the bar nor its chapter ticks ever bleed into book text.
    let bar_h = t.mm(0.8).max(2);
    let bar_pad = t.mm(0.6).max(2);
    let top_bar_line =
        cfg.lines.iter().find(|l| l.page_filter.matches(page_1based) && l.anchor.is_top() && l.bar != BarMode::None);
    let bot_bar_line =
        cfg.lines.iter().find(|l| l.page_filter.matches(page_1based) && !l.anchor.is_top() && l.bar != BarMode::None);

    let top_text_band = if let Some(line) = top_bar_line {
        let progress = match line.bar {
            BarMode::Book => vals.pct / 100.0,
            BarMode::Chapter => vals.chap_pct / 100.0,
            BarMode::None => 0.0,
        };
        let bar_y = (top_band.bottom() - bar_h).max(top_band.y);
        let ticks = if line.bar_ticks && line.bar == BarMode::Book { data.ticks } else { None };
        draw_progress_bar(cx, Rect::new(top_band.x, bar_y, top_band.w, bar_h), progress, rtl, ticks);
        Rect::new(top_band.x, top_band.y, top_band.w, (bar_y - bar_pad - top_band.y).max(1))
    } else {
        top_band
    };
    let bot_text_band = if let Some(line) = bot_bar_line {
        let progress = match line.bar {
            BarMode::Book => vals.pct / 100.0,
            BarMode::Chapter => vals.chap_pct / 100.0,
            BarMode::None => 0.0,
        };
        let bar_y = bot_band.y;
        let ticks = if line.bar_ticks && line.bar == BarMode::Book { data.ticks } else { None };
        draw_progress_bar(cx, Rect::new(bot_band.x, bar_y, bot_band.w, bar_h), progress, rtl, ticks);
        let text_y = (bar_y + bar_h + bar_pad).min(bot_band.bottom());
        Rect::new(bot_band.x, text_y, bot_band.w, (bot_band.bottom() - text_y).max(1))
    } else {
        bot_band
    };

    // Determine which anchors are active on each edge so Left/Center/Right never collide.
    let active: Vec<(&OverlayLine, Vec<Segment>)> = cfg
        .lines
        .iter()
        .filter(|l| l.page_filter.matches(page_1based))
        .filter_map(|l| {
            let segs = expand(&l.format, &vals);
            let empty = segs.iter().all(|s| match s {
                Segment::Text(txt) => txt.trim().is_empty(),
                Segment::Icon(_) => false,
            });
            (!empty).then_some((l, segs))
        })
        .collect();

    let slot_x = |anchor: Anchor, base: Rect| -> (i32, i32) {
        let is_top = anchor.is_top();
        let has_l = active.iter().any(|(l, _)| l.anchor.is_top() == is_top && l.anchor.align() == HAlign::Left);
        let has_c = active.iter().any(|(l, _)| l.anchor.is_top() == is_top && l.anchor.align() == HAlign::Center);
        let has_r = active.iter().any(|(l, _)| l.anchor.is_top() == is_top && l.anchor.align() == HAlign::Right);
        let gap = t.mm(2.0);
        match (anchor.align(), has_l, has_c, has_r) {
            (HAlign::Left, _, true, _) => (base.x, (base.w / 3 - gap).max(1)),
            (HAlign::Center, true, _, _) | (HAlign::Center, _, _, true) => (base.x + base.w / 3, (base.w / 3).max(1)),
            (HAlign::Right, _, true, _) => {
                let w = (base.w / 3 - gap).max(1);
                (base.right() - w, w)
            }
            (HAlign::Left, _, false, true) => (base.x, (base.w * 58 / 100 - gap).max(1)),
            (HAlign::Right, true, false, _) => {
                let w = (base.w * 42 / 100).max(1);
                (base.right() - w, w)
            }
            _ => (base.x, base.w),
        }
    };

    let mut stack_offset = [0i32; 6];
    for (line, segs) in &active {
        let base = if line.anchor.is_top() { top_text_band } else { bot_text_band };
        let idx = Anchor::ALL.iter().position(|a| *a == line.anchor).unwrap_or(0);
        let offset = stack_offset[idx];
        let avail_h = (base.h - offset).max(0);
        if avail_h < 8 {
            continue;
        }
        let want_px = (f32::from(line.size_pt.clamp(7, 18)) * t.dpi / 72.0).max(10.0);
        let max_px = (avail_h as f32 / 1.25).max(8.0);
        let size_px = want_px.min(max_px);
        let style = TextStyle::new(size_px, if line.bold { Weight::SemiBold } else { Weight::Regular }, Family::Sans)
            .gray(line.gray);
        let line_h = ((size_px * 1.25).ceil() as i32).min(avail_h);
        stack_offset[idx] += line_h + t.mm(0.4).max(1);

        let (rx, rw) = slot_x(line.anchor, base);
        let y = if line.anchor.is_top() { base.y + offset } else { base.bottom() - line_h - offset };
        let rect = Rect::new(rx, y, rw, line_h);
        draw_segments(cx, segs, style, rect, line.anchor.align());
    }
}

fn draw_segments(cx: &mut DrawCx, segs: &[Segment], style: TextStyle, rect: Rect, align: HAlign) {
    let icon_sz = (style.size * 1.05).round() as i32;
    let gap = (style.size * 0.25).round() as i32;
    let mut total_w = 0i32;
    let widths: Vec<i32> = segs
        .iter()
        .map(|s| match s {
            Segment::Text(txt) => cx.text.width(txt, style).ceil() as i32,
            Segment::Icon(_) => icon_sz + gap,
        })
        .collect();
    for w in &widths {
        total_w += *w;
    }
    let fitted_w = total_w.min(rect.w);
    let mut x = match align {
        HAlign::Left => rect.x,
        HAlign::Center => rect.x + (rect.w - fitted_w) / 2,
        HAlign::Right => rect.right() - fitted_w,
    };
    for (seg, w) in segs.iter().zip(widths) {
        if x >= rect.right() {
            break;
        }
        match seg {
            Segment::Text(txt) => {
                let avail = (rect.right() - x).max(0);
                cx.line(txt, style, Rect::new(x, rect.y, avail, rect.h), HAlign::Left);
                x += w;
            }
            Segment::Icon(icon) => {
                let ir = Rect::new(x, rect.y + (rect.h - icon_sz) / 2, icon_sz, icon_sz);
                cx.icon(*icon, ir, icon_sz, style.gray);
                x += w;
            }
        }
    }
}

fn draw_progress_bar(cx: &mut DrawCx, rect: Rect, fraction: f32, rtl: bool, ticks: Option<&[f32]>) {
    cx.fill(rect, LINE);
    let frac = fraction.clamp(0.0, 1.0);
    let fill_w = (rect.w as f32 * frac).round() as i32;
    if fill_w > 0 {
        let fx = if rtl { rect.right() - fill_w } else { rect.x };
        cx.fill(Rect::new(fx, rect.y, fill_w, rect.h), INK);
    }
    if let Some(ticks) = ticks {
        let tick_h = (rect.h * 2).max(4);
        let tick_w = cx.theme.hairline.max(1);
        for &pos in ticks {
            if pos <= 0.01 || pos >= 0.99 {
                continue;
            }
            let tx = if rtl {
                rect.right() - (rect.w as f32 * pos).round() as i32
            } else {
                rect.x + (rect.w as f32 * pos).round() as i32
            };
            cx.fill(Rect::new(tx, rect.center().y - tick_h / 2, tick_w, tick_h), INK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_tokens_and_inline_icons() {
        let vals = TokenValues {
            title: "Dune".into(),
            author: "Frank Herbert".into(),
            chapter: "Book I".into(),
            page: 12,
            pages: 100,
            pct: 12.0,
            chap_left: 5,
            chap_pct: 50.0,
            time_left: "2h 10m".into(),
            chap_time: "8m".into(),
            clock: "21:30".into(),
            battery: "84%".into(),
        };
        let segs = expand("[icon=book] %title · %c/%t (%pct) · %chap_left left · %clock", &vals);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0], Segment::Icon(Icon::BookOpen));
        assert_eq!(segs[1], Segment::Text(" Dune · 12/100 (12%) · 5 left · 21:30".into()));
    }

    #[test]
    fn odd_even_page_filters_match_expected_pages() {
        assert!(PageFilter::All.matches(1) && PageFilter::All.matches(2));
        assert!(PageFilter::Odd.matches(3) && !PageFilter::Odd.matches(4));
        assert!(PageFilter::Even.matches(4) && !PageFilter::Even.matches(3));
    }
}
