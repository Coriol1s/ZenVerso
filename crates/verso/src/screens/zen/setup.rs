//! Import, backup and restore: bringing over Verso and ZenOS, and backups.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::Icon;
use crate::platform::{KeyAction, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::Theme;
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{ListEvent, MenuEvent, PopupMenu, Row};
use crate::zen::import::{self, Sources};
use crate::zen::{RESTART, backup};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Import,
    Progress,
    Backup,
    Restore(PathBuf),
}
enum Done {
    Import(anyhow::Result<Vec<String>>),
    Backup(anyhow::Result<PathBuf>),
}

pub struct Setup {
    page: Page,
    store: Store,
    waker: Waker,
    sources: Sources,
    items: Vec<Item>,
    job: Option<Job<Done>>,
    /// Asks before a restore, which replaces the current setup.
    confirm: Option<(PathBuf, PopupMenu)>,
    restart: bool,
}
impl Setup {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let mut this = Self {
            page: Page::new(t, screen, "Import, backup and restore", 0),
            sources: import::find(),
            store,
            waker,
            items: Vec::new(),
            job: None,
            confirm: None,
            restart: false,
        };
        this.rows(t);
        this
    }
    fn rows(&mut self, t: &Theme) {
        let (mut rows, mut items) = (Vec::new(), Vec::new());
        let mut add = |item: Item, row: Row| {
            items.push(item);
            rows.push(row);
        };
        let koreader = match (&self.sources.koreader, self.sources.zenos) {
            (Some(_), true) => Some("ZenOS and your plugins"),
            (Some(_), false) => Some("KOReader and your plugins"),
            _ => None,
        };
        let found = [self.sources.verso.as_ref().map(|_| "Verso"), koreader].into_iter().flatten().collect::<Vec<_>>();
        let found = if found.is_empty() { "Nothing to import found".into() } else { format!("Found {}", found.join(", ")) };
        let working = self.job.is_some();
        let import = Row::new("Import my current setup").sub(found).icon(Icon::FolderInput);
        add(Item::Import, if working { import.value("Working…") } else { import.chevron() });
        add(
            Item::Progress,
            Row::new("Import KOReader progress and highlights").sub("For the whole library").icon(Icon::Sync).chevron(),
        );
        add(Item::Backup, Row::new("Back up everything now").sub("Saved in zenverso-backups").icon(Icon::ClipboardPaste));
        for path in backup::list(&self.store).into_iter().take(3) {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            add(Item::Restore(path), Row::new(format!("Restore {name}")).icon(Icon::Refresh).chevron());
        }
        self.items = items;
        self.page.set(rows, t);
    }
    fn tapped(&mut self, i: usize, g: &Gesture, cx: &mut EventCx) -> Action {
        let Some(item) = self.items.get(i).cloned() else { return Action::None };
        match &item {
            Item::Import if self.job.is_none() => {
                if self.sources == Sources::default() {
                    cx.toast("No Verso or ZenOS setup found on this device", None);
                    return Action::None;
                }
                let (store, sources) = (self.store.clone(), self.sources.clone());
                self.job = Some(Job::start(&self.waker, move || {
                    // The present setup can be put back from here.
                    let done = backup::save(&store, "before-import").and_then(|_| import::run(&store, &sources));
                    Done::Import(done)
                }));
                self.rows(cx.theme);
            }
            Item::Progress => return Action::OpenSettings(Some(crate::screens::settings::PageId::Library)),
            Item::Backup if self.job.is_none() => {
                let store = self.store.clone();
                let name = format!("backup-{}", crate::stats::Day::today().map_or_else(|| "undated".into(), |d| d.to_string()));
                self.job = Some(Job::start(&self.waker, move || Done::Backup(backup::save(&store, &name))));
                self.rows(cx.theme);
            }
            Item::Restore(path) => {
                let items = vec![
                    (Some(Icon::Refresh), "Restore and restart".to_owned()),
                    (Some(Icon::Close), "Cancel".to_owned()),
                ];
                self.confirm = Some((path.clone(), PopupMenu::open(items, g.pos(), self.page.body(), cx.theme)));
            }
            Item::Import | Item::Backup => {}
        }
        Action::None
    }
}
impl Screen for Setup {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if let Some((_, menu)) = &mut self.confirm {
            menu.draw(cx);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if let Some((path, menu)) = &mut self.confirm {
            let (path, event) = (path.clone(), menu.on_gesture(&g, cx.theme));
            if event.is_some() {
                self.confirm = None;
            }
            if matches!(event, Some(MenuEvent::Chosen(0))) {
                match backup::restore(&self.store, &path) {
                    Ok(()) => return Action::ExitWith(RESTART),
                    Err(e) => cx.toast(format!("Couldn't restore: {}", failed(&e)), None),
                }
            }
            return Action::None;
        }
        if self.page.top.on_gesture(&g) {
            return Action::Pop;
        }
        if let Some(ListEvent::Tapped(i)) = self.page.on_gesture(&g, cx) {
            return self.tapped(i, &g, cx);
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
        match done {
            Done::Import(Ok(what)) => {
                cx.toast(format!("Imported {}. Restarting…", what.join(", ")), Some(Icon::Check));
                self.restart = true;
            }
            Done::Backup(Ok(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                cx.toast(format!("Saved {name}"), Some(Icon::Check));
            }
            Done::Import(Err(e)) => cx.toast(format!("Couldn't import: {}", failed(&e)), None),
            Done::Backup(Err(e)) => cx.toast(format!("Couldn't back up: {}", failed(&e)), None),
        }
        self.rows(cx.theme);
        cx.redraw();
    }
    fn has_pending_work(&self) -> bool {
        self.restart
    }
    fn run_pending_work(&mut self, _cx: &mut EventCx) -> Action {
        self.restart = false;
        Action::ExitWith(RESTART)
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
}
