//! A document being edited: its text, its version and the updates since it
//! was loaded (CodeMirror's collaboration scheme, DESIGN.md protocol 0),
//! and what its file must hold (integrity rules 1 and 4).

use ropey::Rope;

use crate::changes::ChangeError;
use crate::encoding::{self, Endings, Format, NotUtf8};
use crate::merge;
use crate::protocol::{LineEnding, Update};

#[derive(Clone, Debug)]
pub struct Document {
    /// With `\n` only.
    text: Rope,
    format: Format,
    /// A file of mixed line endings, as read: it is what the file holds
    /// until the first edit (rule 4). `None` otherwise: a file with one
    /// ending is written back from the text exactly (rule 1).
    original: Option<Vec<u8>>,
    /// The version `log` starts at: the updates before it were dropped
    /// (the log is bounded: [`Document::trim`]), or the document was
    /// resumed from the journal at that version.
    first: u64,
    /// The updates since `first`; the version is `first + log.len()`.
    log: Vec<Update>,
    /// The version on disk.
    saved: u64,
    /// Set by the first edit of a mixed file, until the save that writes
    /// it with one ending reports it.
    normalized: Option<LineEnding>,
}

/// Why a journal could not be replayed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResumeError {
    /// The updates do not reach the base.
    Gap,
    /// The base is not UTF-8.
    NotUtf8,
    /// An update does not fit the text it follows.
    Changes(ChangeError),
}

/// What a version's file holds, made while the document is locked and
/// written after.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub version: u64,
    pub bytes: Vec<u8>,
    /// For `saved`'s `endings`.
    pub normalized: Option<LineEnding>,
}

impl Document {
    pub fn load(bytes: &[u8]) -> Result<Document, NotUtf8> {
        Document::at(bytes, 0)
    }

    /// A file's bytes as the document at `version`, saved.
    pub fn at(bytes: &[u8], version: u64) -> Result<Document, NotUtf8> {
        let (text, format) = encoding::decode(bytes)?;
        let original = matches!(format.endings, Endings::Mixed { .. }).then(|| bytes.to_vec());
        Ok(Document {
            text: Rope::from_str(&text),
            format,
            original,
            first: version,
            log: Vec::new(),
            saved: version,
            normalized: None,
        })
    }

    /// The document a journal describes: `bytes` at version `base`, with
    /// `updates` (from version `first`, at most `base`) applied after
    /// `base`, and those before `base` kept for `pull`. Saved at `base`.
    pub fn resume(
        bytes: &[u8],
        base: u64,
        first: u64,
        updates: Vec<Update>,
    ) -> Result<Document, ResumeError> {
        let before = usize::try_from(base.checked_sub(first).ok_or(ResumeError::Gap)?)
            .map_err(|_| ResumeError::Gap)?;
        if before > updates.len() {
            return Err(ResumeError::Gap);
        }
        let mut d = Document::at(bytes, base).map_err(|_| ResumeError::NotUtf8)?;
        let mut updates = updates;
        let after = updates.split_off(before);
        let text = d.prepare(base, &after).map_err(ResumeError::Changes)?;
        if let Some(text) = text {
            d.apply(text, after);
        }
        updates.append(&mut d.log);
        d.log = updates;
        d.first = first;
        Ok(d)
    }

    pub fn version(&self) -> u64 {
        self.first + self.log.len() as u64
    }

    /// The oldest version `pull` can start from.
    pub fn first(&self) -> u64 {
        self.first
    }

    pub fn text(&self) -> String {
        self.text.to_string()
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// Applies a client's updates made against `version`. `Ok(false)` when
    /// `version` is not the document's (the client must pull first) and
    /// nothing is applied; an error when a change does not fit, and then
    /// nothing is applied either.
    pub fn push(&mut self, version: u64, updates: Vec<Update>) -> Result<bool, ChangeError> {
        match self.prepare(version, &updates)? {
            Some(text) => {
                self.apply(text, updates);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// The text after `updates`, without changing the document: `None`
    /// when `version` is not the document's, an error when a change does
    /// not fit. (The server writes the updates to its journal between this
    /// and [`Document::apply`]: integrity rule 3.)
    pub fn prepare(&self, version: u64, updates: &[Update]) -> Result<Option<Rope>, ChangeError> {
        if version != self.version() {
            return Ok(None);
        }
        // a rope clones in constant time: the updates are tried on a copy,
        // so that a bad one leaves the document as it was
        let mut text = self.text.clone();
        for u in updates {
            u.changes.apply(&mut text)?;
        }
        Ok(Some(text))
    }

    /// Takes the text [`Document::prepare`] made from these updates.
    pub fn apply(&mut self, text: Rope, updates: Vec<Update>) {
        self.text = text;
        if !updates.is_empty()
            && let Endings::Mixed { most } = self.format.endings
        {
            self.format.endings = Endings::Uniform(most);
            self.original = None;
            self.normalized = Some(most);
        }
        self.log.extend(updates);
    }

    /// The update that turns the text into `text` (with `\n` only), from
    /// `client`, or `None` if it is the text already.
    pub fn update_to(&self, text: &str, client: &str) -> Option<Update> {
        let now = self.text();
        (now != text).then(|| Update {
            client: client.to_string(),
            changes: merge::changes(&now, text),
        })
    }

    /// Takes the format of `bytes`, a file whose text is the document's
    /// (after [`Document::update_to`] brought it there): its line endings,
    /// byte order mark, and, for mixed endings, the bytes themselves, so
    /// that the next snapshot is `bytes` exactly.
    ///
    /// When the text is not the file's (a merge took more than the file),
    /// only the byte order mark and the line ending are taken, and a file
    /// of mixed endings is written with its most frequent one.
    pub fn adopt(&mut self, bytes: &[u8]) -> Result<(), NotUtf8> {
        let (text, format) = encoding::decode(bytes)?;
        self.format = format;
        self.original = None;
        self.normalized = None;
        if let Endings::Mixed { most } = format.endings {
            if self.text == text.as_str() {
                self.original = Some(bytes.to_vec());
            } else {
                self.format.endings = Endings::Uniform(most);
                self.normalized = Some(most);
            }
        }
        Ok(())
    }

    /// The updates after `version`, or `None` if the document has not
    /// reached it or no longer has them.
    pub fn updates_since(&self, version: u64) -> Option<&[Update]> {
        let from = usize::try_from(version.checked_sub(self.first)?).ok()?;
        self.log.get(from..)
    }

    /// Bounds the log: when it holds more than `2 * keep` updates, the
    /// oldest go, down to `keep`, but never one after the saved version
    /// (the journal replays from there). Returns the new first version if
    /// it changed.
    pub fn trim(&mut self, keep: usize) -> Option<u64> {
        if self.log.len() <= 2 * keep {
            return None;
        }
        let saved = usize::try_from(self.saved - self.first).unwrap_or(usize::MAX);
        let drop = (self.log.len() - keep).min(saved);
        if drop == 0 {
            return None;
        }
        self.log.drain(..drop);
        self.first += drop as u64;
        Some(self.first)
    }

    /// Whether the current version is not yet on disk.
    pub fn unsaved(&self) -> bool {
        self.version() != self.saved
    }

    /// The current version's file.
    pub fn snapshot(&self) -> Snapshot {
        let bytes = match (&self.original, self.format.endings) {
            (Some(original), _) => original.clone(),
            (None, Endings::Uniform(e) | Endings::Mixed { most: e }) => {
                encoding::encode(&self.text.to_string(), self.format.bom, e)
            }
        };
        Snapshot {
            version: self.version(),
            bytes,
            normalized: self.normalized,
        }
    }

    /// Records that a snapshot is on disk.
    pub fn saved(&mut self, snapshot: &Snapshot) {
        self.saved = self.saved.max(snapshot.version);
        if snapshot.normalized.is_some() {
            self.normalized = None;
        }
    }

    pub fn saved_version(&self) -> u64 {
        self.saved
    }

    /// Records that the file holds the current version (the document
    /// followed the disk).
    pub fn mark_saved(&mut self) {
        self.saved = self.version();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::ChangeSet;

    fn update(json: &str) -> Update {
        Update {
            client: "t".into(),
            changes: serde_json::from_str::<ChangeSet>(json).unwrap(),
        }
    }

    #[test]
    fn versions_and_pull() {
        let mut d = Document::load(b"ab").unwrap();
        assert_eq!(d.push(0, vec![update(r#"[1,[0,"x"],1]"#)]), Ok(true));
        assert_eq!(d.push(0, vec![update(r#"[3]"#)]), Ok(false));
        assert_eq!(d.text(), "axb");
        assert_eq!(d.version(), 1);
        assert_eq!(d.updates_since(0).unwrap().len(), 1);
        assert_eq!(d.updates_since(1).unwrap().len(), 0);
        assert!(d.updates_since(2).is_none());
        // a bad update among good ones: none is applied
        let r = d.push(1, vec![update(r#"[3,[0,"y"]]"#), update("[1]")]);
        assert!(r.is_err());
        assert_eq!((d.text().as_str(), d.version()), ("axb", 1));
    }

    #[test]
    fn mixed_file_kept_until_edited() {
        let bytes = b"a\r\nb\nc\n";
        let mut d = Document::load(bytes).unwrap();
        assert_eq!(d.snapshot().bytes, bytes);
        assert_eq!(d.snapshot().normalized, None);
        d.push(0, vec![update(r#"[6,[0,"d"]]"#)]).unwrap();
        let s = d.snapshot();
        assert_eq!(s.bytes, b"a\nb\nc\nd");
        assert_eq!(s.normalized, Some(LineEnding::Lf));
        d.saved(&s);
        assert!(!d.unsaved());
        assert_eq!(d.snapshot().normalized, None);
    }

    #[test]
    fn resumed_at_a_version_and_trimmed() {
        let mut d = Document::at(b"", 10).unwrap();
        assert_eq!(d.version(), 10);
        assert!(d.updates_since(9).is_none());
        for i in 0..9 {
            let v = d.version();
            assert_eq!(
                d.push(v, vec![update(&format!("[{i},[0,\"x\"]]"))]),
                Ok(true)
            );
        }
        assert_eq!(d.updates_since(10).unwrap().len(), 9);
        // nothing is saved after 10: nothing can go
        assert_eq!(d.trim(2), None);
        d.mark_saved();
        assert_eq!(d.trim(2), Some(17));
        assert_eq!(d.updates_since(17).unwrap().len(), 2);
        assert!(d.updates_since(16).is_none());
        assert_eq!(d.text(), "xxxxxxxxx");
    }

    #[test]
    fn resumed_from_a_journal() {
        let ups = vec![
            update(r#"[[0,"a"]]"#),
            update(r#"[1,[0,"b"]]"#),
            update(r#"[2,[0,"c"]]"#),
        ];
        // the journal's base is "ab" at version 7; its updates start at 5
        let d = Document::resume(b"ab", 7, 5, ups.clone()).unwrap();
        assert_eq!((d.text().as_str(), d.version(), d.first()), ("abc", 8, 5));
        assert!(d.unsaved());
        assert_eq!(d.updates_since(5).unwrap().len(), 3);
        // nothing after the base
        let d = Document::resume(b"abc", 8, 5, ups.clone()).unwrap();
        assert_eq!((d.text().as_str(), d.version()), ("abc", 8));
        assert!(!d.unsaved());
        assert_eq!(
            Document::resume(b"ab", 4, 5, ups.clone()).unwrap_err(),
            ResumeError::Gap
        );
        assert_eq!(
            Document::resume(b"ab", 9, 5, ups.clone()).unwrap_err(),
            ResumeError::Gap
        );
        assert!(matches!(
            Document::resume(b"abcdef", 7, 5, ups).unwrap_err(),
            ResumeError::Changes(_)
        ));
    }

    #[test]
    fn following_a_file() {
        let mut d = Document::load(b"a\nb\n").unwrap();
        let disk = b"a\r\nB\r\n";
        let u = d.update_to("a\nB\n", "disk").unwrap();
        assert_eq!(u.client, "disk");
        assert_eq!(d.push(0, vec![u]), Ok(true));
        d.adopt(disk).unwrap();
        assert_eq!(d.snapshot().bytes, disk);
        assert!(d.update_to("a\nB\n", "disk").is_none());
        // mixed endings are kept as they are
        let mixed = b"a\nB\r\n";
        d.adopt(mixed).unwrap();
        assert_eq!(d.snapshot().bytes, mixed);
    }
}
