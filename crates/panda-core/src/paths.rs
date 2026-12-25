//! Paths, the same on every system (DESIGN, "Windows"). What a library, a
//! page or the history names has `/` between its names; what the system is
//! given is the system's. On Windows a name can also mean a stream of a
//! file, a device, a drive or a server, and a link can lead to a server
//! that is spoken to as soon as it is followed: [`nameable`] and
//! [`stays_on_disk`] say so before the system is asked anything.

use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

/// `path` with its links followed, as [`Path::canonicalize`]; on Windows
/// without the `\\?\` it puts in front, where the plain form names the
/// same file: the person and the programs Panda starts read the plain
/// form, and std's own calls add `\\?\` again to a path too long without
/// it. Every resolved path in Panda is this one's, so that two are compared
/// in one form.
pub fn real(path: &Path) -> io::Result<PathBuf> {
    Ok(plain(path.canonicalize()?))
}

/// [`real`], for a path in the resolved folder `root`, one a library or a
/// page named: a link that leads to another disk or to a server is an
/// error, and is not followed ([`stays_on_disk`]).
pub fn real_in(root: &Path, path: &Path) -> io::Result<PathBuf> {
    if !stays_on_disk(root, path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it is a link to another disk or to a server: it is not followed",
        ));
    }
    real(path)
}

/// `\\?\C:\a` as `C:\a` and `\\?\UNC\server\share\a` as
/// `\\server\share\a`, unless a name in it can be written only in the first
/// form (`nul`, a name that ends with a full stop). Any other path as it
/// is, and every path elsewhere than on Windows, where none begins so.
fn plain(path: PathBuf) -> PathBuf {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return path;
    };
    let head = match prefix.kind() {
        Prefix::VerbatimDisk(d) => format!("{}:", d as char),
        Prefix::VerbatimUNC(server, share) => match (server.to_str(), share.to_str()) {
            (Some(server), Some(share)) => format!(r"\\{server}\{share}"),
            _ => return path,
        },
        _ => return path,
    };
    let rest = parts.as_path();
    if !all_nameable(rest) {
        return path;
    }
    let mut plain = std::ffi::OsString::from(head);
    plain.push(rest);
    plain.into()
}

/// Whether every name of `path` is one ([`nameable`]).
fn all_nameable(path: &Path) -> bool {
    path.components()
        .all(|c| !matches!(c, Component::Normal(n) if !n.to_str().is_some_and(nameable)))
}

/// Whether `name`, one part of a path, names on this system one entry of
/// that name in its folder and nothing else. Always, but on Windows: there
/// `\` separates, `a:b` is a stream of `a` or a drive, `nul.md` is a
/// device, `<>"|?*` are in no name, and a full stop or a space at the end is
/// dropped (so that `a.md.` would be another spelling of `a.md`). A file
/// that has such a name all the same (made by another system) is not
/// listed.
pub fn nameable(name: &str) -> bool {
    !cfg!(windows) || crate::names::plain_on_windows(name)
}

/// The disk `path` is on (Windows: a drive or a server's share), in one
/// spelling; `None` elsewhere, and for a path that names none.
fn disk(path: &Path) -> Option<String> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    Some(match prefix.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => format!("{}:", d.to_ascii_lowercase() as char),
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
            r"\\{}\{}",
            server.to_string_lossy().to_lowercase(),
            share.to_string_lossy().to_lowercase()
        ),
        _ => prefix.as_os_str().to_string_lossy().into_owned(),
    })
}

/// How many links are followed before a path is said to lead nowhere.
const LINKS_MAX: usize = 40;

/// Whether `path`, in the resolved folder `root`, stays on `root`'s disk
/// however its links lead: each link is read, not followed, before the
/// system is asked about what is behind it. On Windows, asking about
/// `\\server\share` connects to that server and offers it the person's
/// password (hashed), so a link in a library that somebody else made must
/// not be followed to find out that it leads outside. `true` elsewhere: a
/// link followed there tells nobody.
///
/// Not whether it is inside `root`: that is asked of the path resolved.
pub fn stays_on_disk(root: &Path, path: &Path) -> bool {
    if !cfg!(windows) {
        return true;
    }
    let Ok(rest) = path.strip_prefix(root) else {
        return false;
    };
    let on = disk(root);
    let mut at = root.to_path_buf();
    // (the parts still to go through, the next one last)
    let mut to_go: Vec<std::ffi::OsString> = Vec::new();
    let push = |to_go: &mut Vec<std::ffi::OsString>, path: &Path| {
        let parts = path.components().rev().filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_os_string()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        });
        to_go.extend(parts);
    };
    if !all_nameable(rest) {
        return false;
    }
    push(&mut to_go, rest);
    let mut links = 0;
    while let Some(part) = to_go.pop() {
        if part == ".." {
            at.pop();
            continue;
        }
        at.push(part);
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            // (nothing there: nothing behind it either)
            return true;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        links += 1;
        // (a link this process may not read is one it cannot follow)
        let Ok(to) = std::fs::read_link(&at) else {
            return false;
        };
        if links > LINKS_MAX || !all_nameable(&to) {
            return false;
        }
        at.pop();
        if let Some(d) = disk(&to) {
            // (`C:x` is a path of its drive's own current folder)
            if Some(d) != on || !to.has_root() {
                return false;
            }
        }
        if to.has_root() {
            while at.parent().is_some() {
                at.pop();
            }
        }
        push(&mut to_go, &to);
    }
    true
}

/// Whether `path` is on a network's file system, which other computers may
/// have too (a cluster's home folders). One that is not known here is taken
/// for a disk of this computer's.
pub fn on_network(path: &Path) -> bool {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // (`statfs(2)`'s numbers; those not there, from each one's own
        // documentation)
        const NETWORKS: &[u32] = &[
            0x6969,      // NFS
            0xff53_4d42, // SMB (cifs)
            0xfe53_4d42, // SMB 2 and later
            0x0bd0_0bd0, // Lustre
            0x4750_4653, // GPFS (IBM Storage Scale)
            0x1983_0326, // BeeGFS
            0x00c3_6400, // Ceph
            0x5346_414f, // AFS (OpenAFS and the kernel's)
            0x6b41_4653, // AFS
            0x0102_1997, // 9P
            0x6573_5546, // FUSE: sshfs, GlusterFS and the like
        ];
        // (the type's width is the architecture's; the number is of 32 bits)
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        rustix::fs::statfs(path).is_ok_and(|s| NETWORKS.contains(&(s.f_type as u32)))
    }
    #[cfg(target_os = "macos")]
    {
        const MNT_LOCAL: u32 = 0x1000;
        rustix::fs::statfs(path).is_ok_and(|s| s.f_flags & MNT_LOCAL == 0)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    {
        let _ = path;
        false
    }
}

/// `path` as text with `/` between its names, for a library's own paths.
pub fn slashed(path: &Path) -> String {
    let text = path.to_string_lossy();
    match cfg!(windows) {
        true => text.replace('\\', "/"),
        false => text.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_system::{junction, symlink};
    use std::fs;

    #[test]
    fn a_resolved_path_is_plain() {
        let d = tempfile::tempdir().unwrap();
        let r = real(d.path()).unwrap();
        assert!(!r.to_string_lossy().starts_with(r"\\?\"), "{}", r.display());
        assert_eq!(real(&r).unwrap(), r);
        fs::write(r.join("a.md"), "x").unwrap();
        assert_eq!(real(&r.join("a.md")).unwrap(), r.join("a.md"));
        assert_eq!(real_in(&r, &r.join("a.md")).unwrap(), r.join("a.md"));
        // (longer than Windows' old limit)
        let deep = r.join("x".repeat(150)).join("y".repeat(150));
        fs::create_dir_all(&deep).unwrap();
        assert_eq!(real(&deep).unwrap(), deep);
    }

    #[test]
    fn links_that_stay_on_the_disk() {
        let d = tempfile::tempdir().unwrap();
        let root = real(d.path()).unwrap().join("lib");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/a.md"), "x").unwrap();
        symlink("sub/a.md", root.join("rel.md"));
        symlink(root.join("sub/a.md"), root.join("abs.md"));
        symlink("../sub/a.md", root.join("sub/up.md"));
        junction(&root.join("sub"), &root.join("j"));
        symlink("round.md", root.join("round.md"));
        for ok in [
            "sub/a.md",
            "rel.md",
            "abs.md",
            "sub/up.md",
            "j/a.md",
            "not there/at all.md",
        ] {
            assert!(stays_on_disk(&root, &root.join(ok)), "{ok}");
        }
        for ok in ["rel.md", "abs.md", "j/a.md"] {
            assert_eq!(
                real_in(&root, &root.join(ok)).unwrap(),
                root.join("sub").join("a.md"),
                "{ok}"
            );
        }
        assert!(real_in(&root, &root.join("round.md")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn links_to_servers_are_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let root = real(d.path()).unwrap();
        // (a name that is nobody's: a second asked of it would show)
        for (i, to) in [
            r"\\panda-test.invalid\share\x.md",
            r"\\?\UNC\panda-test.invalid\share\x.md",
            r"\\panda-test.invalid@80\dav\x.md",
            r"Q:\x.md",
        ]
        .into_iter()
        .enumerate()
        {
            let link = root.join(format!("{i}.md"));
            if std::os::windows::fs::symlink_file(to, &link).is_err() {
                eprintln!("{to}: no such link can be made here");
                continue;
            }
            let at = std::time::Instant::now();
            assert!(!stays_on_disk(&root, &link), "{to}");
            assert!(real_in(&root, &link).is_err(), "{to}");
            // through another link
            let second = root.join(format!("second-{i}.md"));
            symlink(link.file_name().unwrap(), &second);
            assert!(!stays_on_disk(&root, &second), "{to}");
            assert!(at.elapsed().as_millis() < 500, "{to}: it was asked for");
        }
        for name in [
            "a.md:stream",
            "a.md::$DATA",
            "nul",
            "con.md",
            "a.md.",
            "a.md ",
            "a?",
        ] {
            assert!(!stays_on_disk(&root, &root.join(name)), "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_two_forms_of_a_windows_path() {
        let p = Path::new;
        assert_eq!(plain(p(r"\\?\C:\a\b").into()), p(r"C:\a\b"));
        assert_eq!(plain(p(r"\\?\C:\").into()), p(r"C:\"));
        assert_eq!(
            plain(p(r"\\?\UNC\server\share\a").into()),
            p(r"\\server\share\a")
        );
        // only the first form names these
        for kept in [
            r"\\?\C:\a\nul",
            r"\\?\C:\a.\b",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\a",
        ] {
            assert_eq!(plain(p(kept).into()), p(kept));
        }
        assert_eq!(slashed(p(r"a\b/c")), "a/b/c");
    }
}
