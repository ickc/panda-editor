//! Panda's SSH key in the Apple Keychain (panda-keychain; DESIGN, "Git in
//! Panda", "Panda's own SSH"): the shipped application's first store,
//! one item synced by iCloud Keychain to the person's other devices. A
//! build not signed with the Keychain's entitlement (every build today,
//! signed ad hoc) finds nothing there and is refused the addition at once,
//! without a prompt (`errSecMissingEntitlement`, -34018; seen on the Mac,
//! 2026-12-07): that answer, and only that one, is
//! [`Refused::NotInThisBuild`], and the key is then kept in a file of
//! Panda's data folder (`panda_core::git::key::FirstOrFile`).
//! Every other answer is said in words.

use panda_core::git::key::{FirstStore, Refused, Seed};

/// The clause the key's place gives when the Keychain refused this build.
pub const NOT_SIGNED: &str = "this build of Panda is not signed for the Keychain";

/// The Keychain, as Panda's key's first store.
pub struct Keychain;

/// The Keychain's refusal `status`, as the first store's.
fn refused(op: &str, status: i32) -> Refused {
    // (the bench build says the Keychain's answer, for the launch check;
    // a status, never a key)
    #[cfg(feature = "bench")]
    eprintln!("bench: keychain {op} {status}");
    let _ = op;
    if status == panda_keychain::MISSING_ENTITLEMENT {
        Refused::NotInThisBuild(NOT_SIGNED.to_string())
    } else {
        Refused::Said(panda_keychain::words(status))
    }
}

impl FirstStore for Keychain {
    fn place(&self) -> String {
        "in iCloud Keychain".to_string()
    }

    fn load(&self) -> Result<Option<Seed>, Refused> {
        let r = panda_keychain::load().map_err(|s| refused("load", s));
        #[cfg(feature = "bench")]
        if let Ok(found) = &r {
            eprintln!(
                "bench: keychain load {}",
                if found.is_some() { "found" } else { "none" }
            );
        }
        r
    }

    fn add(&self, seed: &Seed) -> Result<Option<Seed>, Refused> {
        let r = panda_keychain::add(seed).map_err(|s| refused("add", s));
        #[cfg(feature = "bench")]
        if r.is_ok() {
            eprintln!("bench: keychain add kept");
        }
        r
    }
}
