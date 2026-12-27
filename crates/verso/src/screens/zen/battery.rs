//! The battery page: the level over a day, a week or a month, and how fast it
//! falls awake and asleep.
use crate::geom::Rect;
use crate::gfx::{HAlign, Weight};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, INK2, LINE, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Button, ButtonKind, Segmented, TopBar};
use crate::zen::battery::{self, Reading};

const DAYS: [u64; 3] = [1, 7, 30];

pub struct BatteryPage {
    top: TopBar,
    spans: Segmented,
    reset: Button,
    screen: Rect,
    store: Store,
    readings: Vec<Reading>,
    span: usize,
}
impl BatteryPage {
    pub fn new(t: &Theme, screen: Rect, store: Store) -> Self {
        let mut top = TopBar::new("Battery", true);
        top.place(screen, t);
        let x = screen.x + t.margin;
        let w = screen.w - 2 * t.margin;
        let mut spans = Segmented::texts(&["1 day", "7 days", "30 days"], 0);
        spans.place(Rect::new(x, top.rect().bottom() + t.mm(3.0), w, t.target));
        let mut reset = Button::new("Clear the history", ButtonKind::Secondary);
        reset.place(Rect::new(x, screen.bottom() - t.button_h - t.mm(4.0), w, t.button_h), t);
        let readings = battery::load(&store);
        Self { top, spans, reset, screen, store, readings, span: 0 }
    }
}
fn rate(value: Option<f32>) -> String {
    value.map_or_else(|| "–".into(), |v| format!("{v:.1}%"))
}
impl Screen for BatteryPage {
    fn draw(&mut self, cx: &mut DrawCx) {
        let t = cx.theme;
        self.top.draw(cx);
        self.spans.draw(cx);
        self.reset.draw(cx);
        let now = crate::update::unix_now();
        let from = now.saturating_sub(DAYS[self.span] * 86_400);
        let shown: Vec<Reading> = self.readings.iter().copied().filter(|r| r.at >= from).collect();
        let x = self.screen.x + t.margin;
        let w = self.screen.w - 2 * t.margin;
        let chart = Rect::new(x + t.mm(8.0), self.spans.rect().bottom() + t.mm(6.0), w - t.mm(8.0), t.mm(42.0));
        for level in [0, 50, 100] {
            let y = chart.bottom() - chart.h * level / 100;
            cx.hline(y, chart.x, chart.right(), t.hairline, LINE);
            let label = Rect::new(x, y - t.mm(2.0), t.mm(7.0), t.mm(4.0));
            cx.line(&level.to_string(), t.caption.gray(INK2), label, HAlign::Right);
        }
        let at = |r: &Reading| {
            let along = (r.at - from) as f32 / (now - from).max(1) as f32;
            (chart.x as f32 + along * chart.w as f32, chart.bottom() as f32 - chart.h as f32 * f32::from(r.percent) / 100.0)
        };
        for pair in shown.windows(2) {
            let ((x1, y1), (x2, y2)) = (at(&pair[0]), at(&pair[1]));
            let half = t.border as f32;
            cx.canvas.fill_polygon(&[(x1, y1 - half), (x2, y2 - half), (x2 + 1.0, y2 + half), (x1, y1 + half)], INK);
        }
        if shown.len() < 2 {
            cx.line("Fills in as you use ZenVerso", t.small.gray(INK2), chart, HAlign::Center);
        }
        let (awake, asleep) = battery::drain(&shown);
        let level = cx.battery.map_or(0, |b| b.percent);
        let left = awake.filter(|v| *v > 0.0).map(|v| f32::from(level) / v);
        let tiles = [
            (format!("{level}%"), "Now"),
            (left.map_or_else(|| "–".into(), |h| format!("{h:.0} h")), "Reading time left"),
            (rate(awake), "An hour, awake"),
            (rate(asleep), "An hour, asleep"),
        ];
        let gap = t.mm(3.0);
        let (cw, ch) = ((w - gap) / 2, t.mm(17.0));
        for (i, (value, label)) in tiles.iter().enumerate() {
            let (column, row) = ((i % 2) as i32, (i / 2) as i32);
            let r = Rect::new(x + column * (cw + gap), chart.bottom() + t.mm(8.0) + row * (ch + gap), cw, ch);
            cx.canvas.stroke_rounded_rect(r, t.radius_sheet, t.hairline as f32, LINE);
            let (upper, lower) = r.split_top(ch * 3 / 5);
            cx.line(value, t.heading.weight(Weight::SemiBold), upper, HAlign::Center);
            cx.line(label, t.small.gray(INK2), lower, HAlign::Center);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.top.on_gesture(&g) {
            return Action::Pop;
        }
        if let Some(i) = self.spans.on_gesture(&g) {
            self.span = i;
        }
        if self.reset.on_gesture(&g) {
            battery::clear(&self.store);
            self.readings.clear();
            cx.toast("Battery history cleared", None);
        }
        Action::None
    }
}
