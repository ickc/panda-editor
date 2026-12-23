//! Panda's SSH key in the Apple Keychain (DESIGN, "Git in Panda",
//! decision 4 and "Panda's own SSH"): one item, a generic password
//! whose data is the 32 bytes of the Ed25519 key's seed, **synchronizable**
//! (iCloud Keychain carries it to the person's other devices), in the
//! **data protection keychain** (never macOS's older file keychain, whose
//! access lists raise the system's prompt), **readable after the first
//! unlock** since the device started (so that a sync can run with the
//! phone locked).
//!
//! The item is added, never updated: a key that is there already, made by
//! another first sync of this device or brought by iCloud from another, is
//! the one used ([`add`] answers it). No access group is named: the
//! Keychain then uses the first of the application's
//! `keychain-access-groups` entitlement, which is the signing's business
//! (the same group on the Mac's and the phone's builds; what is to be done
//! is in DESIGN).
//!
//! A build not signed with that entitlement (every Mac build today, signed
//! ad hoc) is refused by the Keychain at once (`errSecMissingEntitlement`,
//! -34018), without a prompt; the shipped application then keeps its key
//! in a file of Panda's data folder (panda-app's `keychain.rs`), and the
//! bench's build does not call this crate unless asked to.
//!
//! The crate's only `unsafe`: the Keychain's two calls and the constants
//! they take (`apple`). Elsewhere than on Apple's systems there is no
//! Keychain: [`load`] and [`add`] say so.

use zeroize::Zeroizing;

/// The seed of an Ed25519 key, wiped when dropped.
pub type Seed = Zeroizing<[u8; 32]>;

/// The item's service (`kSecAttrService`).
pub const SERVICE: &str = "dev.kolen.panda.ssh-key";

/// The item's account (`kSecAttrAccount`).
pub const ACCOUNT: &str = "ed25519";

/// The item's label (`kSecAttrLabel`).
pub const LABEL: &str = "Panda's SSH key";

/// `errSecItemNotFound`.
pub const NOT_FOUND: i32 = -25300;
/// `errSecDuplicateItem`.
pub const DUPLICATE: i32 = -25299;
/// `errSecMissingEntitlement`: the build is not signed for the Keychain.
pub const MISSING_ENTITLEMENT: i32 = -34018;
/// `errSecInteractionNotAllowed`: the device has not been unlocked since
/// it started.
pub const INTERACTION_NOT_ALLOWED: i32 = -25308;
/// `errSecNotAvailable`.
pub const NOT_AVAILABLE: i32 = -25291;
/// `errSecUserCanceled`.
pub const USER_CANCELED: i32 = -128;
/// `errSecAuthFailed`.
pub const AUTH_FAILED: i32 = -25293;
/// Not the Keychain's: the item is there but is not a seed.
pub const NOT_A_SEED: i32 = 1;

/// The Keychain's answer `status`, in Panda's words for the person.
pub fn words(status: i32) -> String {
    match status {
        MISSING_ENTITLEMENT => "This build of Panda may not use the Keychain (it is not signed \
                                with the Keychain’s entitlement), so it has no key there."
            .to_string(),
        INTERACTION_NOT_ALLOWED => "The Keychain cannot be read until this device has been \
                                    unlocked once since it started: unlock it, then sync again."
            .to_string(),
        NOT_AVAILABLE => "This device has no Keychain Panda can use.".to_string(),
        USER_CANCELED | AUTH_FAILED => {
            "The Keychain did not give Panda its key: sync again to be asked again.".to_string()
        }
        NOT_A_SEED => "The Keychain’s item for Panda’s key is not a key Panda made, so Panda does \
                       not use it, and does not sync with its own SSH on this device."
            .to_string(),
        s => format!("The Keychain refused to give or keep Panda’s key (OSStatus {s})."),
    }
}

/// The seed of Panda's key, if the Keychain has it; else the Keychain's
/// status ([`words`]).
pub fn load() -> Result<Option<Seed>, i32> {
    #[cfg(target_vendor = "apple")]
    {
        apple::load()
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        Err(NOT_AVAILABLE)
    }
}

/// `seed` added as Panda's key unless one is there: `Ok(None)` when added,
/// `Ok(Some(theirs))` when one was there already (another first sync's, or
/// another device's brought by iCloud), which is then the key.
pub fn add(seed: &Seed) -> Result<Option<Seed>, i32> {
    #[cfg(target_vendor = "apple")]
    {
        match apple::add(seed) {
            Ok(()) => Ok(None),
            Err(DUPLICATE) => match apple::load()? {
                Some(theirs) => Ok(Some(theirs)),
                // (removed between the two calls: as if never there)
                None => apple::add(seed).map(|()| None),
            },
            Err(s) => Err(s),
        }
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = seed;
        Err(NOT_AVAILABLE)
    }
}

#[cfg(target_vendor = "apple")]
#[allow(unsafe_code)]
mod apple {
    use super::{ACCOUNT, LABEL, NOT_A_SEED, NOT_FOUND, SERVICE, Seed};
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::CFString;
    use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFTypeRef, kCFAllocatorNull};
    use core_foundation_sys::data::{CFDataCreateWithBytesNoCopy, CFDataGetTypeID, CFDataRef};
    use core_foundation_sys::string::CFStringRef;
    use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlock;
    use security_framework_sys::item::{
        kSecAttrAccount, kSecAttrLabel, kSecAttrService, kSecAttrSynchronizable, kSecClass,
        kSecClassGenericPassword, kSecReturnData, kSecUseDataProtectionKeychain, kSecValueData,
    };
    use security_framework_sys::keychain_item::{SecItemAdd, SecItemCopyMatching};

    // (not declared by security-framework-sys 2.17)
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecAttrAccessible: CFStringRef;
    }

    /// One of the Security framework's constant strings (static: never
    /// released).
    fn constant(s: CFStringRef) -> CFString {
        // SAFETY: the framework's constants are valid CFStrings for the
        // process's life; "get rule": retained here, not owned
        unsafe { CFString::wrap_under_get_rule(s) }
    }

    /// What names the item: the class, the service and the account, synced,
    /// in the data protection keychain.
    fn item() -> Vec<(CFString, CFType)> {
        // SAFETY: reading the framework's constant pointers
        unsafe {
            vec![
                (
                    constant(kSecClass),
                    constant(kSecClassGenericPassword).as_CFType(),
                ),
                (
                    constant(kSecAttrService),
                    CFString::new(SERVICE).as_CFType(),
                ),
                (
                    constant(kSecAttrAccount),
                    CFString::new(ACCOUNT).as_CFType(),
                ),
                (
                    constant(kSecAttrSynchronizable),
                    CFBoolean::true_value().as_CFType(),
                ),
                (
                    constant(kSecUseDataProtectionKeychain),
                    CFBoolean::true_value().as_CFType(),
                ),
            ]
        }
    }

    pub fn load() -> Result<Option<Seed>, i32> {
        let mut q = item();
        // SAFETY: reading a framework constant
        q.push((
            constant(unsafe { kSecReturnData }),
            CFBoolean::true_value().as_CFType(),
        ));
        let query = CFDictionary::from_CFType_pairs(&q);
        let mut out: CFTypeRef = std::ptr::null();
        // SAFETY: a valid dictionary; `out` receives an owned object or
        // stays null
        let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut out) };
        if status == NOT_FOUND {
            return Ok(None);
        }
        if status != 0 {
            return Err(status);
        }
        if out.is_null() {
            return Err(NOT_A_SEED);
        }
        // SAFETY: `out` is an object the call gave us to own
        if unsafe { CFGetTypeID(out) != CFDataGetTypeID() } {
            unsafe { CFRelease(out) };
            return Err(NOT_A_SEED);
        }
        // SAFETY: a CFData, owned ("create rule"): released when dropped
        let data = unsafe { CFData::wrap_under_create_rule(out as CFDataRef) };
        let bytes = data.bytes();
        if bytes.len() != 32 {
            return Err(NOT_A_SEED);
        }
        let mut seed = Seed::new([0; 32]);
        seed.copy_from_slice(bytes);
        Ok(Some(seed))
    }

    pub fn add(seed: &Seed) -> Result<(), i32> {
        // the seed handed to the Keychain without a copy of ours (the
        // Keychain's own copies are its business)
        // SAFETY: `seed` outlives `data`, which is dropped in this
        // function; kCFAllocatorNull: the bytes are not freed by CF
        let data = unsafe {
            let r = CFDataCreateWithBytesNoCopy(
                std::ptr::null(),
                seed.as_ptr(),
                seed.len() as isize,
                kCFAllocatorNull,
            );
            if r.is_null() {
                return Err(super::NOT_AVAILABLE);
            }
            CFData::wrap_under_create_rule(r)
        };
        let mut q = item();
        // SAFETY: reading framework constants
        unsafe {
            q.push((
                constant(kSecAttrAccessible),
                constant(kSecAttrAccessibleAfterFirstUnlock).as_CFType(),
            ));
            q.push((constant(kSecAttrLabel), CFString::new(LABEL).as_CFType()));
            q.push((constant(kSecValueData), data.as_CFType()));
        }
        let attributes = CFDictionary::from_CFType_pairs(&q);
        // SAFETY: a valid dictionary; no result asked for
        let status = unsafe { SecItemAdd(attributes.as_concrete_TypeRef(), std::ptr::null_mut()) };
        drop(attributes);
        drop(data);
        if status == 0 { Ok(()) } else { Err(status) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every answer of the Keychain Panda expects has words of its own;
    /// none names a key's bytes (there are none to name).
    #[test]
    fn the_keychain_s_answers_are_said() {
        for (s, has) in [
            (MISSING_ENTITLEMENT, "not signed"),
            (INTERACTION_NOT_ALLOWED, "unlocked once"),
            (NOT_AVAILABLE, "no Keychain"),
            (USER_CANCELED, "sync again"),
            (NOT_A_SEED, "does not use it"),
            (-50, "OSStatus -50"),
        ] {
            assert!(words(s).contains(has), "{s}: {}", words(s));
        }
    }

    /// Where there is no Keychain, both calls say so and nothing else.
    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn without_a_keychain_both_calls_say_so() {
        assert_eq!(load(), Err(NOT_AVAILABLE));
        assert_eq!(add(&Seed::new([7; 32])), Err(NOT_AVAILABLE));
    }
}
