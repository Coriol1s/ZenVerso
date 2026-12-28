//! FileSync screen: starts the embedded HTTP wireless file manager, displays
//! the Kindle's IP URL and scannable QR code, keeps the device awake while
//! open, and stops cleanly on Back/Stop/Sleep.
use crate::geom::Rect;
use crate::gfx::{Family, HAlign, TextStyle, Weight};
use crate::platform::Waker;
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK, INK2, LINE, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Button, ButtonKind, TopBar, qr::draw_qr};
use crate::zen::filesync::{FileSyncServer, FileSyncStatus};

pub struct FileSyncScreen {
    screen: Rect,
    top: TopBar,
    server: Option<FileSyncServer>,
    status: FileSyncStatus,
    qr: Option<(String, qrcode::QrCode)>,
    stop_btn: Button,
}

impl FileSyncScreen {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut top = TopBar::new("FileSync", true);
        top.show_battery = true;
        top.place(screen, t);
        let server = FileSyncServer::start(&store, waker);
        let status = server.snapshot();
        let mut stop_btn = Button::new("Stop & close", ButtonKind::Primary);
        let content = screen.split_top(t.top_bar).1.inset(t.margin);
        stop_btn.place(Rect::new(content.x, content.bottom() - t.button_h, content.w, t.button_h), t);
        let mut this = Self { screen, top, server: Some(server), status, qr: None, stop_btn };
        this.sync_qr();
        this
    }

    fn sync_qr(&mut self) {
        if let Some(url) = &self.status.url
            && self.qr.as_ref().map(|(u, _)| u) != Some(url)
            && let Ok(code) = qrcode::QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::M)
        {
            self.qr = Some((url.clone(), code));
        }
    }

    fn stop_server(&mut self) {
        if let Some(mut s) = self.server.take() {
            s.stop();
        }
    }
}

impl Drop for FileSyncScreen {
    fn drop(&mut self) {
        self.stop_server();
    }
}

impl Screen for FileSyncScreen {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.top.draw(cx);
        let t = cx.theme;
        let content = self.screen.split_top(t.top_bar).1.inset(t.margin);
        let mut y = content.y + t.mm(2.0);

        let url_text = self
            .status
            .url
            .clone()
            .or_else(|| self.status.error.clone())
            .unwrap_or_else(|| "Starting Wi-Fi file manager…".to_owned());

        cx.line(
            "Open this address in Safari on your iPad or computer:",
            t.small.gray(INK2),
            Rect::new(content.x, y, content.w, t.mm(5.5)),
            HAlign::Center,
        );
        y += t.mm(6.5);
        cx.line(
            &url_text,
            TextStyle::new(t.title.size, Weight::SemiBold, Family::Sans).gray(INK),
            Rect::new(content.x, y, content.w, t.mm(9.0)),
            HAlign::Center,
        );
        y += t.mm(10.5);

        if let Some((_, qr)) = &self.qr {
            let qr_sz =
                t.mm(44.0).min(content.w / 2).min((content.bottom() - t.button_h - y - t.mm(22.0)).max(t.mm(24.0)));
            let qr_rect = Rect::new(content.center().x - qr_sz / 2, y, qr_sz, qr_sz);
            draw_qr(cx, qr_rect, qr);
            y = qr_rect.bottom() + t.mm(4.0);
        }

        cx.line(
            "Screen stays awake while FileSync is open · System folders protected",
            t.caption.gray(INK2),
            Rect::new(content.x, y, content.w, t.mm(5.0)),
            HAlign::Center,
        );
        y += t.mm(6.5);

        let log_bottom = content.bottom() - t.button_h - t.mm(4.0);
        if y < log_bottom {
            cx.fill(Rect::new(content.x, y, content.w, t.hairline), LINE);
            y += t.mm(2.0);
            let row_h = t.mm(5.0);
            for line in self.status.log.iter().take(6) {
                if y + row_h > log_bottom {
                    break;
                }
                cx.line(line, t.small.gray(INK2), Rect::new(content.x, y, content.w, row_h), HAlign::Left);
                y += row_h;
            }
        }
        self.stop_btn.draw(cx);
    }

    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.top.on_gesture(&g) || self.stop_btn.on_gesture(&g) {
            self.stop_server();
            return Action::Pop;
        }
        Action::None
    }

    fn on_background(&mut self, cx: &mut EventCx) {
        if let Some(s) = &self.server {
            self.status = s.snapshot();
            self.sync_qr();
            cx.redraw();
        }
    }

    fn on_leave(&mut self) {
        self.stop_server();
    }

    fn on_sleep(&mut self) {
        self.stop_server();
        self.status.running = false;
        self.status.url = None;
        self.status.error = Some("Stopped on sleep — close and reopen FileSync to restart".to_owned());
        self.qr = None;
    }

    fn busy(&self) -> bool {
        self.server.is_some() && self.status.url.is_none() && self.status.error.is_none()
    }
}
