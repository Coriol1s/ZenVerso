//! The Launcher as a tab: the buttons and folders chosen in Settings, and
//! pinned plugins.
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::platform::RefreshMode;
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, LINE, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Grid, GridEvent, TopBar};
use crate::zen::{Config, Do, Launch, Tab};

#[derive(Clone, Copy)]
enum Act {
    Do(Do),
    Folder(usize),
}
pub struct Launcher {
    top: TopBar,
    screen: Rect,
    grid: Grid,
    entries: Vec<(Icon, String, Act)>,
    store: Store,
    folder: Option<usize>,
}
impl Launcher {
    pub fn new(t: &Theme, screen: Rect, store: Store) -> Self {
        let top = TopBar::new("Launcher", true);
        let mut this = Self { top, screen, grid: Grid::new(0, 1, 1), entries: Vec::new(), store, folder: None };
        this.load(t);
        this
    }
    fn load(&mut self, t: &Theme) {
        let config = Config::load(&self.store);
        let l10n = crate::i18n::L10n::default();
        let button = |d: Do| (config.icon(d), d.label(&config, l10n), Act::Do(d));
        let (title, entries) = match self.folder.and_then(|i| config.launcher.get(i)) {
            Some(Launch::Folder { title, items, .. }) => (title.clone(), items.iter().copied().map(button).collect()),
            _ => {
                let mut all: Vec<_> = config
                    .launcher
                    .iter()
                    .enumerate()
                    .filter_map(|(i, launch)| match launch {
                        Launch::Button(d) => Some(button(*d)),
                        Launch::Break(_) => None,
                        Launch::Folder { title, icon, .. } => {
                            Some((crate::zen::folder_icon(icon.as_deref()), title.clone(), Act::Folder(i)))
                        }
                    })
                    .collect();
                if !all.iter().any(|(_, _, a)| matches!(a, Act::Do(Do::View(Tab::Settings)))) {
                    all.push(button(Do::View(Tab::Settings)));
                }
                ("Launcher".into(), all)
            }
        };
        self.entries = entries;
        self.top = TopBar::new(title, true);
        self.top.show_battery = true;
        self.top.place(self.screen, t);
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
            let (icon, label, _) = &self.entries[i];
            let pressed = self.grid.pressed() == Some(i);
            let (width, ink) = if pressed { (2 * t.border, INK) } else { (t.hairline, LINE) };
            cx.canvas.stroke_rounded_rect(cell, t.radius_sheet, width as f32, ink);
            if pressed {
                cx.hint(cell, RefreshMode::Fast);
            }
            let label_h = t.mm(9.0);
            cx.icon(*icon, Rect { h: cell.h - label_h, ..cell }, t.mm(7.0), INK);
            let text = Rect::new(cell.x + t.mm(1.0), cell.bottom() - label_h, cell.w - t.mm(2.0), label_h);
            cx.text.draw_lines(cx.canvas, label, t.small, text, HAlign::Center, 2);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.top.on_gesture(&g) {
            if self.folder.take().is_none() {
                return Action::Pop;
            }
            self.load(cx.theme);
            return Action::None;
        }
        let Some(GridEvent::Tapped(i)) = self.grid.on_gesture(&g) else { return Action::None };
        match self.entries[i].2 {
            Act::Do(d) => Action::Run(d),
            Act::Folder(i) => {
                self.folder = Some(i);
                self.load(cx.theme);
                Action::None
            }
        }
    }
    fn on_return(&mut self, cx: &mut EventCx) {
        self.load(cx.theme);
        cx.redraw();
    }
}
