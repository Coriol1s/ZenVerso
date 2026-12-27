//! Which formats the Library shows. Formats a reader tells apart are one
//! kind: Word files are one, whatever they end in.
use crate::library::LibraryIndex;
use std::path::Path;

/// Each kind's key in `zen.json`, name, and file endings.
pub const KINDS: [(&str, &str, &[&str]); 12] = [
    ("epub", "EPUB", &["epub"]),
    ("pdf", "PDF", &["pdf"]),
    ("fb2", "FB2", &["fb2", "fbz", "fb2.zip", "fb3"]),
    ("comic", "Comics (CBZ, CBR…)", &["cbz", "cbt", "cbr", "cb7"]),
    ("mobi", "Kindle (MOBI, AZW, PRC)", &["mobi", "azw", "prc"]),
    ("word", "Word and text documents (DOCX, DOC, RTF, ODT)", &["docx", "doc", "rtf", "odt"]),
    ("text", "Plain text (TXT)", &["txt"]),
    ("markdown", "Markdown", &["md", "markdown"]),
    ("html", "Web pages (HTML)", &["html", "htm"]),
    ("chm", "CHM", &["chm"]),
    ("djvu", "DJVU", &["djvu", "djv"]),
    ("xps", "XPS", &["xps"]),
];

/// The kind of the book at `path`.
pub fn kind(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    let ends = |e: &&str| name.strip_suffix(*e).is_some_and(|rest| rest.ends_with('.'));
    KINDS.iter().find(|(_, _, ext)| ext.iter().any(ends)).map(|(key, ..)| *key)
}

/// The kinds on this device, most books first: position in `KINDS`, count.
pub fn present(index: &LibraryIndex) -> Vec<(usize, usize)> {
    let mut counts = [0; KINDS.len()];
    for key in index.books.iter().filter(|b| b.available).filter_map(|b| kind(&b.path)) {
        counts[KINDS.iter().position(|(k, ..)| *k == key).expect("a kind")] += 1;
    }
    let mut present: Vec<_> = counts.into_iter().enumerate().filter(|(_, n)| *n > 0).collect();
    present.sort_by_key(|(i, n)| (std::cmp::Reverse(*n), *i));
    present
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_ending_has_its_kind() {
        let kind = |n: &str| super::kind(n.as_ref());
        assert_eq!((kind("a.EPUB"), kind("b.fb2.zip"), kind("c.DOC")), (Some("epub"), Some("fb2"), Some("word")));
        assert_eq!((kind("epub"), kind("x.zip")), (None, None));
    }
}
