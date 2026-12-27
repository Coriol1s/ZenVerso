//! Every book's highlights in one list, newest first. A tap opens the book.
use super::{Job, Page};
use crate::annotations::{Collection, manifest_ids};
use crate::geom::Rect;
use crate::gfx::{HAlign, Icon};
use crate::library::Book;
use crate::platform::{KeyAction, Waker};
use crate::screens::{Action, EventCx, Screen};
use crate::store::Store;
use crate::ui::gesture::Gesture;
use crate::ui::theme::{INK2, Theme};
use crate::ui::widget::DrawCx;
use crate::ui::widgets::{ListEvent, Row};

#[derive(Clone, Debug)]
pub struct Highlight {
    pub text: String,
    pub note: Option<String>,
    pub created: String,
    /// None when its book is no longer in the library.
    pub book: Option<Book>,
}

/// Reads them all; off the UI thread, as each is its own small file.
pub fn all(store: &Store) -> Vec<Highlight> {
    let ids = manifest_ids(store).unwrap_or_default();
    if ids.is_empty() {
        return Vec::new();
    }
    let index = store.library();
    let mut found: Vec<Highlight> = ids
        .iter()
        .filter_map(|id| Some((id, Collection::load(store, id).inspect_err(|e| log::warn!("highlights: {e:#}")).ok()?)))
        .flat_map(|(id, collection)| {
            let book = index.books.iter().find(|b| b.annotation_id == *id || b.id == *id).cloned();
            let texts = collection.records.into_iter().filter(|a| a.kind == Default::default());
            texts.map(move |a| Highlight { text: a.quotation, note: a.note, created: a.created, book: book.clone() })
        })
        .filter(|h| !h.text.trim().is_empty())
        .collect();
    found.sort_by(|a, b| b.created.cmp(&a.created));
    found
}

pub struct Highlights {
    page: Page,
    found: Vec<Highlight>,
    job: Option<Job<Vec<Highlight>>>,
}
impl Highlights {
    pub fn new(t: &Theme, screen: Rect, store: Store, waker: Waker) -> Self {
        let job = Some(Job::start(&waker, move || all(&store)));
        Self { page: Page::new(t, screen, "Highlights", 0), found: Vec::new(), job }
    }
}
impl Screen for Highlights {
    fn draw(&mut self, cx: &mut DrawCx) {
        self.page.draw(cx);
        if self.found.is_empty() {
            let text = if self.job.is_some() { "Loading…" } else { "Highlights you make in any book show up here." };
            let b = self.page.body();
            let r = Rect { y: b.y + b.h / 3, h: b.h / 4, ..b }.inset_xy(cx.theme.margin, 0);
            cx.paragraph(text, cx.theme.body.gray(INK2), r, HAlign::Center);
        }
    }
    fn on_gesture(&mut self, g: Gesture, cx: &mut EventCx) -> Action {
        if !matches!(g, Gesture::Move(_)) {
            cx.redraw();
        }
        if self.page.top.on_gesture(&g) {
            return Action::Pop;
        }
        if let Some(ListEvent::Tapped(i)) = self.page.on_gesture(&g, cx) {
            match self.found.get(i).and_then(|h| h.book.clone()).filter(|b| b.available) {
                Some(book) => return Action::OpenBook(Box::new(book)),
                None => cx.toast("This book is no longer on the device", None),
            }
        }
        Action::None
    }
    fn on_key(&mut self, key: KeyAction, cx: &mut EventCx) -> Action {
        self.page.on_key(key, cx);
        Action::None
    }
    fn on_background(&mut self, cx: &mut EventCx) {
        let Some(found) = self.job.as_ref().and_then(Job::take) else { return };
        self.job = None;
        let rows = found.iter().map(|h| {
            let title = h.book.as_ref().map_or("Removed book", |b| b.metadata.title.as_str());
            let sub = match &h.note {
                Some(note) => format!("{title} · {note}"),
                None => title.to_owned(),
            };
            let text = h.text.split_whitespace().collect::<Vec<_>>().join(" ");
            Row::new(text).sub(sub).icon(Icon::Highlighter)
        });
        self.page.set(rows.collect(), cx.theme);
        self.found = found;
        cx.redraw();
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
}
