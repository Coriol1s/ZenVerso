//! Customisable Sleep Screen: renders book cover metadata, reading progress,
//! reading statistics (today's minutes/pages and streak), battery, clock, and
//! custom layout overlays directly during ZenVerso's sleep/suspend pass.
use crate::geom::Rect;
use crate::gfx::{Family, HAlign, Icon, TextStyle, Weight};
use crate::platform::Battery;
use crate::stats::aggregate::{Goal, History};
use crate::store::Store;
use crate::ui::theme::{INK, INK2, LINE, PAPER};
use crate::ui::widget::DrawCx;
use serde::{Deserialize, Serialize};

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
    pub const ALL: [SleepLayout; 4] = [
        SleepLayout::FooterBar,
        SleepLayout::TopAndBottom,
        SleepLayout::CornerCard,
        SleepLayout::CenteredCard,
    ];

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
            ctx.progress_pct = Some(((entry.status.progress + 50) / 100).min(100) as u8);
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
    let border = if cfg.invert_banner { PAPER } else { INK };

    let status_line = format_status_line(cfg, ctx);
    let stats_line = format_stats_line(cfg, ctx);
    let title_line = if cfg.show_title { ctx.title.as_str() } else { "" };
    let author_line = if cfg.show_author { ctx.author.as_str() } else { "" };
    let note_line = cfg.custom_note.trim();

    let pad = t.mm(4.0);
    let line_h = t.mm(5.0);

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
            draw_footer_card(
                cx,
                Rect::new(bounds.x, bounds.bottom() - t.mm(24.0), bounds.w, t.mm(24.0)),
                false,
                bg,
                fg,
                fg_sub,
                border,
                title_line,
                author_line,
                &stats_line,
                "",
                cfg.show_progress.then_some(ctx.progress_pct).flatten(),
            );
        }
        SleepLayout::FooterBar => {
            let h = t.mm(28.0);
            let footer = Rect::new(bounds.x, bounds.bottom() - h, bounds.w, h);
            let extra = join_non_empty(&[&stats_line, &status_line, note_line]);
            draw_footer_card(
                cx,
                footer,
                false,
                bg,
                fg,
                fg_sub,
                border,
                title_line,
                author_line,
                &extra,
                "",
                cfg.show_progress.then_some(ctx.progress_pct).flatten(),
            );
        }
        SleepLayout::CornerCard => {
            let card_w = (bounds.w - 2 * t.mm(8.0)).min(t.mm(105.0));
            let card_h = t.mm(30.0);
            let card = Rect::new(bounds.x + (bounds.w - card_w) / 2, bounds.bottom() - card_h - t.mm(8.0), card_w, card_h);
            let extra = join_non_empty(&[&stats_line, &status_line]);
            draw_footer_card(
                cx,
                card,
                true,
                bg,
                fg,
                fg_sub,
                border,
                title_line,
                author_line,
                &extra,
                note_line,
                cfg.show_progress.then_some(ctx.progress_pct).flatten(),
            );
        }
        SleepLayout::CenteredCard => {
            let card_w = (bounds.w - 2 * t.mm(10.0)).min(t.mm(110.0));
            let card_h = t.mm(34.0);
            let card = Rect::new(
                bounds.x + (bounds.w - card_w) / 2,
                bounds.y + (bounds.h - card_h) / 2,
                card_w,
                card_h,
            );
            let extra = join_non_empty(&[&stats_line, &status_line]);
            let _ = line_h;
            draw_footer_card(
                cx,
                card,
                true,
                bg,
                fg,
                fg_sub,
                border,
                title_line,
                author_line,
                &extra,
                note_line,
                cfg.show_progress.then_some(ctx.progress_pct).flatten(),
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
    border: u8,
    title: &str,
    author: &str,
    meta: &str,
    note: &str,
    progress_pct: Option<u8>,
) {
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
        cx.fill(bar, fg_sub);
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
        parts.push(if b.charging { format!("Battery {}% (charging)", b.percent) } else { format!("Battery {}%", b.percent) });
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
