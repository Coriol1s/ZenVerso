//! Edit details: a book's title, author, series and genres, typed or taken
//! from Open Library and Google Books. The book's file stays as it is.
use super::{Job, Page, failed};
use crate::geom::Rect;
use crate::gfx::Icon;
use crate::library::Book;
use crate::platform::{KeyAction, TextInput, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::Theme;
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{Keyboard, ListEvent, Row, TextField};
use crate::zen::details::{self, Edit};
use std::path::PathBuf;

const FIELDS: [&str; 5] = ["Title", "Author", "Series", "Number in the series", "Genres"];
fn field(edit: &mut Edit, i: usize) -> &mut String {
    match i {
        0 => &mut edit.title,
        1 => &mut edit.authors,
        2 => &mut edit.series,
        3 => &mut edit.series_index,
        _ => &mut edit.genres,
    }
}

pub struct EditDetails {
    page: Page,
    screen: Rect,
    store: Store,
    waker: Waker,
    path: PathBuf,
    edit: Edit,
    typing: Option<usize>,
    input: TextField,
    keyboard: Keyboard,
    job: Option<Job<anyhow::Result<Vec<Edit>>>>,
    found: Option<Vec<Edit>>,
}
impl EditDetails {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker, book: &Book) -> Self {
        let mut keyboard = Keyboard::new(&store.settings().keyboard_layouts);
        keyboard.set_submit("Done");
        keyboard.place(screen, t);
        let mut this = Self {
            page: Page::new(t, screen, "", 0),
            screen,
            store,
            waker,
            path: book.path.clone(),
            edit: Edit::of(&book.metadata),
            typing: None,
            input: TextField::new(""),
            keyboard,
            job: None,
            found: None,
        };
        this.rows(t);
        this
    }
    fn rows(&mut self, t: &Theme) {
        let title = match (self.typing, &self.found) {
            (Some(i), _) => FIELDS[i],
            (_, Some(_)) => "Which one is it?",
            _ => "Edit details",
        };
        let reserved = if self.typing.is_some() { t.target + t.mm(5.0) } else { 0 };
        self.page = Page::new(t, self.screen, title, reserved);
        let strip = self.page.strip(t);
        self.input.place(Rect::new(strip.x, strip.y + t.mm(2.5), strip.w, t.target));
        self.keyboard.visible = self.typing.is_some();
        let mut rows = Vec::new();
        if let Some(found) = &self.found {
            rows.extend(found.iter().map(|e| {
                let series = if e.series.is_empty() { String::new() } else { format!(" · {} {}", e.series, e.series_index) };
                Row::new(e.title.clone()).sub(format!("{}{series}", e.authors))
            }));
        } else if self.typing.is_none() {
            for (i, name) in FIELDS.iter().enumerate() {
                let value = field(&mut self.edit, i).clone();
                rows.push(Row::new(*name).sub(if value.is_empty() { "Not set".into() } else { value }).chevron());
            }
            let row = Row::new("Look it up online").sub("Open Library and Google Books").icon(Icon::Globe);
            rows.push(if self.job.is_some() { row.value("Looking…").dim() } else { row.chevron() });
            rows.push(Row::new("Save").sub("Your book's file isn't changed").icon(Icon::Check));
        }
        self.page.set(rows, t);
    }
}
impl Screen for EditDetails {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if self.typing.is_some() {
            self.input.draw(cx);
            self.keyboard.draw(cx);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.page.top.on_gesture(&g) {
            if self.typing.take().is_none() && self.found.take().is_none() {
                return Action::Pop;
            }
            self.rows(cx.theme);
            return Action::None;
        }
        if self.typing.is_some() {
            if let Some(input) = self.keyboard.on_gesture(&g, cx.theme) {
                self.on_text_input(&input, cx);
            }
            return Action::None;
        }
        let Some(ListEvent::Tapped(i)) = self.page.on_gesture(&g, cx) else { return Action::None };
        if let Some(found) = self.found.take() {
            if let Some(e) = found.get(i) {
                for k in 0..FIELDS.len() {
                    let value = field(&mut e.clone(), k).clone();
                    if !value.is_empty() {
                        *field(&mut self.edit, k) = value;
                    }
                }
            }
        } else if i < FIELDS.len() {
            self.typing = Some(i);
            self.input = TextField::new(FIELDS[i]);
            self.input.focused = true;
            self.input.edit(&TextInput::Insert(field(&mut self.edit, i).clone()));
        } else if i == FIELDS.len() && self.job.is_none() {
            let words = format!("{} {}", self.edit.title, self.edit.authors);
            let (wifi, store) = (self.store.wifi(), self.store.clone());
            self.job = Some(Job::start(&self.waker, move || {
                let hold = wifi.hold("book details");
                let _ = hold.wait_connected(std::time::Duration::from_secs(25));
                details::look_up(&store, &words)
            }));
        } else if i > FIELDS.len() {
            details::save(&self.store, &self.path, self.edit.clone());
            return Action::Pop;
        }
        self.rows(cx.theme);
        Action::None
    }
    fn on_text_input(&mut self, input: &TextInput, cx: &mut EventCx) -> bool {
        let Some(i) = self.typing else { return false };
        cx.redraw();
        if matches!(input, TextInput::Submit) {
            *field(&mut self.edit, i) = self.input.value().trim().to_owned();
            self.typing = None;
            self.rows(cx.theme);
        } else {
            self.input.edit(input);
        }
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
            Ok(found) if found.is_empty() => cx.toast("Nothing found for this title and author", None),
            Ok(found) => (self.found, self.typing) = (Some(found), None),
            Err(e) => cx.toast(format!("Couldn't look it up: {}", failed(&e)), None),
        }
        self.rows(cx.theme);
        cx.redraw();
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
}
