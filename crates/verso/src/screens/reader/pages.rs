//! The page browser: nine, four or one page at a time as pictures, to go to
//! one; or only the bookmarked pages.
//! The engine draws them one by one like pages ahead of a turn, so turning
//! the browser's own page or closing it leaves at most one to finish.
use super::*;
use crate::geom::Point;
use crate::gfx::ColorMode;
use crate::ui::theme::INK2;
use crate::ui::widgets::{IconButton, Pager, TopBar};

pub(super) struct PagesView {
    top: TopBar,
    pager: Pager,
    cells: Vec<Rect>,
    /// Pages across: 3, 2 or 1.
    columns: usize,
    size: IconButton,
    mark: IconButton,
    /// The pages to show; None is every page.
    only: Option<Vec<usize>>,
    screen: Rect,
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
    /// Show only bookmarked pages, or all again.
    Marked(bool),
}
impl PagesView {
    pub fn new(t: &Theme, screen: Rect, page: usize, pages: usize, generation: u64) -> Self {
        let mut top = TopBar::new("Pages", true);
        top.place(screen, t);
        let mut size = IconButton::new(Icon::ZoomIn);
        let mut mark = IconButton::new(Icon::Bookmark);
        let y = top.rect().center().y;
        size.place_at(Point::new(screen.right() - t.margin - t.target / 2, y), t);
        mark.place_at(Point::new(size.rect().x - t.target / 2, y), t);
        let mut view = Self {
            top,
            pager: Pager::new(1),
            cells: Vec::new(),
            columns: 3,
            size,
            mark,
            only: None,
            screen,
            thumbs: Default::default(),
            pages,
            generation,
            waiting: None,
            pressed: None,
        };
        view.place(t, page);
        view
    }
    fn shown(&self) -> usize {
        self.columns * self.columns
    }
    fn count(&self) -> usize {
        self.only.as_ref().map_or(self.pages, Vec::len)
    }
    /// The page in place `i` of the list.
    fn page(&self, i: usize) -> Option<usize> {
        match &self.only {
            Some(only) => only.get(i).copied(),
            None => (i < self.pages).then_some(i),
        }
    }
    /// Lays the pictures out again, with `page` among those shown.
    fn place(&mut self, t: &Theme, page: usize) {
        let (screen, columns) = (self.screen, self.columns as i32);
        let at = self.only.as_ref().map_or(page, |only| only.iter().position(|p| *p >= page).unwrap_or(0));
        let sheets = self.count().div_ceil(self.shown()).max(1);
        self.pager = Pager::new(sheets);
        self.pager.place(Rect::new(t.margin, screen.bottom() - t.target - t.mm(1.0), screen.w - 2 * t.margin, t.target), t);
        self.pager.set((at / self.shown()).min(sheets - 1), sheets);
        let top = self.top.rect().bottom() + t.mm(2.0);
        let area = Rect::new(t.margin, top, screen.w - 2 * t.margin, self.pager.rect().y - top - t.mm(1.0));
        let (gap, row_gap, label) = (t.mm(4.0), t.mm(1.5), t.mm(5.0));
        let cell = ((area.w - (columns - 1) * gap) / columns, (area.h - (columns - 1) * row_gap) / columns);
        let h = (cell.1 - label).min(cell.0 * screen.h / screen.w);
        let w = h * screen.w / screen.h;
        let rect = |i: i32| {
            let x = area.x + (i % columns) * (cell.0 + gap) + (cell.0 - w) / 2;
            Rect::new(x, area.y + (i / columns) * (cell.1 + row_gap), w, h)
        };
        self.cells = (0..columns * columns).map(rect).collect();
        self.thumbs.clear();
        self.waiting = None;
    }
    pub fn show_only(&mut self, only: Option<Vec<usize>>, t: &Theme, page: usize) {
        self.mark.icon = if only.is_some() { Icon::BookmarkFilled } else { Icon::Bookmark };
        self.only = only;
        self.place(t, page);
    }
    fn first(&self) -> usize {
        self.pager.page * self.shown()
    }
    /// The next page on show without a picture, if none is being drawn.
    pub fn next(&mut self) -> Option<usize> {
        if self.waiting.is_some() {
            return None;
        }
        let first = self.first();
        self.waiting = (first..first + self.shown()).filter_map(|i| self.page(i)).find(|p| !self.thumbs.contains_key(p));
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
        self.size.draw(cx);
        self.mark.draw(cx);
        let first = self.first();
        for (i, cell) in self.cells.iter().enumerate() {
            let Some(page) = self.page(first + i) else { break };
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
    pub fn on_gesture(&mut self, g: &Gesture, t: &Theme) -> Option<PagesEvent> {
        if self.top.on_gesture(g) {
            return Some(PagesEvent::Close);
        }
        if self.size.on_gesture(g) {
            let here = self.page(self.first()).unwrap_or(0);
            self.columns = if self.columns == 1 { 3 } else { self.columns - 1 };
            self.place(t, here);
            return None;
        }
        if self.mark.on_gesture(g) {
            return Some(PagesEvent::Marked(self.only.is_none()));
        }
        self.pager.on_gesture(g);
        if let Gesture::Swipe { dir, .. } = *g {
            self.pager.on_swipe(dir);
        }
        let hit = self.cells.iter().position(|c| c.contains(g.pos())).filter(|i| self.page(self.first() + i).is_some());
        match g {
            Gesture::Down(_) => self.pressed = hit,
            Gesture::Tap(_) => {
                let i = self.pressed.take()?;
                return self.page(self.first() + i).map(PagesEvent::Go);
            }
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
    pub(super) fn show_marked_pages(&mut self, on: bool, cx: &mut EventCx) {
        let marked: Vec<usize> = (0..self.pages).filter(|p| self.annotations.bookmarked(*p)).collect();
        if on && marked.is_empty() {
            cx.toast("No bookmarked pages in this book", None);
            return;
        }
        let page = self.target;
        if let Overlay::Pages(view) = &mut self.overlay {
            view.show_only(on.then_some(marked), cx.theme, page);
        }
        self.ask_pages();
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
