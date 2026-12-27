//! The Spines view, after Bookshelf: books stand on shelves in the same
//! `Grid`, a narrow cell each, thicker and taller with the book's length.
//! Folders and groups stand among them as boxes. The title runs up the
//! spine, drawn on its own small canvas and turned.
use super::text::folder_name;
use super::*;
use crate::gfx::Canvas;
use crate::ui::theme::FILL;

const CELL_MM: f32 = 8.4;
const SHELF_MM: f32 = 43.0;

pub(super) fn spine_grid(area: Rect, count: usize, t: &Theme) -> Grid {
    let gap = t.mm(4.5);
    let cols = (area.w / t.mm(CELL_MM)).max(1);
    let rows = ((area.h + gap) / (t.mm(SHELF_MM) + gap)).max(1);
    let mut grid = Grid::new(count, cols as usize, rows as usize);
    grid.place(area, 0, gap);
    grid
}

/// A stable number from the title, for the spine's shade.
fn seed(text: &str) -> u32 {
    text.bytes().fold(2_166_136_261, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619))
}

/// One line of text running up `rect` from its bottom.
fn upward(cx: &mut DrawCx, text: &str, style: TextStyle, rect: Rect, paper: u8) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let (w, h) = (rect.h, rect.w);
    let mut flat = Canvas::with_mode(w as u32, h as u32, crate::gfx::ColorMode::Gray8);
    flat.fill(paper);
    cx.text.line(&mut flat, text, style, Rect::new(0, 0, w, h), HAlign::Center);
    let source = flat.raw();
    let mut turned = vec![paper; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            turned[((w - 1 - x) * h + y) as usize] = source[(y * w + x) as usize];
        }
    }
    cx.canvas.blit_gray(rect, &turned, h as usize);
}

impl Books {
    pub(super) fn spines(&self) -> bool {
        self.view == LibraryView::Spines && !self.is_home()
    }
    pub(super) fn draw_spine(&self, cx: &mut DrawCx, i: usize, cell: Rect) {
        let t = cx.theme;
        // The shelf, a little wider than the books so rows read as shelves.
        cx.fill(Rect::new(cell.x, cell.bottom() - t.border, cell.w, t.border), INK);
        let stand = Rect { h: cell.h - t.border, ..cell };
        let pressed = self.grid.pressed() == Some(i);
        let boxed = match (self.folders.get(i), self.tile(i)) {
            (Some(path), _) => Some(folder_name(path, cx.l10n)),
            (None, Some(tile)) => Some(tile.name.clone()),
            (None, None) => None,
        };
        let (title, length, finished, target) = match boxed {
            Some(name) => (name, u32::MAX, false, self.folders.get(i).map(|p| Target::Folder(p.clone()))),
            None => {
                let Some(book) = self.grid_book(i) else { return };
                let finished = self.states.get(&book.id).is_some_and(|s| s.finished);
                (book.metadata.title.clone(), book.metadata.length, finished, Some(Target::Book(book.id.clone())))
            }
        };
        let hash = seed(&title);
        // Up to 1.2 million characters, a very long novel, fills the cell.
        let thick = (length.min(1_200_000) as f32 / 1_200_000.0).sqrt();
        let w = (cell.w as f32 * (0.62 + 0.36 * thick)) as i32;
        let h = stand.h * (86 + (hash % 13) as i32) / 100;
        let spine = Rect::new(cell.x + (cell.w - w) / 2, stand.bottom() - h, w, h);
        let shades = [PAPER, FILL, INK_FILL, 0x44, PAPER, 0x66];
        let paper = if pressed { INK } else if length == u32::MAX { PAPER } else { shades[(hash >> 8) as usize % shades.len()] };
        let ink = if paper < 0x80 { PAPER } else { INK };
        cx.fill(spine, paper);
        cx.canvas.stroke_rounded_rect(spine, 0.0, t.hairline as f32, INK);
        let band = t.mm(2.4);
        for y in [spine.y + band, spine.bottom() - band] {
            cx.fill(Rect::new(spine.x, y, spine.w, t.hairline.max(2) / 2 + 1), ink);
        }
        let style = t.small.weight(Weight::SemiBold).gray(ink);
        let text = Rect::new(spine.x + t.hairline, spine.y + band + t.mm(0.8), spine.w - 2 * t.hairline, spine.h - 2 * band - t.mm(1.6));
        upward(cx, &title, style, text, paper);
        if length == u32::MAX {
            cx.icon(Icon::Folder, Rect { h: band, ..spine }, t.mm(2.0), ink);
        } else if finished {
            cx.icon(Icon::Check, Rect { h: band, ..spine }, t.mm(2.0), ink);
        }
        if pressed {
            cx.hint(cell, RefreshMode::Fast);
        }
        if self.selection.is_some()
            && let Some(target) = target
        {
            self.draw_tick(cx, target, cell, spine);
        }
    }
}
