//! libgit2's memory, bounded (DESIGN, "Git in Panda", "What a hostile
//! repository can do"). libgit2 reads an object whole, and a delta's bases
//! whole before it: a commit, a tree or a blob of a few bytes can make it
//! allocate gigabytes (a delta of a 3 GB base; a loose object file of 3 GB
//! with nothing on disk). libgit2 lets the program that embeds it give its
//! allocator (`GIT_OPT_SET_ALLOCATOR`, `git2/sys/alloc.h`): this one is the
//! system's `malloc`, `realloc` and `free`, as libgit2's own, but refuses
//! any one allocation past a cap, which libgit2 then reports as its
//! ordinary "out of memory" error for that one reading. Set once for the
//! process, before any repository is opened (`install`, from
//! `panda_core::git::find`): every build, the server, the Mac's and the
//! phone's, opens repositories only there.
//!
//! The crate's only `unsafe`: the C allocator's three calls, the one
//! call that hands it to libgit2, the one that has libgit2 flush what
//! it writes in `.git` (`fsync`, for a commit), and the one that
//! registers Panda's own transport (`register_transport`: the
//! system's `ssh`, started by Panda; the transport itself is safe Rust in
//! `panda_core::git::ssh`).

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The cap, in bytes (`install`'s; none before it).
static CAP: AtomicUsize = AtomicUsize::new(usize::MAX);

/// The largest allocation asked of the allocator since `reset` (for the
/// measurements: what an honest repository needs).
static LARGEST: AtomicUsize = AtomicUsize::new(0);

/// How many allocations were refused.
static REFUSED: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Whether an allocation was refused on this thread since
    /// [`take_refused`] (libgit2 does not always pass its "out of memory"
    /// up: a refused tree is "cannot be peeled" by then).
    static REFUSED_HERE: Cell<bool> = const { Cell::new(false) };
}

/// libgit2's `git_allocator` (`git2/sys/alloc.h`, libgit2 1.9).
#[repr(C)]
struct GitAllocator {
    gmalloc: extern "C" fn(usize, *const c_char, c_int) -> *mut c_void,
    grealloc: extern "C" fn(*mut c_void, usize, *const c_char, c_int) -> *mut c_void,
    gfree: extern "C" fn(*mut c_void),
}

/// Whether an allocation of `n` bytes may be made.
fn allowed(n: usize) -> bool {
    LARGEST.fetch_max(n, Ordering::Relaxed);
    if n > CAP.load(Ordering::Relaxed) {
        REFUSED.fetch_add(1, Ordering::Relaxed);
        // (none to set while the thread's own storage is being torn down)
        let _ = REFUSED_HERE.try_with(|r| r.set(true));
        false
    } else {
        true
    }
}

extern "C" fn gmalloc(n: usize, _file: *const c_char, _line: c_int) -> *mut c_void {
    if !allowed(n) {
        return std::ptr::null_mut();
    }
    // (`malloc(0)` may give null, which libgit2 would take for a failure)
    #[allow(unsafe_code)]
    unsafe {
        libc::malloc(n.max(1))
    }
}

extern "C" fn grealloc(
    ptr: *mut c_void,
    n: usize,
    _file: *const c_char,
    _line: c_int,
) -> *mut c_void {
    if !allowed(n) {
        // (the old block is left as it was, as `realloc` leaves it when it
        // fails: libgit2 still owns it)
        return std::ptr::null_mut();
    }
    #[allow(unsafe_code)]
    unsafe {
        libc::realloc(ptr, n.max(1))
    }
}

extern "C" fn gfree(ptr: *mut c_void) {
    #[allow(unsafe_code)]
    unsafe {
        libc::free(ptr)
    }
}

static ALLOCATOR: GitAllocator = GitAllocator {
    gmalloc,
    grealloc,
    gfree,
};

/// The libgit2 (major, minor) whose `git2/sys/alloc.h` [`GitAllocator`]
/// was copied from. After a new libgit2: read that header again, then
/// change this.
const LIBGIT2: (c_int, c_int) = (1, 9);

/// The libgit2 linked: its major and minor numbers.
fn version() -> (c_int, c_int) {
    let (mut major, mut minor, mut rev) = (0, 0, 0);
    #[allow(unsafe_code)]
    unsafe {
        libgit2_sys::git_libgit2_version(&mut major, &mut minor, &mut rev);
    }
    (major, minor)
}

/// Hands libgit2 the bounded allocator, once for the process (a later
/// call changes the cap only). What libgit2 allocated before with its own
/// allocator is freed by this one's `free`, the same system `free`.
pub fn install(cap: usize) {
    CAP.store(cap, Ordering::Relaxed);
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        libgit2_sys::init();
        // (what a commit writes in `.git` on the disk before the branch
        // is moved: DESIGN, "Git in Panda", "Commit and discard")
        fsync(true);
        // (`GitAllocator` above is libgit2 1.9's structure, declared here
        // by hand: handed to a libgit2 whose structure is another, it
        // would be read past its end. Any other version is left its own
        // allocator, and says so; the test below fails first.)
        if version() != LIBGIT2 {
            eprintln!(
                "panda: libgit2's memory is not bounded (libgit2 {:?}, not the {LIBGIT2:?} its allocator was written for)",
                version()
            );
            return;
        }
        #[allow(unsafe_code)]
        let rc = unsafe {
            libgit2_sys::git_libgit2_opts(
                libgit2_sys::GIT_OPT_SET_ALLOCATOR as c_int,
                &ALLOCATOR as *const GitAllocator,
            )
        };
        if rc < 0 {
            eprintln!("panda: libgit2's memory is not bounded (its allocator was refused)");
        }
    });
}

/// Whether libgit2 flushes what it writes in `.git` (objects, references,
/// the reflog) to the disk before it says it is written
/// (`GIT_OPT_ENABLE_FSYNC_GITDIR`, off by libgit2's default): on from
/// [`install`], so that a commit's objects are on the disk before the
/// branch names them (a power cut after a commit then leaves the commit,
/// or the branch where it was, never a branch naming objects that are not
/// there). Off only for the measurements.
pub fn fsync(on: bool) {
    #[allow(unsafe_code)]
    let rc = unsafe {
        libgit2_sys::git_libgit2_opts(
            libgit2_sys::GIT_OPT_ENABLE_FSYNC_GITDIR as c_int,
            c_int::from(on),
        )
    };
    if rc < 0 {
        eprintln!("panda: libgit2 does not flush what it writes (the option was refused)");
    }
}

/// Registers a transport for URLs beginning with `prefix`, once for the
/// process (`git2::transport::register`, unsafe because it must not run
/// while another transport is being made: here under a `Once`, which every
/// use of the transport passes first, so nothing makes one meanwhile).
/// Later calls do nothing. `false`: libgit2 refused it.
pub fn register_transport<F>(prefix: &'static str, factory: F) -> bool
where
    F: Fn(&git2::Remote<'_>) -> Result<git2::transport::Transport, git2::Error>
        + Send
        + Sync
        + 'static,
{
    static ONCE: Once = Once::new();
    static OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    ONCE.call_once(|| {
        #[allow(unsafe_code)]
        let r = unsafe { git2::transport::register(prefix, factory) };
        match r {
            Ok(()) => OK.store(true, Ordering::SeqCst),
            Err(e) => eprintln!("panda: Panda's ssh transport was refused by libgit2 ({e})"),
        }
    });
    OK.load(Ordering::SeqCst)
}

/// Whether an allocation was refused on this thread since the last call.
pub fn take_refused() -> bool {
    REFUSED_HERE.try_with(|r| r.replace(false)).unwrap_or(false)
}

/// The largest allocation asked since the last `reset`, and how many were
/// refused (for the measurements and the tests).
pub fn largest() -> (usize, usize) {
    (
        LARGEST.load(Ordering::Relaxed),
        REFUSED.load(Ordering::Relaxed),
    )
}

pub fn reset() {
    LARGEST.store(0, Ordering::Relaxed);
    REFUSED.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn the_libgit2_linked_is_the_one_the_allocator_was_written_for() {
        assert_eq!(
            super::version(),
            super::LIBGIT2,
            "libgit2 changed: read git2/sys/alloc.h again (the git_allocator structure), then LIBGIT2"
        );
    }
}
