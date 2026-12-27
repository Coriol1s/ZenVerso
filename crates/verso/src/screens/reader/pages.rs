//! The page browser: nine pages at a time as small pictures, to go to one.
//! The engine draws them one by one like pages ahead of a turn, so turning
//! the browser's own page or closing it leaves at most one to finish.
use super::*;
use crate::gfx::ColorMode;
use crate::ui::theme::INK2;
use crate::ui::widgets::{Pager, TopBar};

const COLUMNS: usize = 3;
const SHOWN: usize = 9;

pub(super) struct PagesView {
    top: TopBar,
    pager: Pager,
    cells: Vec<Rect>,
    thumbs: std::collections::BTreeMap<usize, Vec<u8>>,
    pages: usize,
    pub generation: u64,
    /// The page the engine is drawing for this.
    pub waiting: Option<usize>,
    pressed: Option<usize>,
}
pub(super) enum PagesEvent {
    Close,
    Go(usize),
}
impl PagesView {
    pub fn new(t: &Theme, screen: Rect, page: usize, pages: usize, generation: u64) -> Self {
        let mut top = TopBar::new("Pages", true);
        top.place(screen, t);
        let mut pager = Pager::new(pages.div_ceil(SHOWN).max(1));
        pager.place(Rect::new(t.margin, screen.bottom() - t.target - t.mm(1.0), screen.w - 2 * t.margin, t.target), t);
        pager.set(page / SHOWN, pages.div_ceil(SHOWN).max(1));
        let area = Rect::new(t.margin, top.rect().bottom() + t.mm(2.0), screen.w - 2 * t.margin, 0);
        let area = Rect { h: pager.rect().y - area.y - t.mm(1.0), ..area };
        let (gap, label) = (t.mm(4.0), t.mm(5.0));
        let cell = Rect::new(0, 0, (area.w - 2 * gap) / 3, (area.h - 2 * t.mm(1.5)) / 3);
        let h = (cell.h - label).min(cell.w * screen.h / screen.w);
        let w = h * screen.w / screen.h;
        let cells = (0..SHOWN)
            .map(|i| {
                let (column, row) = ((i % COLUMNS) as i32, (i / COLUMNS) as i32);
                let x = area.x + column * (cell.w + gap) + (cell.w - w) / 2;
                Rect::new(x, area.y + row * (cell.h + t.mm(1.5)), w, h)
            })
            .collect();
        Self { top, pager, cells, thumbs: Default::default(), pages, generation, waiting: None, pressed: None }
    }
    fn first(&self) -> usize {
        self.pager.page * SHOWN
    }
    /// The next page on show without a picture, if none is being drawn.
    pub fn next(&mut self) -> Option<usize> {
        if self.waiting.is_some() {
            return None;
        }
        let first = self.first();
        self.waiting = (first..(first + SHOWN).min(self.pages)).find(|p| !self.thumbs.contains_key(p));
        self.waiting
    }
    /// Keeps `page` small; its own pixels go back to the engine.
    pub fn take(&mut self, page: &Page, screen: Rect) {
        self.waiting = None;
        let Some(cell) = self.cells.first() else { return };
        let bytes = if page.color == ColorMode::Gray8 { 1 } else { 4 };
        self.thumbs.insert(page.number, shrink(&page.pixels, (screen.w as usize, screen.h as usize), bytes, (cell.w as usize, cell.h as usize)));
    }
    pub fn draw(&mut self, cx: &mut DrawCx, current: usize) {
        let t = cx.theme;
        cx.fill(cx.canvas.bounds(), crate::ui::theme::PAPER);
        self.top.draw(cx);
        let first = self.first();
        for (i, cell) in self.cells.iter().enumerate().take(self.pages.saturating_sub(first)) {
            let page = first + i;
            match self.thumbs.get(&page) {
                Some(thumb) => cx.canvas.blit_gray(*cell, thumb, cell.w as usize),
                None => cx.line("…", t.body.gray(INK2), *cell, HAlign::Center),
            }
            let bold = page == current || self.pressed == Some(i);
            let width = if bold { 3 * t.border } else { t.hairline };
            cx.canvas.stroke_rounded_rect(*cell, 0.0, width as f32, INK);
            let label = Rect::new(cell.x, cell.bottom(), cell.w, t.mm(5.0));
            cx.line(&format!("{}", page + 1), t.small, label, HAlign::Center);
        }
        if self.pager.visible() {
            self.pager.draw(cx);
        }
    }
    pub fn on_gesture(&mut self, g: &Gesture) -> Option<PagesEvent> {
        if self.top.on_gesture(g) {
            return Some(PagesEvent::Close);
        }
        self.pager.on_gesture(g);
        if let Gesture::Swipe { dir, .. } = *g {
            self.pager.on_swipe(dir);
        }
        let hit = self.cells.iter().position(|c| c.contains(g.pos())).filter(|i| self.first() + i < self.pages);
        match g {
            Gesture::Down(_) => self.pressed = hit,
            Gesture::Tap(_) => return self.pressed.take().map(|i| PagesEvent::Go(self.first() + i)),
            _ if g.ends_touch() => self.pressed = None,
            _ => {}
        }
        None
    }
    pub fn on_key(&mut self, key: KeyAction) -> bool {
        self.pager.on_key(key).is_some()
    }
}

/// Averages each block of the page into a pixel; colour becomes gray.
fn shrink(from: &[u8], (w, h): (usize, usize), bytes: usize, (tw, th): (usize, usize)) -> Vec<u8> {
    if from.len() < w * h * bytes || w == 0 || h == 0 {
        return vec![0xff; tw * th];
    }
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        let (y0, y1) = (y * h / th, ((y + 1) * h / th).max(y * h / th + 1));
        for x in 0..tw {
            let (x0, x1) = (x * w / tw, ((x + 1) * w / tw).max(x * w / tw + 1));
            let mut sum = 0u32;
            for row in y0..y1 {
                // Green stands for the brightness of a colour pixel.
                let line = &from[(row * w + x0) * bytes..(row * w + x1) * bytes];
                sum += line.iter().skip(bytes / 2).step_by(bytes).map(|&v| u32::from(v)).sum::<u32>();
            }
            out.push((sum / ((y1 - y0) * (x1 - x0)) as u32) as u8);
        }
    }
    out
}

impl Reader {
    pub(super) fn open_pages(&mut self, cx: &mut EventCx) {
        let view = PagesView::new(cx.theme, self.screen, self.target, self.pages, self.cache.generation);
        self.overlay = Overlay::Pages(Box::new(view));
        self.ask_pages();
        cx.redraw();
    }
    /// Asks the engine for the browser's next picture.
    pub(super) fn ask_pages(&mut self) {
        let generation = self.cache.generation;
        let Overlay::Pages(view) = &mut self.overlay else { return };
        if view.generation != generation {
            (view.generation, view.waiting, view.pages) = (generation, None, self.pages);
            view.thumbs.clear();
        }
        if let Some(number) = view.next() {
            self.worker.send(Command::Page { generation, number, part: 0, dark: self.dark, prefetch: true });
        }
    }
    /// Takes a reply that is the browser's; the page on screen's own replies
    /// go on to the reader.
    pub(super) fn browser_reply(&mut self, reply: &Reply, cx: &mut EventCx) -> bool {
        let Overlay::Pages(view) = &mut self.overlay else { return false };
        let ours = |generation: &u64, number: &usize| *generation == view.generation && Some(*number) == view.waiting;
        match reply {
            Reply::Page(page) if ours(&page.generation, &page.number) => view.take(page, self.screen),
            Reply::PrefetchDropped { generation, number, .. } if ours(generation, number) => view.waiting = None,
            Reply::PageFailed { generation, number, .. } if ours(generation, number) => {
                view.waiting = None;
                view.thumbs.insert(*number, vec![0xff; (view.cells[0].w * view.cells[0].h) as usize]);
            }
            _ => return false,
        }
        self.ask_pages();
        cx.redraw();
        true
    }
}

#[cfg(test)]
mod pages_tests {
    #[test]
    fn a_page_shrinks_to_its_average() {
        assert_eq!(super::shrink(&[0, 100, 200, 100], (2, 2), 1, (1, 1)), [100]);
        assert_eq!(super::shrink(&[9, 50, 9, 255, 9, 150, 9, 255], (2, 1), 4, (1, 1)), [9]);
    }
}
