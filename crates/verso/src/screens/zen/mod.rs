//! ZenVerso's own screens: plugins and the panel they run in, the launcher,
//! highlights across books, online book search, and layout and setup.
pub mod battery;
pub mod bookbasket;
pub mod details;
pub mod filesync;
pub mod floatdict;
pub mod highlights;
pub mod launcher;
pub mod networks;
pub mod online;
pub mod panel;
pub mod plugins;
pub mod rakuyomi;
pub mod settings;
pub mod setup;
pub mod word_review;
pub mod xray;

use crate::geom::Rect;
use crate::platform::{KeyAction, RefreshMode, Waker};
use crate::screens::EventCx;
use crate::ui::gesture::Gesture;
use crate::ui::theme::Theme;
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{List, ListEvent, Pager, Row, TopBar};
use std::sync::mpsc::{Receiver, channel};

/// A title bar over a paged list, shared by the screens here.
pub(super) struct Page {
    pub top: TopBar,
    pub list: List,
    pager: Pager,
    area: Rect,
    row_h: i32,
    reserved: i32,
}
impl Page {
    /// `reserved` is kept free between the title and the list.
    pub fn new(t: &Theme, screen: Rect, title: &str, reserved: i32) -> Self {
        let mut top = TopBar::new(title, true);
        top.place(screen, t);
        let mut page = Self {
            top,
            list: List::new(Vec::new()),
            pager: Pager::new(1),
            area: screen.split_top(t.top_bar).1,
            row_h: t.row2,
            reserved,
        };
        page.set(Vec::new(), t);
        page
    }
    /// The strip kept free under the title.
    pub fn strip(&self, t: &Theme) -> Rect {
        Rect::new(self.area.x + t.margin, self.area.y, self.area.w - 2 * t.margin, self.reserved)
    }
    pub fn set(&mut self, rows: Vec<Row>, t: &Theme) {
        let at = self.list.page;
        self.list = List::new(rows);
        self.list.slot = t.target;
        self.list.page = at;
        let pager_h = t.target;
        let body = Rect::new(
            self.area.x,
            self.area.y + self.reserved,
            self.area.w,
            self.area.h - self.reserved - pager_h - t.margin,
        );
        self.list.place(body, self.row_h, t.margin);
        self.pager.place(Rect::new(self.area.x + t.margin, body.bottom(), self.area.w - 2 * t.margin, pager_h), t);
        self.pager.set(self.list.page, self.list.paging().pages());
    }
    pub fn body(&self) -> Rect {
        self.list.rect()
    }
    pub fn draw(&mut self, cx: &mut DrawCx) {
        self.top.draw(cx);
        self.list.draw(cx);
        if self.pager.visible() {
            self.pager.draw(cx);
        }
    }
    fn turned(&mut self, cx: &mut EventCx) {
        if self.list.page != self.pager.page {
            self.list.page = self.pager.page;
            cx.refresh(self.list.rect(), RefreshMode::Ui);
        }
    }
    pub fn on_gesture(&mut self, g: &Gesture, cx: &mut EventCx) -> Option<ListEvent> {
        self.pager.on_gesture(g);
        if let Gesture::Swipe { dir, .. } = *g {
            self.pager.on_swipe(dir);
        }
        self.turned(cx);
        self.list.on_gesture(g)
    }
    pub fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) {
        self.pager.on_key(key);
        self.turned(cx);
    }
}

/// One job on its own thread, its result taken in `on_background`.
pub(super) struct Job<T>(Receiver<T>);
impl<T: Send + 'static> Job<T> {
    pub fn start(waker: &Waker, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let waker = waker.clone();
        let spawned = std::thread::Builder::new().name("zen-job".into()).spawn(move || {
            let _ = tx.send(work());
            waker.wake();
        });
        if let Err(e) = spawned {
            log::warn!("starting a job: {e}");
        }
        Self(rx)
    }
    /// The result once, when it's there.
    pub fn take(&self) -> Option<T> {
        self.0.try_recv().ok()
    }
}

/// The two lines most screens end a failure with.
pub(super) fn failed(e: &anyhow::Error) -> String {
    log::warn!("{e:#}");
    let text = format!("{e:#}");
    let mut text = text.chars().take(160);
    text.next().map(|c| c.to_uppercase().chain(text).collect()).unwrap_or_default()
}
