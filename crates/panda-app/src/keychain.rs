//! Panda's SSH key in the Apple Keychain (panda-keychain; DESIGN, "Git in
//! Panda", "Panda's own SSH"): the shipped application's store, one
//! item synced by iCloud Keychain to the person's other devices. The
//! bench's build, signed ad hoc, has no Keychain of its own (the Keychain
//! refuses it, `errSecMissingEntitlement`, without a prompt) and keeps its
//! key in a file of Panda's data folder instead (main.rs).

use panda_core::git::key::{KeyStore, Seed};

/// The Keychain, as Panda's key's store.
#[cfg_attr(feature = "bench", allow(dead_code))]
pub struct Keychain;

impl KeyStore for Keychain {
    fn place(&self) -> String {
        "in iCloud Keychain".to_string()
    }

    fn load(&self) -> Result<Option<Seed>, String> {
        panda_keychain::load().map_err(panda_keychain::words)
    }

    fn add(&self, seed: &Seed) -> Result<Option<Seed>, String> {
        panda_keychain::add(seed).map_err(panda_keychain::words)
    }
}
