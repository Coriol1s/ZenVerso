//! The Launcher as a tab: the buttons and folders chosen in Settings, pinned
//! plugins, and optionally the last books read (as text rows or ZenOS cover
//! cards when `launcher_book_covers` is enabled).
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon, Weight};
use crate::library::Book;
use crate::library::covers::CoverImage;
use crate::platform::RefreshMode;
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{FILL, INK, INK2, LINE, PAPER, Theme};
use crate::ui::widget::{DrawCx, Press, PressEvent};
use crate::ui::widgets::{Grid, GridEvent, TopBar};
use crate::zen::{Config, Do, Launch, Tab};

#[derive(Clone, Copy)]
enum Act {
    Do(Do),
    Folder(usize),
}

struct RecentTile {
    book: Book,
    progress: u16,
    cover: Option<CoverImage>,
    rect: Rect,
}

pub struct Launcher {
    top: TopBar,
    screen: Rect,
    grid: Grid,
    entries: Vec<(Icon, String, Act)>,
    recent: Vec<RecentTile>,
    recent_covers: bool,
    recent_press: Press,
    recent_pressed: Option<usize>,
    store: Store,
    folder: Option<usize>,
}

impl Launcher {
    pub fn new(t: &Theme, screen: Rect, store: Store) -> Self {
        let top = TopBar::new("Launcher", true);
        let mut this = Self {
            top,
            screen,
            grid: Grid::new(0, 1, 1),
            entries: Vec::new(),
            recent: Vec::new(),
            recent_covers: false,
            recent_press: Press::default(),
            recent_pressed: None,
            store,
            folder: None,
        };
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

        self.recent.clear();
        self.recent_covers = config.launcher_book_covers;
        let show_recent = self.folder.is_none() && config.launcher_books;
        if show_recent
            && let Some(home) = self.store.home_summary()
        {
            let thumb_w = t.mm(24.0).max(1) as u32;
            let thumb_h = (thumb_w * 3 / 2).max(1);
            for e in home.recents(crate::screens::top_drawer::RECENT) {
                let cover = if self.recent_covers {
                    crate::library::covers::load_fitted(&self.store, &e.book.cover, thumb_w, thumb_h)
                } else {
                    None
                };
                self.recent.push(RecentTile {
                    book: e.book.clone(),
                    progress: ((e.status.progress + 50) / 100) as u16,
                    cover,
                    rect: Rect::default(),
                });
            }
        }

        let area = self.screen.split_top(self.top.rect().h + t.margin).1.inset_xy(t.margin, 0);
        let recent_h = if self.recent.is_empty() {
            0
        } else if self.recent_covers {
            t.mm(48.0)
        } else {
            (self.recent.len() as i32 * t.mm(10.0)) + t.mm(6.0)
        };
        let grid_area = Rect { h: (area.h - recent_h).max(t.mm(24.0)), ..area };
        let cols = if self.screen.w > self.screen.h { 5 } else { 3 };
        let (gap, cell_h) = (t.mm(3.0), t.mm(24.0));
        let rows = ((grid_area.h + gap) / (cell_h + gap)).max(1);
        self.grid = Grid::new(self.entries.len(), cols, rows as usize);
        let used_rows = self.entries.len().div_ceil(cols).min(rows as usize).max(1) as i32;
        let used_grid_h = used_rows * (cell_h + gap) - gap;
        self.grid.place(Rect { h: used_grid_h, ..grid_area }, gap, gap);

        if !self.recent.is_empty() {
            let strip_y = (grid_area.y + used_grid_h + t.mm(4.0)).min(area.bottom() - recent_h);
            if self.recent_covers {
                let count = self.recent.len() as i32;
                let rgap = t.mm(3.5);
                let cell_w = ((area.w - (count - 1) * rgap) / count).min(t.mm(34.0));
                let total_w = count * cell_w + (count - 1) * rgap;
                let start_x = area.center().x - total_w / 2;
                let card_h = (area.bottom() - strip_y - t.mm(2.0)).min(t.mm(44.0)).max(t.mm(24.0));
                for (i, tile) in self.recent.iter_mut().enumerate() {
                    tile.rect = Rect::new(start_x + i as i32 * (cell_w + rgap), strip_y, cell_w, card_h);
                }
            } else {
                let row_h = t.mm(9.5);
                for (i, tile) in self.recent.iter_mut().enumerate() {
                    tile.rect = Rect::new(area.x, strip_y + i as i32 * row_h, area.w, row_h);
                }
            }
        }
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

        if !self.recent.is_empty() {
            let div_y = self.recent[0].rect.y - t.mm(2.0);
            cx.hline(div_y, self.screen.x + t.margin, self.screen.right() - t.margin, t.hairline, LINE);
            for (i, tile) in self.recent.iter().enumerate() {
                let pressed = self.recent_pressed == Some(i) && self.recent_press.is_down();
                if self.recent_covers {
                    let label_h = t.mm(8.0);
                    let cover_h = (tile.rect.h - label_h - t.mm(1.2)).max(1);
                    let cover_w = (cover_h * 2 / 3).min(tile.rect.w - t.mm(1.0)).max(1);
                    let cover_r = Rect::new(tile.rect.center().x - cover_w / 2, tile.rect.y, cover_w, cover_h);
                    if pressed {
                        cx.canvas.fill_rounded_rect(tile.rect, t.radius, FILL);
                        cx.hint(tile.rect, RefreshMode::Fast);
                    }
                    if let Some(img) = &tile.cover {
                        img.blit_fitted(cx.canvas, cover_r);
                    } else {
                        cx.canvas.fill_rounded_rect(cover_r, t.radius, PAPER);
                        let inset = t.mm(1.4);
                        let tr = Rect::new(cover_r.x + inset, cover_r.y + cover_r.h / 7, (cover_r.w - 2 * inset).max(1), cover_r.h / 2);
                        cx.text.draw_lines(cx.canvas, &tile.book.metadata.title, t.caption.weight(Weight::SemiBold), tr, HAlign::Center, 3);
                        if !tile.book.metadata.authors.is_empty() {
                            let ar = Rect::new(cover_r.x + inset, cover_r.bottom() - cover_r.h / 4, (cover_r.w - 2 * inset).max(1), cover_r.h / 5);
                            cx.line(&tile.book.metadata.authors, t.caption.gray(INK2), ar, HAlign::Center);
                        }
                    }
                    cx.canvas.stroke_rounded_rect(
                        cover_r,
                        t.radius,
                        if pressed { (2 * t.border) as f32 } else { t.border as f32 },
                        INK,
                    );
                    let title_r = Rect::new(tile.rect.x + 2, cover_r.bottom() + t.mm(0.8), tile.rect.w - 4, label_h);
                    let sub = if tile.progress > 0 {
                        format!("{} · {}%", tile.book.metadata.title, tile.progress)
                    } else {
                        tile.book.metadata.title.clone()
                    };
                    cx.text.draw_lines(cx.canvas, &sub, t.caption, title_r, HAlign::Center, 2);
                } else {
                    if pressed {
                        cx.fill(tile.rect, FILL);
                        cx.hint(tile.rect, RefreshMode::Fast);
                    }
                    let sub = if tile.progress > 0 {
                        format!("{} · {}%", tile.book.metadata.title, tile.progress)
                    } else {
                        tile.book.metadata.title.clone()
                    };
                    cx.line(&sub, t.body, tile.rect.inset_xy(t.mm(1.5), 0), HAlign::Left);
                    cx.hline(tile.rect.bottom() - t.hairline, tile.rect.x, tile.rect.right(), t.hairline, LINE);
                }
            }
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
        if let Gesture::Down(p) = g {
            self.recent_pressed = self.recent.iter().position(|t| t.rect.contains(p));
        }
        if let Some(i) = self.recent_pressed
            && let Some(tile) = self.recent.get(i)
        {
            match self.recent_press.on_gesture(&g, tile.rect) {
                Some(PressEvent::Tap | PressEvent::LongPressEnd) => {
                    self.recent_pressed = None;
                    return Action::OpenBook(Box::new(tile.book.clone()));
                }
                None if !self.recent_press.is_down() => self.recent_pressed = None,
                _ => return Action::None,
            }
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
