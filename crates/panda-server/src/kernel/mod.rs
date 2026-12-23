//! Power mode (DESIGN, "Power mode: a Jupyter server"): a notebook's
//! cells run through a Jupyter server the person names, the core being
//! the client, and what comes back written into the notebook.
//!
//! `runs` (which cell each run writes into, followed through every change
//! of the notebook) is in every build. The network client is the
//! `jupyter` feature's (on by default): without it, the build has no
//! network client at all and answers the kernel requests with
//! [`RESTRICTED`]: the restricted build.

pub mod runs;

#[cfg(feature = "jupyter")]
pub mod client;
#[cfg(feature = "jupyter")]
pub mod outputs;
#[cfg(feature = "jupyter")]
pub mod session;

/// What a restricted build answers every kernel request with.
pub const RESTRICTED: &str = "This build of Panda cannot run code: it was built without power mode \
     (a Jupyter server’s client). Notebooks are edited and their outputs shown, never run.";

/// Whether this build can run code (`hello`'s `power`).
pub const POWER: bool = cfg!(feature = "jupyter");

/// A notebook's link to its kernel, kept with the document.
pub enum Link {
    /// A `kernel-connect` is under way: another is refused meanwhile.
    Connecting,
    /// Connected: the session's commands.
    #[cfg(feature = "jupyter")]
    Connected(session::Handle),
}
