//! Wi-Fi networks: those in range, to join or forget one.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::Icon;
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::Theme;
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Keyboard, ListEvent, MenuEvent, PopupMenu, Row, TextField};
use crate::zen::network::{self, Network};
use std::time::{Duration, Instant};

enum Done {
    Found(anyhow::Result<Vec<Network>>),
    Joined(String, anyhow::Result<()>),
    Forgot(String, anyhow::Result<()>),
}

pub struct Networks {
    page: Page,
    screen: Rect,
    store: Store,
    waker: Waker,
    found: Vec<Network>,
    note: Option<String>,
    job: Option<Job<Done>>,
    /// The network whose password is being typed.
    joining: Option<String>,
    field: TextField,
    keyboard: Keyboard,
    forget: Option<(String, PopupMenu)>,
    _wifi: crate::platform::wifi::Hold,
}
impl Networks {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.set_submit("Join");
        keyboard.place(screen, t);
        let mut this = Self {
            page: Page::new(t, screen, "Wi-Fi networks", 0),
            screen,
            found: Vec::new(),
            note: None,
            job: None,
            joining: None,
            field: TextField::new("Password"),
            keyboard,
            forget: None,
            _wifi: store.wifi().hold("networks"),
            store,
            waker,
        };
        this.scan(t);
        this
    }
    fn scan(&mut self, t: &Theme) {
        // Wi-Fi may only just have been switched on: the list is empty or
        // refused for the first seconds.
        self.job = Some(Job::start(&self.waker, || {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let found = network::scan();
                if found.as_ref().is_ok_and(|f| !f.is_empty()) || Instant::now() > end || cfg!(feature = "desktop") {
                    return Done::Found(found);
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        }));
        self.rows(t);
    }
    fn rows(&mut self, t: &Theme) {
        let title = self.joining.as_ref().map_or_else(|| "Wi-Fi networks".into(), |n| format!("Join {n}"));
        let reserved = if self.joining.is_some() { t.target + t.mm(5.0) } else { 0 };
        self.page = Page::new(t, self.screen, &title, reserved);
        let strip = self.page.strip(t);
        self.field.place(Rect::new(strip.x, strip.y + t.mm(2.5), strip.w, t.target));
        let mut rows = Vec::new();
        if self.joining.is_none() {
            let working = self.job.is_some();
            let note = self.note.clone().unwrap_or_else(|| "Hold a saved network to forget it".into());
            let row = Row::new("Look again").sub(if working { "Looking…".into() } else { note }).icon(Icon::Refresh);
            rows.push(if working { row.dim() } else { row });
            for n in &self.found {
                let state = match (n.connected, n.saved, n.secured) {
                    (true, ..) => "Connected",
                    (_, true, _) => "Saved",
                    (_, _, true) => "Needs a password",
                    _ => "Open",
                };
                let row = Row::new(n.name.clone()).sub(format!("{state} · signal {}%", n.signal)).icon(Icon::ZenWifi);
                rows.push(if n.connected { row.check() } else { row });
            }
        }
        self.page.set(rows, t);
    }
    fn join(&mut self, name: String, password: Option<String>, cx: &mut EventCx) {
        cx.toast(format!("Connecting to {name}…"), None);
        // Stays on once chosen here, not only while this screen holds it.
        self.store.wifi().set_manual(true);
        self.job = Some(Job::start(&self.waker, move || {
            let done = match &password {
                Some(password) => network::join(&name, password),
                None => network::connect(&name),
            };
            Done::Joined(name, done)
        }));
        self.rows(cx.theme);
    }
}
impl Screen for Networks {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if self.joining.is_some() {
            self.field.draw(cx);
            self.keyboard.draw(cx);
        }
        if let Some((_, menu)) = &self.forget {
            menu.draw(cx);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if let Some((name, menu)) = &mut self.forget {
            let event = menu.on_gesture(&g, cx.theme);
            if let Some(event) = event {
                let name = name.clone();
                self.forget = None;
                if matches!(event, MenuEvent::Chosen(0)) {
                    self.job = Some(Job::start(&self.waker, move || {
                        let done = network::forget(&name);
                        Done::Forgot(name, done)
                    }));
                    self.rows(cx.theme);
                }
            }
            return Action::None;
        }
        if self.page.top.on_gesture(&g) {
            if self.joining.take().is_none() {
                return Action::Pop;
            }
            self.keyboard.visible = false;
            self.rows(cx.theme);
            return Action::None;
        }
        if self.joining.is_some() {
            if let Some(input) = self.keyboard.on_gesture(&g, cx.theme) {
                self.on_text_input(&input, cx);
            }
            return Action::None;
        }
        let event = self.page.on_gesture(&g, cx);
        if self.job.is_some() {
            return Action::None;
        }
        match event {
            Some(ListEvent::Tapped(0)) => self.scan(cx.theme),
            Some(ListEvent::Tapped(i)) => {
                let Some(n) = self.found.get(i - 1).cloned() else { return Action::None };
                if n.connected {
                    cx.toast("Already connected", None);
                } else if n.saved {
                    self.join(n.name, None, cx);
                } else if n.secured {
                    self.joining = Some(n.name);
                    self.field = TextField::new("Password");
                    self.field.focused = true;
                    self.keyboard.visible = true;
                    self.rows(cx.theme);
                } else {
                    self.join(n.name, Some(String::new()), cx);
                }
            }
            Some(ListEvent::LongPressed(i)) if i > 0 => {
                if let Some(n) = self.found.get(i - 1).filter(|n| n.saved || n.connected) {
                    let items = vec![(Some(Icon::Trash), format!("Forget {}", n.name)), (Some(Icon::Close), "Cancel".into())];
                    self.forget = Some((n.name.clone(), PopupMenu::open(items, g.pos(), self.page.body(), cx.theme)));
                }
            }
            _ => {}
        }
        Action::None
    }
    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        let Some(name) = self.joining.clone() else { return false };
        cx.redraw();
        if !matches!(input, TextInput::Submit) {
            self.field.edit(input);
            return true;
        }
        let password = self.field.value().to_owned();
        if !(8..=64).contains(&password.len()) {
            cx.toast("A Wi-Fi password has at least 8 characters", None);
            return true;
        }
        self.joining = None;
        self.keyboard.visible = false;
        self.join(name, Some(password), cx);
        true
    }
    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }
    fn on_background(&mut self, cx: &mut EventCx) {
        let Some(done) = self.job.as_ref().and_then(Job::take) else { return };
        self.job = None;
        match done {
            Done::Found(Ok(found)) => {
                self.note = found.is_empty().then(|| "No networks found".into());
                self.found = found;
            }
            Done::Found(Err(e)) => self.note = Some(failed(&e)),
            Done::Joined(name, Ok(())) => {
                cx.toast(format!("Connected to {name}"), Some(Icon::Check));
                self.scan(cx.theme);
            }
            Done::Joined(name, Err(e)) => cx.toast(format!("Couldn't join {name}: {}", failed(&e)), None),
            Done::Forgot(name, Ok(())) => {
                cx.toast(format!("Forgot {name}"), None);
                self.scan(cx.theme);
            }
            Done::Forgot(name, Err(e)) => cx.toast(format!("Couldn't forget {name}: {}", failed(&e)), None),
        }
        self.rows(cx.theme);
        cx.redraw();
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
}
