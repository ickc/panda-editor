//! Panda's core: plain, synchronous Rust that owns every rule about files
//! and text (DESIGN.md, "Architecture" and "Integrity rules"). A carrier
//! (today `panda-server`) moves the protocol's messages; this crate decides
//! what they do to a document and to the disk.

#![forbid(unsafe_code)]

pub mod allowed;
pub mod changes;
pub mod coordinated;
pub mod csv;
pub mod document;
pub mod encoding;
pub mod files;
pub mod format;
pub mod git;
pub mod git_export;
pub mod history;
pub mod images;
pub mod includes;
pub mod keymap;
pub mod kind;
pub mod library;
pub mod links;
pub mod memory;
pub mod merge;
pub mod names;
pub mod notebook;
pub mod outline;
pub mod paths;
pub mod private;
pub mod processes;
pub mod protocol;
pub mod render;
pub mod save;
pub mod search;
pub mod settings;
pub mod shown;
pub mod site;
pub mod style;
pub mod table;
pub mod trust;
pub mod user;

pub use changes::{ChangeError, ChangeSet};
pub use document::{Document, ResumeError};
pub use kind::{Kind, kind_of};
pub use library::{Library, PathError};
pub use protocol::{
    Answer, ErrorCode, FileEntry, LineEnding, Message, PROTOCOL, Removal, Request, Update,
    VersionInfo,
};

#[cfg(test)]
mod test_system;
