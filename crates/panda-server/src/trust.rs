//! The gate of restricted mode (DESIGN.md, "Trusting a library"): whether
//! this library is trusted on this device, asked in one place by what runs
//! code (power mode today; a notebook's own scripts later). The decision
//! is `panda_core::trust`'s list in the data folder, read again each time
//! it is asked, so that a list changed or damaged since, or another folder
//! put at the library's path, is seen at once. What holds is also kept in
//! a `watch`, so that a running kernel's session ends when the library is
//! restricted again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use panda_core::protocol::{ErrorCode, Trust};
use panda_core::trust;
use tokio::sync::watch;

use crate::docs::Refusal;

/// What a restricted library's request that would run code is answered
/// with.
pub const RESTRICTED: &str = "This library is restricted on this device: Panda runs none of its \
     code. To run this notebook’s cells, trust the library (“Trust this library”, in Panda’s menu \
     or the command list), if you trust where its files came from.";

/// Why a file opened alone is never trusted.
pub const ALONE: &str = "A file opened alone is restricted, and cannot be trusted on its own: \
     open its folder (File > Open Folder…) and trust that library to run its code.";

/// Why a library the shell trusts cannot be restricted here.
pub const SHELL: &str = "This library was opened trusted (`panda serve --trusted`): it cannot be \
     restricted from here.";

/// What a running kernel's pages are told when the library is restricted
/// again.
pub const ENDED: &str = "This library was restricted: the connection to the kernel ended (the \
     kernel keeps running on its server). Trust the library again to connect.";

/// Where a library's trust comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// The data folder's list (`None`: no data folder could be used, and
    /// nothing can be trusted).
    List(Option<PathBuf>),
    /// The shell's word, not a file's (not the application's Drafts, which
    /// is a library as any other):
    /// `--trusted` at the person's own command line. Always trusted.
    Shell,
    /// A file opened alone: never trusted.
    Alone,
}

pub struct Gate {
    root: PathBuf,
    source: Source,
    /// Restricted for this run whatever the list says: the person
    /// restricted it and the list could not be written.
    held: AtomicBool,
    state: watch::Sender<bool>,
}

impl Gate {
    /// The gate of the library at `root`.
    pub fn new(root: &Path, source: Source) -> Gate {
        let gate = Gate {
            root: root.to_path_buf(),
            source,
            held: AtomicBool::new(false),
            state: watch::Sender::new(false),
        };
        gate.now();
        gate
    }

    /// What holds now (the list read again), why the list is not believed
    /// if it is not, and whether that changed since it was last asked.
    pub fn now(&self) -> (Trust, Option<String>, bool) {
        let (trusted, fixed, note) = match &self.source {
            Source::Shell => (true, SHELL.to_string(), None),
            Source::Alone => (false, ALONE.to_string(), None),
            Source::List(None) => (
                false,
                String::new(),
                Some(
                    "This library cannot be trusted: Panda’s data folder, where that is kept, \
                     cannot be used."
                        .to_string(),
                ),
            ),
            Source::List(Some(data)) => match trust::is_trusted(data, &self.root) {
                Ok(t) => (t && !self.held.load(Ordering::SeqCst), String::new(), None),
                Err(_) => (false, String::new(), trust::damaged(data)),
            },
        };
        let changed = self.state.send_if_modified(|s| {
            let changed = *s != trusted;
            *s = trusted;
            changed
        });
        (Trust { trusted, fixed }, note, changed)
    }

    /// The refusal of what would run code in a library that is not
    /// trusted, `note` being why the list is not believed, if it is not.
    pub fn refusal(&self, note: Option<String>) -> Refusal {
        let why = match &self.source {
            Source::Alone => ALONE.to_string(),
            _ => match note {
                Some(n) => format!("{RESTRICTED} {n}"),
                None => RESTRICTED.to_string(),
            },
        };
        (ErrorCode::Restricted, why)
    }

    /// The person's choice (`trust`): kept in the list. Restricting takes
    /// effect here even when the list cannot be written (said).
    pub fn set(&self, trusted: bool) -> Result<Trust, Refusal> {
        let data = match &self.source {
            Source::Shell if trusted => return Ok(self.now().0),
            Source::Shell => return Err((ErrorCode::Restricted, SHELL.to_string())),
            Source::Alone => return Err((ErrorCode::Restricted, ALONE.to_string())),
            Source::List(None) if !trusted => return Ok(self.now().0),
            Source::List(None) => {
                return Err((ErrorCode::Io, self.now().1.unwrap_or_default()));
            }
            Source::List(Some(d)) => d,
        };
        if !trusted {
            // (restricted for this run whatever the disk says, from now)
            self.held.store(true, Ordering::SeqCst);
            self.state.send_replace(false);
        }
        if let Err(e) = trust::set(data, &self.root, trusted) {
            if trusted {
                return Err((
                    ErrorCode::Io,
                    format!(
                        "Not trusted: the list of trusted libraries could not be written ({e})."
                    ),
                ));
            }
            return Err((
                ErrorCode::Io,
                format!(
                    "Restricted for now, but the list of trusted libraries could not be written \
                     ({e}): at the next start this library may be trusted again."
                ),
            ));
        }
        if trusted {
            self.held.store(false, Ordering::SeqCst);
        }
        Ok(self.now().0)
    }

    /// Follows whether the library is trusted (a kernel's session ends
    /// when it is not).
    pub fn watch(&self) -> watch::Receiver<bool> {
        self.state.subscribe()
    }
}
