//! KOReader inside the app: its picture under our title bar, touches passed
//! on. Leaving asks it to save first, and hands the book's place back.
use crate::geom::Rect;
use crate::gfx::{ColorMode, HAlign};
use crate::platform::{RefreshMode, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK2, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::TopBar;
use crate::zen::host::{self, Event, Host, Request};
use std::time::Instant;

pub struct Panel {
    top: TopBar,
    area: Rect,
    host: Option<Host>,
    store: Store,
    waker: Waker,
    dpi: u32,
    error: Option<String>,
    pixels: Vec<u8>,
    ready: bool,
    leaving: bool,
    /// When KOReader was seen gone; the next tick pops.
    gone: Option<Instant>,
    /// A touch that began on the picture and hasn't ended.
    touching: bool,
    /// Wi-Fi stays up while a plugin may be using it.
    _wifi: crate::platform::wifi::Hold,
}

impl Panel {
    pub fn new(t: &Theme, screen: Rect, store: &Store, waker: Waker, request: &Request) -> Self {
        let mut top = TopBar::new(request.title.clone(), true);
        top.place(screen, t);
        let area = screen.split_top(t.top_bar + t.border).1;
        let host = Host::start(store, request, (area.w, area.h), t.dpi as u32, waker.clone());
        let error = host.as_ref().err().map(super::failed);
        let _wifi = store.wifi().hold("plugin");
        let (store, dpi) = (store.clone(), t.dpi as u32);
        Self { top, area, host: host.ok(), store, waker, dpi, error, pixels: Vec::new(), ready: false, leaving: false, gone: None, touching: false, _wifi }
    }
    fn leave(&mut self) -> Action {
        match &mut self.host {
            Some(host) => {
                host.leave();
                self.leaving = true;
                Action::None
            }
            None => Action::Pop,
        }
    }
}

impl Screen for Panel {
    fn name(&self) -> &'static str {
        "Plugin"
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        self.top.draw(cx);
        let t = cx.theme;
        match () {
            () if !self.pixels.is_empty() && self.error.is_none() => {
                let stride = self.area.w as usize;
                if self.pixels.len() == stride * self.area.h as usize * 4 && cx.canvas.mode() != ColorMode::Gray8 {
                    cx.canvas.blit_rgba(self.area, &self.pixels, stride * 4);
                } else {
                    cx.canvas.blit_gray(self.area, &self.pixels, stride);
                }
            }
            () => {
                let text = self.error.clone().unwrap_or_else(|| "Starting…".into());
                let r = self.area.inset(t.margin);
                cx.paragraph(&text, t.body.gray(INK2), Rect { y: r.y + r.h / 3, h: r.h / 3, ..r }, HAlign::Center);
            }
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if self.leaving {
            return Action::None;
        }
        if self.top.on_gesture(&g) {
            cx.redraw();
            return self.leave();
        }
        let p = g.pos();
        if let Some(host) = &self.host {
            let (x, y) = (p.x - self.area.x, p.y - self.area.y);
            match g {
                Gesture::Down(_) if self.area.contains(p) => {
                    self.touching = true;
                    host.touch('D', x, y);
                }
                Gesture::Move(_) if self.touching => host.touch('M', x, y),
                // Held still: KOReader times its own long press.
                Gesture::LongPress(_) | Gesture::Down(_) | Gesture::Move(_) => {}
                _ if std::mem::take(&mut self.touching) => {
                    if !matches!(g, Gesture::Tap(_)) {
                        host.touch('M', x, y);
                    }
                    host.touch('E', x, y);
                }
                _ => {}
            }
        }
        if matches!(g, Gesture::Down(_)) || g.ends_touch() {
            cx.redraw();
        }
        Action::None
    }
    fn on_background(&mut self, cx: &mut EventCx) {
        let Some(host) = &mut self.host else { return };
        let events = host.take_events();
        let mut painted = false;
        for event in &events {
            match *event {
                Event::Ready => self.ready = true,
                Event::Paint(r, mode) => {
                    painted = true;
                    let r = Rect::new(r.x + self.area.x, r.y + self.area.y, r.w, r.h);
                    // Smaller changes are found and refreshed by the frame check.
                    if mode >= RefreshMode::Page {
                        cx.refresh(r, mode);
                    } else {
                        cx.redraw();
                    }
                }
                Event::Gone => {}
            }
        }
        if painted {
            host.copy(&mut self.pixels);
        }
        if events.contains(&Event::Gone) {
            if !self.leaving && !self.ready {
                self.error = Some("KOReader stopped while starting. Details are in zenverso/data/koreader/host.log.".into());
            }
            // Closed from its own menu, or on request: go back at the next tick.
            self.host = None;
            self.leaving = self.leaving || self.error.is_none();
            self.gone = Some(cx.now);
            cx.redraw();
        }
    }
    fn deadline(&self) -> Option<Instant> {
        match &self.host {
            None if self.leaving => self.gone,
            Some(host) if self.leaving => host.deadline(),
            _ => None,
        }
    }
    fn on_tick(&mut self, cx: &mut EventCx) -> Action {
        let late = self.host.as_ref().and_then(Host::deadline).is_some_and(|d| cx.now >= d);
        if self.leaving && (self.host.is_none() || late) {
            self.host = None;
            cx.refresh(cx.screen, RefreshMode::Full);
            let Some(path) = host::take_picked() else { return Action::Pop };
            if let Some(book) = self.store.library().books.into_iter().find(|b| b.path == path) {
                return Action::OpenBook(Box::new(book));
            }
            // Not a book in the library: KOReader shows it here.
            let id = path.to_string_lossy().into_owned();
            let request = Request { book: Some(host::OpenBook { path, id, place: String::new() }), ..Request::default() };
            match Host::start(&self.store, &request, (self.area.w, self.area.h), self.dpi, self.waker.clone()) {
                Ok(host) => (self.host, self.gone, self.ready, self.leaving) = (Some(host), None, false, false),
                Err(e) => {
                    self.error = Some(super::failed(&e));
                    (self.leaving, self.gone) = (false, None);
                }
            }
            return Action::None;
        }
        Action::None
    }
    fn busy(&self) -> bool {
        self.leaving || (self.host.is_some() && !self.ready)
    }
    fn on_quit(&mut self) -> anyhow::Result<()> {
        self.host = None;
        Ok(())
    }
}
