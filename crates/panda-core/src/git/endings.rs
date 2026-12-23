//! Line endings as git converts them between the working tree and a commit
//! (gitattributes(5), `core.autocrlf`), on Windows alone: Git for Windows
//! is installed with `core.autocrlf=true`, so a repository cloned there has
//! CRLF in its files and LF in its commits, all of them. Elsewhere Panda
//! stores and writes the bytes as they are, and refuses a file git would
//! convert (DESIGN, "Windows").

use std::borrow::Cow;
use std::path::Path;

use git2::{AttrCheckFlags, AttrValue};

use super::{Result, words};

/// Whether Panda converts here.
pub(super) const CONVERTS: bool = cfg!(windows);

/// What git does with a path's line endings: LF in a commit, and CRLF in
/// the working tree if `crlf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Endings {
    /// Nothing.
    AsIs,
    /// A text, whatever it holds.
    Text { crlf: bool },
    /// A text if it looks like one.
    Auto { crlf: bool },
}

/// What `path`'s attributes and the configuration say, by git's own rules
/// (`convert_attrs`); `native` is whether the system's own ending is CRLF.
pub(super) fn endings_of(
    repo: &git2::Repository,
    flags: AttrCheckFlags,
    path: &str,
    config: &git2::Config,
    native: bool,
) -> Result<Endings> {
    let attr = |name: &str| -> Result<AttrValue<'_>> {
        let v = repo
            .get_attr_bytes(Path::new(path), name, flags)
            .map_err(|e| words(&e))?;
        Ok(AttrValue::from_bytes(v))
    };
    let autocrlf_input = config
        .get_string("core.autocrlf")
        .is_ok_and(|v| v.eq_ignore_ascii_case("input"));
    let autocrlf = !autocrlf_input && config.get_bool("core.autocrlf").unwrap_or(false);
    let text_crlf = || match config.get_string("core.eol") {
        _ if autocrlf => true,
        _ if autocrlf_input => false,
        Ok(v) if v.eq_ignore_ascii_case("crlf") => true,
        Ok(v) if v.eq_ignore_ascii_case("lf") => false,
        _ => native,
    };
    // (`crlf`: the attribute's name before `text`)
    let mut text = attr("text")?;
    if matches!(text, AttrValue::Unspecified) {
        text = attr("crlf")?;
    }
    let eol = match attr("eol")? {
        AttrValue::String("lf") => Some(false),
        AttrValue::String("crlf") => Some(true),
        _ => None,
    };
    let auto = match text {
        AttrValue::False => return Ok(Endings::AsIs),
        AttrValue::True => false,
        AttrValue::String("input") => return Ok(Endings::Text { crlf: false }),
        AttrValue::String("auto") => true,
        // (nothing said of its being a text: `eol` says it is one)
        _ if eol.is_some() => false,
        _ if autocrlf || autocrlf_input => true,
        _ => return Ok(Endings::AsIs),
    };
    let crlf = eol.unwrap_or_else(text_crlf);
    Ok(match auto {
        true => Endings::Auto { crlf },
        false => Endings::Text { crlf },
    })
}

/// A file's bytes counted as git counts them (`gather_stats`).
#[derive(Default)]
struct Counted {
    crlf: usize,
    lone_cr: usize,
    lone_lf: usize,
    /// Not a text: a NUL, a carriage return alone, or many bytes that no
    /// text has.
    binary: bool,
}

fn count(bytes: &[u8]) -> Counted {
    let mut c = Counted::default();
    let (mut nul, mut printable, mut other) = (0, 0, 0);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                c.crlf += 1;
                i += 1;
            }
            b'\r' => c.lone_cr += 1,
            b'\n' => c.lone_lf += 1,
            0 => {
                nul += 1;
                other += 1;
            }
            // (backspace, tab, escape, form feed)
            8 | 9 | 0x1b | 0x0c => printable += 1,
            // (an old end of file)
            0x1a if i + 1 == bytes.len() => {}
            1..32 | 127 => other += 1,
            _ => printable += 1,
        }
        i += 1;
    }
    c.binary = c.lone_cr > 0 || nul > 0 || (printable >> 7) < other;
    c
}

impl Endings {
    /// The bytes git would store for the file's `bytes`; `stored` is what
    /// the index has for it (a text stored with CRLF stays so).
    pub(super) fn stored<'a>(self, bytes: &'a [u8], stored: Option<&[u8]>) -> Cow<'a, [u8]> {
        if self == Endings::AsIs {
            return Cow::Borrowed(bytes);
        }
        let c = count(bytes);
        let auto = matches!(self, Endings::Auto { .. });
        let crlf_stored = || stored.is_some_and(|s| s.windows(2).any(|w| w == b"\r\n"));
        if c.crlf == 0 || (auto && (c.binary || crlf_stored())) {
            return Cow::Borrowed(bytes);
        }
        let mut out = Vec::with_capacity(bytes.len() - c.crlf);
        for (i, &b) in bytes.iter().enumerate() {
            if b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
                out.push(b);
            }
        }
        Cow::Owned(out)
    }

    /// The bytes git would write in the working tree for the commit's
    /// `bytes`.
    pub(super) fn written(self, bytes: &[u8]) -> Cow<'_, [u8]> {
        let auto = match self {
            Endings::Text { crlf: true } => false,
            Endings::Auto { crlf: true } => true,
            _ => return Cow::Borrowed(bytes),
        };
        let c = count(bytes);
        if c.lone_lf == 0 || (auto && (c.binary || c.crlf > 0)) {
            return Cow::Borrowed(bytes);
        }
        let mut out = Vec::with_capacity(bytes.len() + c.lone_lf);
        let mut before = 0;
        for &b in bytes {
            if b == b'\n' && before != b'\r' {
                out.push(b'\r');
            }
            out.push(b);
            before = b;
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_and_out_as_git_does_it() {
        let auto = Endings::Auto { crlf: true };
        let text = Endings::Text { crlf: true };
        for e in [auto, text] {
            assert_eq!(e.stored(b"a\r\nb\r\n", None), &b"a\nb\n"[..]);
            assert_eq!(e.written(b"a\nb\n"), &b"a\r\nb\r\n"[..]);
            assert_eq!(e.stored(b"a\nb", None), &b"a\nb"[..]);
        }
        // mixed: made LF; a commit's mixed text is left by `auto`
        assert_eq!(auto.stored(b"a\r\nb\n", None), &b"a\nb\n"[..]);
        assert_eq!(auto.written(b"a\r\nb\n"), &b"a\r\nb\n"[..]);
        assert_eq!(text.written(b"a\r\nb\n"), &b"a\r\nb\r\n"[..]);
        // stored with CRLF already: stays so
        assert_eq!(
            auto.stored(b"a\r\nc\r\n", Some(b"a\r\n")),
            &b"a\r\nc\r\n"[..]
        );
        // no text: a picture, a carriage return alone
        for b in [&b"\x89PNG\r\n\x00\x01"[..], b"a\rb\r\n"] {
            assert_eq!(auto.stored(b, None), b);
        }
        assert_eq!(auto.written(b"\x00\n"), &b"\x00\n"[..]);
        for e in [Endings::Auto { crlf: false }, Endings::Text { crlf: false }] {
            assert_eq!(e.written(b"a\n"), &b"a\n"[..]);
            assert_eq!(e.stored(b"a\r\n", None), &b"a\n"[..]);
        }
        assert_eq!(Endings::AsIs.stored(b"a\r\n", None), &b"a\r\n"[..]);
        assert_eq!(Endings::AsIs.written(b"a\n"), &b"a\n"[..]);
    }

    /// git's table of attributes and configuration.
    #[test]
    fn what_attributes_and_configuration_say() {
        let t = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(t.path()).unwrap();
        std::fs::write(
            t.path().join(".gitattributes"),
            "auto text=auto\ntext text\nbinary -text\nlf text=auto eol=lf\ncrlf eol=crlf\n",
        )
        .unwrap();
        let of = |path: &str, autocrlf: &str, native: bool| {
            let mut c = repo.config().unwrap();
            c.set_str("core.autocrlf", autocrlf).unwrap();
            let c = c.snapshot().unwrap();
            endings_of(&repo, AttrCheckFlags::FILE_THEN_INDEX, path, &c, native).unwrap()
        };
        let auto = |crlf| Endings::Auto { crlf };
        let text = |crlf| Endings::Text { crlf };
        for native in [true, false] {
            assert_eq!(of("other", "true", native), auto(true));
            assert_eq!(of("other", "input", native), auto(false));
            assert_eq!(of("other", "false", native), Endings::AsIs);
            assert_eq!(of("auto", "true", native), auto(true));
            assert_eq!(of("auto", "input", native), auto(false));
            assert_eq!(of("text", "true", native), text(true));
            for v in ["true", "false", "input"] {
                assert_eq!(of("binary", v, native), Endings::AsIs);
                assert_eq!(of("lf", v, native), auto(false));
                assert_eq!(of("crlf", v, native), text(true));
            }
            assert_eq!(of("auto", "false", native), auto(native));
            assert_eq!(of("text", "false", native), text(native));
        }
    }
}
