//! A library's plugins (DESIGN, "Plugins"): conda packages with a pandoc
//! filter in them, named by a pixi environment of the library's own, in
//! `.panda/pixi.toml` and `.panda/pixi.lock`.
//!
//! - [`manifest`]: what the library asks for, in pixi's format.
//! - [`lock`]: which packages that is, resolved by pixi's own solver.
//! - [`store`]: the packages, once a device, each under its digest.
//! - [`package`]: the filters in one.
//!
//! Nothing here reaches the network, starts a program or runs what is in a
//! package. Everything read is a stranger's: a library's files, a
//! channel's index, a package.

pub mod lock;
pub mod manifest;
pub mod package;
pub mod store;

/// The one platform of the environment, conda's name for WebAssembly
/// outside a browser: nothing but `noarch` packages can be chosen for it,
/// so what is locked is the same on every device, and a filter that needs
/// Python or a program cannot be chosen at all.
pub const PLATFORM: &str = "wasi-wasm32";

/// The channel a new environment has.
pub const CHANNEL: &str = "https://prefix.dev/pandoc-forge";

/// The package that stands for a version of pandoc's document: all of
/// pandoc-forge's name the ones they can work with.
pub const API: &str = "pandoc-api";
