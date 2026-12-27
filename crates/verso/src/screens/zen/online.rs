//! Get books: one search over this device, Project Gutenberg and the Internet
//! Archive, with the reader's own OPDS catalogues listed under the results.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::library::Book;
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::{Catalog, Store};
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK2, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Keyboard, ListEvent, Row, TextField};
use crate::zen::sources::{self, Found, Source};
use std::path::PathBuf;

/// Books shown from this device before the online ones.
const LOCAL: usize = 6;

enum Item {
    Local(Box<Book>),
    Online(Found),
    Catalog(Catalog),
    Note,
}
enum Done {
    Found(Source, anyhow::Result<Vec<Found>>),
    Saved(anyhow::Result<PathBuf>),
}

/// None while a source is still being asked.
type Answer = Option<Result<Vec<Found>, String>>;

pub struct Online {
    page: Page,
    screen: Rect,
    field: TextField,
    keyboard: Keyboard,
    store: Store,
    waker: Waker,
    local: Vec<Book>,
    found: Vec<(Source, Answer)>,
    items: Vec<Item>,
    jobs: Vec<Job<Done>>,
}
impl Online {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let page = Page::new(t, screen, "Get books", t.target + t.mm(5.0));
        let strip = page.strip(t);
        let mut field = TextField::new("Title or author");
        field.place(Rect::new(strip.x, strip.y + t.mm(2.5), strip.w, t.target));
        field.focused = true;
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.set_submit("Search");
        keyboard.visible = true;
        keyboard.place(screen, t);
        let mut this = Self {
            page,
            screen,
            field,
            keyboard,
            store,
            waker,
            local: Vec::new(),
            found: Vec::new(),
            items: Vec::new(),
            jobs: Vec::new(),
        };
        this.rows(t);
        this
    }
    fn search(&mut self, cx: &mut EventCx) {
        let words = self.field.value().trim().to_owned();
        if words.is_empty() {
            return;
        }
        self.keyboard.visible = false;
        self.field.focused = false;
        let folded = crate::library::search::fold(&words);
        let matches = |b: &Book| {
            let text = crate::library::search::fold(&format!("{} {}", b.metadata.title, b.metadata.authors));
            folded.split_whitespace().all(|w| text.contains(w))
        };
        self.local = self.store.library().books.into_iter().filter(|b| b.available && matches(b)).take(LOCAL).collect();
        self.found = Source::ALL.map(|s| (s, None)).to_vec();
        self.jobs.clear();
        for source in Source::ALL {
            let (words, wifi) = (words.clone(), self.store.wifi());
            self.jobs.push(Job::start(&self.waker, move || {
                let hold = wifi.hold("book search");
                let _ = hold.wait_connected(std::time::Duration::from_secs(25));
                Done::Found(source, sources::search(source, &words))
            }));
        }
        self.page.list.page = 0;
        self.rows(cx.theme);
    }
    fn rows(&mut self, t: &Theme) {
        let (mut rows, mut items) = (Vec::new(), Vec::new());
        for book in &self.local {
            rows.push(Row::new(book.metadata.title.clone()).sub(book.metadata.authors.clone()).value("On this device"));
            items.push(Item::Local(Box::new(book.clone())));
        }
        for (source, state) in &self.found {
            let note = match state {
                None => "Searching…".to_owned(),
                Some(Err(e)) => format!("Not available: {e}"),
                Some(Ok(found)) if found.is_empty() => "Nothing found".to_owned(),
                Some(Ok(found)) => {
                    for f in found {
                        rows.push(Row::new(f.title.clone()).sub(format!("{} · {}", f.author, source.name())).icon(Icon::Globe));
                        items.push(Item::Online(f.clone()));
                    }
                    continue;
                }
            };
            rows.push(Row::new(source.name()).sub(note).dim());
            items.push(Item::Note);
        }
        for catalog in self.store.catalogs() {
            let name = if catalog.name.trim().is_empty() { catalog.url.clone() } else { catalog.name.clone() };
            rows.push(Row::new(name).sub("Your catalogue: open it to browse or search").icon(Icon::Library).chevron());
            items.push(Item::Catalog(catalog));
        }
        self.items = items;
        self.page.set(rows, t);
    }
}
impl Screen for Online {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        self.field.draw(cx);
        if self.items.is_empty() {
            let t = cx.theme;
            let b = self.page.body();
            let r = Rect::new(b.x + t.margin, b.y + t.mm(6.0), b.w - 2 * t.margin, t.mm(24.0));
            let text = "Searches this device, Project Gutenberg and the Internet Archive's free books. Add your own OPDS catalogues in Settings, Library.";
            cx.paragraph(text, t.body.gray(INK2), r, HAlign::Left);
        }
        if self.keyboard.visible {
            self.keyboard.draw(cx);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.page.top.on_gesture(&g) {
            return Action::Pop;
        }
        if self.field.on_gesture(&g) {
            self.keyboard.visible = true;
            self.field.focused = true;
            return Action::None;
        }
        if self.keyboard.visible {
            if let Some(input) = self.keyboard.on_gesture(&g, cx.theme) {
                self.on_text_input(&input, cx);
            }
            return Action::None;
        }
        let Some(ListEvent::Tapped(i)) = self.page.on_gesture(&g, cx) else { return Action::None };
        match self.items.get(i) {
            Some(Item::Local(book)) => Action::OpenBook(book.clone()),
            Some(Item::Online(found)) => {
                let (found, dir, wifi) = (found.clone(), sources::folder(&self.store), self.store.wifi());
                cx.toast(format!("Downloading {}…", found.title), None);
                self.jobs.push(Job::start(&self.waker, move || {
                    let _hold = wifi.hold("book download");
                    Done::Saved(sources::download(&found, &dir))
                }));
                Action::None
            }
            Some(Item::Catalog(catalog)) => Action::Push(Box::new(crate::screens::catalog::Catalog::new(
                cx.theme,
                self.screen,
                self.store.clone(),
                self.waker.clone(),
                catalog.clone(),
            ))),
            Some(Item::Note) | None => Action::None,
        }
    }
    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        if !self.keyboard.visible {
            return false;
        }
        if matches!(input, TextInput::Submit) {
            self.search(cx);
        } else {
            self.field.edit(input);
        }
        cx.redraw();
        true
    }
    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }
    fn on_background(&mut self, cx: &mut EventCx) {
        let mut done = Vec::new();
        self.jobs.retain(|job| match job.take() {
            Some(result) => {
                done.push(result);
                false
            }
            None => true,
        });
        for result in done {
            match result {
                Done::Found(source, found) => {
                    if let Some(slot) = self.found.iter_mut().find(|(s, _)| *s == source) {
                        slot.1 = Some(found.map_err(|e| failed(&e)));
                    }
                    self.rows(cx.theme);
                }
                Done::Saved(Ok(path)) => {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    cx.toast(format!("{name} is in your library"), Some(Icon::Check));
                }
                Done::Saved(Err(e)) => cx.toast(format!("Couldn't download: {}", failed(&e)), None),
            }
            cx.redraw();
        }
    }
    fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }
}
