//! Plugins: the installed ones (tap opens, hold pins or removes) and the
//! catalogue to install from.
use super::panel::Panel;
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::platform::{KeyAction, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK2, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{ListEvent, MenuEvent, PopupMenu, Row, Segmented};
use crate::zen::plugins::{self, Installed, Listed};
use crate::zen::{Config, host};

enum Done {
    Browse(anyhow::Result<Vec<Listed>>),
    Install(anyhow::Result<String>),
    /// Installed plugins with a newer release: name and version.
    Updates(Vec<(String, String)>),
}
#[derive(Clone, Copy)]
enum Choice {
    Open,
    Pin,
    Update,
    Remove,
}

pub struct Plugins {
    page: Page,
    screen: Rect,
    tabs: Segmented,
    browsing: bool,
    store: Store,
    waker: Waker,
    installed: Vec<Installed>,
    listed: Vec<Listed>,
    updates: Vec<(String, String)>,
    config: Config,
    job: Option<Job<Done>>,
    message: Option<String>,
    menu: Option<(usize, Vec<Choice>, PopupMenu)>,
}

impl Plugins {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut page = Page::new(t, screen, "Plugins", t.target + t.mm(5.0));
        page.top.show_battery = true;
        let mut tabs = Segmented::texts(&["Installed", "Browse"], 0);
        let strip = page.strip(t);
        tabs.place(Rect::new(strip.x, strip.y + t.mm(2.5), strip.w, t.target));
        let mut this = Self {
            page,
            screen,
            tabs,
            browsing: false,
            installed: Vec::new(),
            listed: Vec::new(),
            updates: Vec::new(),
            config: Config::load(&store),
            store,
            waker,
            job: None,
            message: None,
            menu: None,
        };
        this.reload(t);
        let ours: Vec<Installed> = this.installed.iter().filter(|p| p.receipt.is_some()).cloned().collect();
        if !ours.is_empty() {
            this.start(move || Done::Updates(ours.iter().filter_map(|p| Some((p.name.clone(), plugins::update_for(p)?))).collect()));
        }
        this
    }
    /// Runs `work` once Wi-Fi is up, one job at a time.
    fn start(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let wifi = self.store.wifi();
        self.job = Some(Job::start(&self.waker, move || {
            let hold = wifi.hold("plugins");
            let _ = hold.wait_connected(std::time::Duration::from_secs(25));
            work()
        }));
    }
    fn reload(&mut self, t: &Theme) {
        self.installed = plugins::installed(&self.store);
        self.rows(t);
    }
    fn rows(&mut self, t: &Theme) {
        let rows = if self.browsing {
            let have = |p: &Listed| self.installed.iter().any(|i| i.name == p.name());
            self.listed
                .iter()
                .map(|p| {
                    let row = Row::new(p.name()).sub(p.description.clone().unwrap_or_default());
                    row.value(if have(p) { "Installed".to_owned() } else { format!("★ {}", p.stars) })
                })
                .collect()
        } else {
            self.installed
                .iter()
                .map(|p| {
                    let row = Row::new(p.title.clone()).sub(p.description.clone()).chevron();
                    if self.updates.iter().any(|(name, _)| *name == p.name) {
                        row.value("Update")
                    } else if self.config.pinned.contains(&p.name) {
                        row.icon(Icon::Pin)
                    } else {
                        row
                    }
                })
                .collect()
        };
        self.page.set(rows, t);
    }
    fn install(&mut self, repo: String, branch: String) {
        self.message = Some(format!("Installing {}…", repo.rsplit('/').next().unwrap_or_default()));
        let store = self.store.clone();
        self.start(move || Done::Install(plugins::install(&store, &repo, &branch)));
    }
    fn open(&self, i: usize, cx: &EventCx) -> Action {
        let Some(plugin) = self.installed.get(i) else { return Action::None };
        open(cx.theme, self.screen, &self.store, self.waker.clone(), &plugin.name, &plugin.title)
    }
    fn chosen(&mut self, i: usize, choice: Choice, cx: &mut EventCx) -> Action {
        let Some(plugin) = self.installed.get(i).cloned() else { return Action::None };
        match choice {
            Choice::Open => return self.open(i, cx),
            Choice::Pin => {
                self.config = Config::update(&self.store, |c| {
                    if c.pinned.contains(&plugin.name) {
                        c.pinned.retain(|p| *p != plugin.name);
                    } else {
                        c.pinned.push(plugin.name.clone());
                    }
                });
            }
            Choice::Update => {
                if let Some(receipt) = plugin.receipt {
                    self.install(receipt.repo, "main".into());
                }
            }
            Choice::Remove => match plugins::remove(&self.store, &plugin) {
                Ok(()) => cx.toast(format!("{} removed", plugin.title), None),
                Err(e) => cx.toast(failed(&e), None),
            },
        }
        self.reload(cx.theme);
        cx.redraw();
        Action::None
    }
}

/// Opens `plugin`'s menu, over the open book if there is one.
pub fn open(t: &Theme, screen: Rect, store: &Store, waker: Waker, plugin: &str, title: &str) -> Action {
    let request =
        host::Request { title: title.to_owned(), book: host::open_book(), plugin: Some(plugin.to_owned()), ..host::Request::default() };
    Action::Push(Box::new(Panel::new(t, screen, store, waker, &request)))
}

impl Screen for Plugins {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        self.tabs.draw(cx);
        let empty = if self.browsing { self.listed.is_empty() } else { self.installed.is_empty() };
        let text = self.message.clone().or_else(|| {
            empty.then(|| match (host::koreader(), self.browsing) {
                (None, _) => "Plugins need KOReader on this device, in the koreader folder.".into(),
                (_, true) if self.job.is_some() => "Loading the plugin list…".into(),
                (_, true) => "No plugins found.".into(),
                (_, false) => "No plugins yet. Browse to install some.".into(),
            })
        });
        if let Some(text) = text {
            let t = cx.theme;
            let b = self.page.body();
            let r = Rect::new(b.x + t.margin, b.y + t.mm(8.0), b.w - 2 * t.margin, t.mm(24.0));
            cx.fill(r, crate::ui::theme::PAPER);
            cx.paragraph(&text, t.body.gray(INK2), r, HAlign::Center);
        }
        if let Some((_, _, menu)) = &mut self.menu {
            menu.draw(cx);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if let Some((i, choices, menu)) = &mut self.menu {
            let (i, event) = (*i, menu.on_gesture(&g, cx.theme));
            let choice = match event {
                Some(MenuEvent::Chosen(c)) => choices.get(c).copied(),
                _ => None,
            };
            if event.is_some() {
                self.menu = None;
            }
            return choice.map_or(Action::None, |c| self.chosen(i, c, cx));
        }
        if self.page.top.on_gesture(&g) {
            return Action::Pop;
        }
        if let Some(tab) = self.tabs.on_gesture(&g) {
            self.browsing = tab == 1;
            self.message = None;
            self.page.list.page = 0;
            self.rows(cx.theme);
            if self.browsing && self.listed.is_empty() {
                self.start(|| Done::Browse(plugins::browse("")));
            }
            return Action::None;
        }
        match self.page.on_gesture(&g, cx) {
            Some(ListEvent::Tapped(i)) if self.browsing => {
                let installing = self.message.is_some();
                if let Some(p) = self.listed.get(i).cloned().filter(|_| !installing) {
                    self.install(p.full_name, p.default_branch);
                }
            }
            Some(ListEvent::Tapped(i)) => return self.open(i, cx),
            Some(ListEvent::LongPressed(i)) if !self.browsing => {
                let Some(p) = self.installed.get(i) else { return Action::None };
                let pin = if self.config.pinned.contains(&p.name) { "Remove from launcher" } else { "Add to launcher" };
                let mut choices = vec![Choice::Open, Choice::Pin];
                let mut items = vec![(Some(Icon::BookOpen), "Open".to_owned()), (Some(Icon::Pin), pin.to_owned())];
                if let Some((_, version)) = self.updates.iter().find(|(name, _)| *name == p.name) {
                    choices.push(Choice::Update);
                    items.push((Some(Icon::Refresh), format!("Update to {version}")));
                }
                if p.ours {
                    choices.push(Choice::Remove);
                    items.push((Some(Icon::Trash), "Remove".to_owned()));
                }
                let menu = PopupMenu::open(items, g.pos(), self.page.body(), cx.theme);
                self.page.list.cancel_press();
                self.menu = Some((i, choices, menu));
            }
            _ => {}
        }
        Action::None
    }
    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }
    fn on_background(&mut self, cx: &mut EventCx) {
        let Some(done) = self.job.as_ref().and_then(Job::take) else { return };
        self.job = None;
        self.message = None;
        match done {
            Done::Browse(Ok(listed)) => self.listed = listed,
            Done::Browse(Err(e)) => self.message = Some(format!("Couldn't load the plugin list: {}", failed(&e))),
            Done::Install(Ok(name)) => {
                self.updates.retain(|(n, _)| *n != name);
                cx.toast(format!("{name} installed"), Some(Icon::Check));
            }
            Done::Install(Err(e)) => cx.toast(format!("Couldn't install: {}", failed(&e)), None),
            Done::Updates(updates) => self.updates = updates,
        }
        self.reload(cx.theme);
        cx.redraw();
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
}
