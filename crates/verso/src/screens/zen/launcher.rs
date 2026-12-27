//! The launcher: buttons for the app's own screens and pinned plugins.
use super::plugins;
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::platform::{RefreshMode, Waker};
use crate::screens::settings::PageId;
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, LINE, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Grid, GridEvent, TopBar};
use crate::zen::Config;
use crate::zen::host::{self, Request};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Online,
    Highlights,
    Stats,
    Transfer,
    Plugins,
    KOReader,
    Setup,
    Settings,
    Plugin(String, String),
}
impl Entry {
    fn show(&self) -> (Icon, &str) {
        match self {
            Entry::Online => (Icon::Globe, "Get books"),
            Entry::Highlights => (Icon::Highlighter, "Highlights"),
            Entry::Stats => (Icon::Stats, "Reading stats"),
            Entry::Transfer => (Icon::Transfer, "Wi-Fi transfer"),
            Entry::Plugins => (Icon::Plug, "Plugins"),
            Entry::KOReader => (Icon::BookOpen, "KOReader"),
            Entry::Setup => (Icon::Layout, "Layout & backup"),
            Entry::Settings => (Icon::Settings, "Settings"),
            Entry::Plugin(_, title) => (Icon::Pin, title),
        }
    }
}

pub struct Launcher {
    top: TopBar,
    screen: Rect,
    grid: Grid,
    entries: Vec<Entry>,
    store: Store,
    waker: Waker,
}
impl Launcher {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut top = TopBar::new("Launcher", true);
        top.show_battery = true;
        top.place(screen, t);
        let mut this = Self { top, screen, grid: Grid::new(0, 1, 1), entries: Vec::new(), store, waker };
        this.load(t);
        this
    }
    fn load(&mut self, t: &Theme) {
        self.entries = vec![Entry::Online, Entry::Highlights, Entry::Stats, Entry::Transfer, Entry::Plugins];
        if host::koreader().is_some() {
            self.entries.push(Entry::KOReader);
        }
        self.entries.extend([Entry::Setup, Entry::Settings]);
        let pinned = Config::load(&self.store).pinned;
        if !pinned.is_empty() {
            let installed = crate::zen::plugins::installed(&self.store);
            let plugin = |name: &String| installed.iter().find(|p| p.name == *name);
            self.entries.extend(pinned.iter().filter_map(plugin).map(|p| Entry::Plugin(p.name.clone(), p.title.clone())));
        }
        let area = self.screen.split_top(self.top.rect().h + t.margin).1.inset_xy(t.margin, 0);
        let cols = if self.screen.w > self.screen.h { 5 } else { 3 };
        let (gap, cell_h) = (t.mm(3.0), t.mm(24.0));
        let rows = ((area.h + gap) / (cell_h + gap)).max(1);
        self.grid = Grid::new(self.entries.len(), cols, rows as usize);
        self.grid.place(Rect { h: rows * (cell_h + gap) - gap, ..area }, gap, gap);
    }
}
impl Screen for Launcher {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.top.draw(cx);
        let t = cx.theme;
        for (i, cell) in self.grid.cells() {
            let (icon, label) = self.entries[i].show();
            let pressed = self.grid.pressed() == Some(i);
            cx.canvas.stroke_rounded_rect(
                cell,
                t.radius_sheet,
                if pressed { 2 * t.border } else { t.hairline } as f32,
                if pressed { INK } else { LINE },
            );
            if pressed {
                cx.hint(cell, RefreshMode::Fast);
            }
            let label_h = t.mm(9.0);
            cx.icon(icon, Rect { h: cell.h - label_h, ..cell }, t.mm(7.0), INK);
            let text = Rect::new(cell.x + t.mm(1.0), cell.bottom() - label_h, cell.w - t.mm(2.0), label_h);
            cx.text.draw_lines(cx.canvas, label, t.small, text, HAlign::Center, 2);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.top.on_gesture(&g) {
            return Action::Pop;
        }
        let Some(GridEvent::Tapped(i)) = self.grid.on_gesture(&g) else { return Action::None };
        let (t, screen, store, waker) = (cx.theme, self.screen, self.store.clone(), self.waker.clone());
        match &self.entries[i] {
            Entry::Online => Action::Push(Box::new(super::online::Online::new(t, screen, store, waker))),
            Entry::Highlights => Action::Push(Box::new(super::highlights::Highlights::new(t, screen, store, waker))),
            Entry::Stats => Action::Push(Box::new(crate::screens::stats::StatsScreen::new(t, screen, store, waker))),
            Entry::Transfer => {
                Action::Push(Box::new(crate::screens::transfer::TransferScreen::new(t, screen, store, waker)))
            }
            Entry::Plugins => Action::Push(Box::new(plugins::Plugins::new(t, screen, store, waker))),
            Entry::KOReader => {
                let request = Request { title: "KOReader".into(), book: host::open_book(), ..Request::default() };
                Action::Push(Box::new(super::panel::Panel::new(t, screen, &store, waker, &request)))
            }
            Entry::Setup => Action::Push(Box::new(super::setup::Setup::new(t, screen, store, waker))),
            Entry::Settings => Action::OpenSettings(None::<PageId>),
            Entry::Plugin(name, title) => plugins::open(t, screen, &store, waker, name, title),
        }
    }
    fn on_return(&mut self, cx: &mut EventCx) {
        self.load(cx.theme);
        cx.redraw();
    }
}
