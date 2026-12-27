//! The formats beside Verso's own: documents crengine lays out (MOBI, AZW,
//! DOCX, RTF, ODT, CHM, HTML, FB3) and ones only KOReader opens (CBR, DJVU,
//! XPS). MOBI's title, author, cover and encryption come from its header;
//! the rest are named by their files (`Title - Author`).
use super::Metadata;
use anyhow::{Context, Result, ensure};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// A MOBI's first record and record table are far under this.
const HEAD_LIMIT: u64 = 2 * 1024 * 1024;
const COVER: &str = "mobi:";

pub fn read(path: &Path) -> Result<Metadata> {
    let mut metadata = read_metadata(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = super::format::split_name(&name).0.replace('_', " ");
    if metadata.title.trim().is_empty() {
        let (title, author) = stem.split_once(" - ").unwrap_or((&stem, ""));
        metadata.title = title.trim().to_owned();
        if metadata.authors.is_empty() {
            metadata.authors = author.trim().to_owned();
        }
    }
    Ok(metadata)
}

/// [`read`] without the file's name.
pub fn read_metadata(path: &Path) -> Result<Metadata> {
    let mut metadata = Metadata { synopsis: Some(false), version: Metadata::VERSION, ..Metadata::default() };
    let size = std::fs::metadata(path)?.len();
    ensure!(size > 0, "the file is empty");
    // Characters, roughly: only spines and sorting by length read it.
    metadata.length = (size / 2).min(u64::from(u32::MAX)) as u32;
    if let Ok(mobi) = Mobi::open(path) {
        metadata.title = mobi.field(503).unwrap_or(mobi.name.clone());
        metadata.authors = mobi.field(100).unwrap_or_default();
        metadata.drm_protected = mobi.encrypted;
        metadata.cover = mobi.cover().map(|record| format!("{COVER}{record}"));
    }
    Ok(metadata)
}

/// The cover picture named by [`read_metadata`].
pub fn cover(path: &Path, cover: &str, limit: u64) -> Result<Vec<u8>> {
    let record: usize = cover.strip_prefix(COVER).context("not a MOBI cover")?.parse()?;
    let mobi = Mobi::open(path)?;
    let (from, to) = mobi.record(record).context("the cover's record is missing")?;
    ensure!(to - from <= limit, "the cover is too large");
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(to - from).read_to_end(&mut bytes)?;
    Ok(bytes)
}

struct Mobi {
    offsets: Vec<u64>,
    size: u64,
    name: String,
    encrypted: bool,
    first_image: u32,
    fields: Vec<(u32, Vec<u8>)>,
    utf8: bool,
}
fn be16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}
fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
impl Mobi {
    fn open(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        let mut head = Vec::new();
        file.take(HEAD_LIMIT).read_to_end(&mut head)?;
        Self::parse(&head, size).context("not a MOBI file")
    }
    fn parse(head: &[u8], size: u64) -> Option<Self> {
        if head.get(60..68)? != b"BOOKMOBI" {
            return None;
        }
        let count = be16(head, 76)? as usize;
        let offsets: Vec<u64> = (0..count).map(|i| be32(head, 78 + i * 8).map(u64::from)).collect::<Option<_>>()?;
        let start = *offsets.first()? as usize;
        let end = offsets.get(1).map_or(size as usize, |&o| o as usize).min(head.len());
        let zero = head.get(start..end)?;
        let encrypted = be16(zero, 12)? != 0;
        let length = be32(zero, 20)? as usize;
        let text = |bytes: &[u8], utf8: bool| {
            if utf8 {
                String::from_utf8_lossy(bytes).into_owned()
            } else {
                encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
            }
        };
        let utf8 = be32(zero, 28)? == 65001;
        let (name_at, name_len) = (be32(zero, 84)? as usize, be32(zero, 88)? as usize);
        let name = zero.get(name_at..name_at.checked_add(name_len)?).map(|b| text(b, utf8)).unwrap_or_default();
        let mut fields = Vec::new();
        let at = 16 + length;
        if be32(zero, 128).unwrap_or(0) & 0x40 != 0 && zero.get(at..at + 4) == Some(b"EXTH") {
            let mut p = at + 12;
            for _ in 0..be32(zero, at + 8)?.min(500) {
                let (kind, len) = (be32(zero, p)?, be32(zero, p + 4)? as usize);
                fields.push((kind, zero.get(p + 8..p.checked_add(len.max(8))?)?.to_vec()));
                p += len.max(8);
            }
        }
        Some(Self { offsets, size, name, encrypted, first_image: be32(zero, 108)?, fields, utf8 })
    }
    fn field(&self, kind: u32) -> Option<String> {
        let parts: Vec<String> = self
            .fields
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, b)| {
                let text = if self.utf8 { String::from_utf8_lossy(b) } else { encoding_rs::WINDOWS_1252.decode(b).0 };
                text.trim().to_owned()
            })
            .filter(|s| !s.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
    fn cover(&self) -> Option<u32> {
        let (_, bytes) = self.fields.iter().find(|(k, _)| *k == 201)?;
        let offset = be32(bytes, 0).filter(|&o| o != u32::MAX)?;
        self.first_image.checked_add(offset).filter(|&r| (r as usize) < self.offsets.len())
    }
    fn record(&self, i: usize) -> Option<(u64, u64)> {
        let from = *self.offsets.get(i)?;
        let to = self.offsets.get(i + 1).copied().unwrap_or(self.size);
        (from < to && to <= self.size).then_some((from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A MOBI with a title, author and one picture record.
    fn mobi(encrypted: bool) -> Vec<u8> {
        let mut zero = vec![0u8; 16 + 232];
        zero[13] = u8::from(encrypted);
        zero[16..20].copy_from_slice(b"MOBI");
        zero[20..24].copy_from_slice(&232u32.to_be_bytes());
        zero[28..32].copy_from_slice(&65001u32.to_be_bytes());
        zero[108..112].copy_from_slice(&1u32.to_be_bytes());
        zero[128..132].copy_from_slice(&0x40u32.to_be_bytes());
        let mut exth = b"EXTH\0\0\0\0\0\0\0\x03".to_vec();
        for (kind, data) in [(503u32, &b"Emma"[..]), (100, b"Jane Austen"), (201, &[0, 0, 0, 0])] {
            exth.extend(kind.to_be_bytes());
            exth.extend((data.len() as u32 + 8).to_be_bytes());
            exth.extend(data);
        }
        zero.extend(exth);
        let mut file = vec![0u8; 78 + 16];
        file[60..68].copy_from_slice(b"BOOKMOBI");
        file[77] = 2;
        let first = file.len() as u32;
        file[78..82].copy_from_slice(&first.to_be_bytes());
        file[86..90].copy_from_slice(&(first + zero.len() as u32).to_be_bytes());
        file.extend(zero);
        file.extend(b"picture");
        file
    }

    #[test]
    fn reads_a_mobi_header_and_cover() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.mobi");
        std::fs::write(&path, mobi(false)).unwrap();
        let m = read(&path).unwrap();
        assert_eq!((m.title.as_str(), m.authors.as_str(), m.drm_protected), ("Emma", "Jane Austen", false));
        assert_eq!(cover(&path, m.cover.as_deref().unwrap(), 100).unwrap(), b"picture");
        std::fs::write(&path, mobi(true)).unwrap();
        assert!(read(&path).unwrap().drm_protected);
    }
    #[test]
    fn names_the_rest_by_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("The_Trial - Franz Kafka.docx");
        std::fs::write(&path, b"PK").unwrap();
        let m = read(&path).unwrap();
        assert_eq!((m.title.as_str(), m.authors.as_str()), ("The Trial", "Franz Kafka"));
    }
}
