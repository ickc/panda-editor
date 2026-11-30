//! An image pasted or dropped into a note (DESIGN.md, "Images pasted or
//! dropped"): the first file Panda writes that is not Markdown. The page is
//! taken to be possibly hostile: it sends bytes and at most a suggested
//! name, and this module decides everything else. The bytes must be an
//! image of a kind every browser draws, judged by their signature (never
//! by a claimed type or name), of at most [`IMAGE_MAX`] bytes; the file goes
//! beside the note, under a name the rules for names allow, never over
//! anything (`Library::create_file`, which also keeps it inside the library and
//! out of every hidden folder, `.panda` among them).

use std::time::{SystemTime, UNIX_EPOCH};

use crate::files::{self, OpError};
use crate::library::{Library, is_markdown};
use crate::names;
use crate::protocol::ErrorCode;

/// The largest image taken, in bytes (20 MB: a phone's photo is 2 to
/// 8 MB; a larger file is more likely a mistake than a picture for a note).
pub const IMAGE_MAX: usize = 20 * 1000 * 1000;

/// The longest part of a suggested name that is kept, in bytes of UTF-8
/// (with room for a number and the extension, and for a save's temporary
/// name, which adds about 30 bytes, under the 255 of a name).
const STEM_MAX: usize = 100;

/// How many names are tried (`photo.png`, `photo-2.png`...) before giving
/// up: only a folder full of them, or a hostile one, gets that far.
const TRIES: usize = 1000;

/// The kinds of image taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Kind {
    /// The extension its file gets.
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Png => "png",
            Kind::Jpeg => "jpg",
            Kind::Gif => "gif",
            Kind::Webp => "webp",
        }
    }
}

/// What is said of an image over [`IMAGE_MAX`].
pub fn too_large() -> String {
    format!(
        "the image is larger than {} MB, the most Panda takes",
        IMAGE_MAX / 1_000_000
    )
}

fn refused(message: impl Into<String>) -> OpError {
    OpError::new(ErrorCode::BadRequest, message)
}

/// What `bytes` are, by their signature; a sentence for the person when
/// they are not an image Panda takes.
pub fn sniff(bytes: &[u8]) -> Result<Kind, OpError> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(Kind::Png);
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(Kind::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok(Kind::Gif);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok(Kind::Webp);
    }
    // ISO base media files: HEIC (an iPhone's photos), AVIF
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if [
            b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1",
        ]
        .iter()
        .any(|b| brand == *b)
        {
            return Err(refused(
                "a HEIC photo (an iPhone's format) is not taken: most browsers cannot show it. \
                 Copy it as JPEG (on an iPhone: Settings, Camera, Formats, Most Compatible), \
                 or send a screenshot",
            ));
        }
    }
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    if start.contains("<svg") {
        return Err(refused(
            "an SVG image is not taken: it is a text that can hold scripts and links to other \
             places. Panda takes PNG, JPEG, GIF and WebP",
        ));
    }
    Err(refused(
        "this is not an image Panda takes: PNG, JPEG, GIF and WebP only",
    ))
}

/// The name part of a suggested name made into one the rules for names
/// allow, without its extension: its folders dropped, characters the rules
/// refuse made `-`, no full stop or space at either end, at most
/// [`STEM_MAX`] bytes; `None` when nothing usable is left.
pub fn stem_of(suggested: &str) -> Option<String> {
    let name = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    let mut out: String = stem
        .chars()
        .map(|c| if names::refused_char(c) { '-' } else { c })
        .collect();
    if out.len() > STEM_MAX {
        let mut end = STEM_MAX;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    let out = out
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_string();
    // (a device's name of Windows, and anything else the rules refuse)
    (!out.is_empty() && names::check(&format!("{out}.png")).is_ok()).then_some(out)
}

/// The name of an image with no usable suggested name: the moment, in UTC
/// to the second, `image-20261122-130507`.
pub fn stem_of_time(secs: u64) -> String {
    let t = files::utc(secs);
    // `2026-11-22 13-05-07`
    let (date, time) = t.split_once(' ').unwrap_or((&t, ""));
    format!("image-{}-{}", date.replace('-', ""), time.replace('-', ""))
}

impl Library {
    /// Saves `bytes`, an image pasted or dropped into the note `note`,
    /// beside it; returns its path in the library. `suggested` is the page's
    /// name for it (a dropped file's), from which only a name is taken.
    /// Refused (`bad-request`) when the bytes are empty, larger than
    /// [`IMAGE_MAX`] or not an image taken; (`not-found`, `bad-name`,
    /// `outside-library`) when `note` is not a note of the library.
    pub fn attach_image(
        &self,
        note: &str,
        suggested: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, OpError> {
        if bytes.is_empty() {
            return Err(refused("the image is empty"));
        }
        if bytes.len() > IMAGE_MAX {
            return Err(refused(too_large()));
        }
        let kind = sniff(bytes)?;
        let item = self.item(note)?;
        // (a notebook's Markdown cells are Markdown: an image beside it is
        // shown by Jupyter too, by its relative path)
        let notebook = crate::kind::kind_of(note) == Some(crate::kind::Kind::Notebook);
        if item.folder || !(is_markdown(note) || notebook) {
            return Err(OpError::new(
                ErrorCode::NotMarkdown,
                format!("{note} is not a note"),
            ));
        }
        let (dir, _) = files::split(note);
        let stem = suggested.and_then(stem_of).unwrap_or_else(|| {
            stem_of_time(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs()),
            )
        });
        let ext = kind.extension();
        for i in 1..=TRIES {
            let name = if i == 1 {
                format!("{stem}.{ext}")
            } else {
                format!("{stem}-{i}.{ext}")
            };
            match self.create_file(&files::join(dir, &name), bytes) {
                Ok(rel) => return Ok(rel),
                // taken (or taken in another case: one name on macOS and
                // Windows): the next number
                Err(e) if e.code == ErrorCode::Exists || e.code == ErrorCode::BadName => {}
                Err(e) => return Err(e),
            }
        }
        Err(OpError::new(
            ErrorCode::Exists,
            format!("no free name for {stem}.{ext} in that folder"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest").unwrap(), Kind::Png);
        assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe0, 0]).unwrap(), Kind::Jpeg);
        assert_eq!(sniff(b"GIF89a....").unwrap(), Kind::Gif);
        assert_eq!(sniff(b"GIF87a....").unwrap(), Kind::Gif);
        assert_eq!(sniff(b"RIFF\x10\0\0\0WEBPVP8 ").unwrap(), Kind::Webp);
        for (bytes, why) in [
            (&b"\0\0\0\x18ftypheic\0\0\0\0"[..], "HEIC"),
            (b"\0\0\0\x18ftypmif1\0\0\0\0", "HEIC"),
            (
                b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\">",
                "SVG",
            ),
            (b"  <SVG>", "SVG"),
            (
                b"<html><img src=x onerror=alert(1)>",
                "PNG, JPEG, GIF and WebP only",
            ),
            (b"\x89PNG", "PNG, JPEG, GIF and WebP only"),
            (b"RIFF\x10\0\0\0WAVE", "PNG, JPEG, GIF and WebP only"),
            (b"%PDF-1.7", "PNG, JPEG, GIF and WebP only"),
            (b"", "PNG, JPEG, GIF and WebP only"),
        ] {
            let e = sniff(bytes).expect_err(why);
            assert!(e.message.contains(why), "{why}: {}", e.message);
        }
    }

    #[test]
    fn suggested_names() {
        for (suggested, stem) in [
            ("photo.png", Some("photo")),
            ("Lemon tart.jpeg", Some("Lemon tart")),
            ("IMG_1234.HEIC", Some("IMG_1234")),
            ("no extension", Some("no extension")),
            ("a.b.c.gif", Some("a.b.c")),
            ("../../etc/passwd", Some("passwd")),
            ("..\\..\\x.png", Some("x")),
            ("C:\\Users\\k\\photo.png", Some("photo")),
            (".panda", Some("panda")),
            (".hidden.png", Some("hidden")),
            ("what?.png", Some("what-")),
            ("a:b|c*.png", Some("a-b-c-")),
            ("line\nbreak.png", Some("line-break")),
            ("ends. .png", Some("ends")),
            ("CON.png", None),
            ("nul", None),
            ("...", None),
            ("", None),
            ("/", None),
            (".png", Some("png")),
        ] {
            assert_eq!(stem_of(suggested).as_deref(), stem, "{suggested:?}");
        }
        let long = stem_of(&format!("{}.png", "é".repeat(200))).unwrap();
        assert!(long.len() <= STEM_MAX && long.chars().all(|c| c == 'é'));
        assert_eq!(stem_of_time(1_795_352_707), "image-20261122-130507");
    }
}
