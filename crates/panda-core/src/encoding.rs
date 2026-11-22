//! A file's bytes to the editor's text and back (integrity rules 1, 4, 5):
//! UTF-8 only; the byte order mark kept aside; line endings made `\n` and
//! remembered.

use crate::protocol::LineEnding;

const BOM: &str = "\u{feff}";

/// How a file was written, so that it can be written so again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub bom: bool,
    pub endings: Endings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endings {
    /// Every line ending is this one (`\n` when the file has none).
    Uniform(LineEnding),
    /// Several kinds; `most` is the most frequent (ties: `\n`, then `\r\n`,
    /// then `\r`).
    Mixed { most: LineEnding },
}

/// The file is not UTF-8 (integrity rule 5): it is not opened for editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotUtf8;

/// The text (with `\n` only, no byte order mark) and how the file was
/// written.
pub fn decode(bytes: &[u8]) -> Result<(String, Format), NotUtf8> {
    let s = std::str::from_utf8(bytes).map_err(|_| NotUtf8)?;
    let (bom, s) = match s.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (mut lf, mut crlf, mut cr) = (0usize, 0usize, 0usize);
    let mut text = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' if chars.peek() == Some(&'\n') => {
                chars.next();
                crlf += 1;
                text.push('\n');
            }
            '\r' => {
                cr += 1;
                text.push('\n');
            }
            '\n' => {
                lf += 1;
                text.push('\n');
            }
            c => text.push(c),
        }
    }
    let kinds = [lf, crlf, cr].iter().filter(|&&n| n > 0).count();
    let most = if lf >= crlf && lf >= cr {
        LineEnding::Lf
    } else if crlf >= cr {
        LineEnding::Crlf
    } else {
        LineEnding::Cr
    };
    let endings = if kinds > 1 {
        Endings::Mixed { most }
    } else {
        Endings::Uniform(most)
    };
    Ok((text, Format { bom, endings }))
}

/// The bytes of `text` written in a format with one line ending: `ending`
/// for every `\n`, and the byte order mark if the file had one.
pub fn encode(text: &str, bom: bool, ending: LineEnding) -> Vec<u8> {
    let mut out = String::with_capacity(text.len() + if bom { 3 } else { 0 });
    if bom {
        out.push_str(BOM);
    }
    if ending == LineEnding::Lf {
        out.push_str(text);
    } else {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                out.push_str(ending.as_str());
            }
            out.push_str(line);
        }
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let (t, f) = decode(b"a\r\nb\r\n").unwrap();
        assert_eq!(t, "a\nb\n");
        assert_eq!(f.endings, Endings::Uniform(LineEnding::Crlf));
        let (_, f) = decode(b"abc").unwrap();
        assert_eq!(f.endings, Endings::Uniform(LineEnding::Lf));
        let (t, f) = decode(b"a\rb\nc\r\nd\re").unwrap();
        assert_eq!(t, "a\nb\nc\nd\ne");
        assert_eq!(
            f.endings,
            Endings::Mixed {
                most: LineEnding::Cr
            }
        );
        let (t, f) = decode("\u{feff}x\n".as_bytes()).unwrap();
        assert_eq!((t.as_str(), f.bom), ("x\n", true));
        // a byte order mark later is text
        let (t, f) = decode("x\u{feff}".as_bytes()).unwrap();
        assert_eq!((t.as_str(), f.bom), ("x\u{feff}", false));
    }

    #[test]
    fn not_utf8() {
        assert_eq!(decode(b"caf\xe9"), Err(NotUtf8));
        // UTF-16 with its byte order mark
        assert_eq!(decode(b"\xff\xfea\x00"), Err(NotUtf8));
    }

    #[test]
    fn encode_endings() {
        assert_eq!(encode("a\nb\n", false, LineEnding::Crlf), b"a\r\nb\r\n");
        assert_eq!(
            encode("a\nb", true, LineEnding::Cr),
            "\u{feff}a\rb".as_bytes()
        );
        assert_eq!(encode("", true, LineEnding::Lf), "\u{feff}".as_bytes());
    }
}
