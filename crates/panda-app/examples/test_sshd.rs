//! The launch check's SSH server: panda-core's tests' own server
//! (`git/test_sshd.rs`), on the loopback, serving the bare repositories
//! under ROOT to the keys in ALLOW (OpenSSH's lines, read at each signing
//! in: empty at first, as a server the person has not yet added Panda's
//! key to). Writes its port and its key's fingerprint to OUT (two lines),
//! its log to LOG. Built in this workspace beside the application (its
//! crates already built), only for the bench: never part of the bundle.
//!
//!     test_sshd ROOT ALLOW OUT LOG

#[path = "../../panda-core/src/git/test_sshd.rs"]
mod test_sshd;
#[path = "../../panda-core/src/test_system.rs"]
mod test_system;

use std::path::PathBuf;

fn main() {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [root, allow, out, log] = &a[..] else {
        eprintln!("usage: test_sshd ROOT ALLOW OUT LOG");
        std::process::exit(2);
    };
    let s = test_sshd::Sshd::start(root, Vec::new(), log);
    s.allow_file(allow);
    let fp = s
        .host_key()
        .fingerprint(russh::keys::HashAlg::Sha256)
        .to_string();
    std::fs::write(out, format!("{}\n{fp}\n", s.port)).expect("out");
    // (until killed)
    loop {
        std::thread::park();
    }
}
