//! A document being edited: its text, its version and the updates since it
//! was loaded (CodeMirror's collaboration scheme, DESIGN.md protocol 0),
//! and what its file must hold (integrity rules 1 and 4).

use ropey::Rope;

use crate::changes::ChangeError;
use crate::encoding::{self, Endings, Format, NotUtf8};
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
    /// Every update since loading; the version is its length.
    log: Vec<Update>,
    /// The version on disk.
    saved: u64,
    /// Set by the first edit of a mixed file, until the save that writes
    /// it with one ending reports it.
    normalized: Option<LineEnding>,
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
        let (text, format) = encoding::decode(bytes)?;
        let original = matches!(format.endings, Endings::Mixed { .. }).then(|| bytes.to_vec());
        Ok(Document {
            text: Rope::from_str(&text),
            format,
            original,
            log: Vec::new(),
            saved: 0,
            normalized: None,
        })
    }

    pub fn version(&self) -> u64 {
        self.log.len() as u64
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
        if version != self.version() {
            return Ok(false);
        }
        // a rope clones in constant time: the updates are tried on a copy,
        // so that a bad one leaves the document as it was
        let mut text = self.text.clone();
        for u in &updates {
            u.changes.apply(&mut text)?;
        }
        self.text = text;
        if !updates.is_empty()
            && let Endings::Mixed { most } = self.format.endings
        {
            self.format.endings = Endings::Uniform(most);
            self.original = None;
            self.normalized = Some(most);
        }
        self.log.extend(updates);
        Ok(true)
    }

    /// The updates after `version`, or `None` if the document has not
    /// reached it.
    pub fn updates_since(&self, version: u64) -> Option<&[Update]> {
        let from = usize::try_from(version).ok()?;
        self.log.get(from..)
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
}
