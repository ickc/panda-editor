//! What is in a package: a `.conda`, a zip with the files and what is said
//! of them in two zstd tars. Read in memory; nothing of it is written
//! out, and no name in it becomes a path.

use std::io::{Cursor, Read};

/// The largest package read, in bytes (pandoc's own is 16 MB).
pub const MAX: usize = 64 << 20;
/// The largest filter, and the most of a package unpacked.
const FILTER_MAX: u64 = 64 << 20;
const UNPACKED_MAX: u64 = 512 << 20;
/// The most filters of one package, and the largest description.
const FILTERS_MAX: usize = 64;
const ABOUT_MAX: u64 = 1 << 20;

/// Where pandoc looks for filters, in a package.
const FILTERS: &str = "share/pandoc/filters/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A program for the sealed frame.
    Wasm,
    /// For pandoc's own Lua.
    Lua,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    /// Its file's name without the ending: what a list of filters says.
    pub name: String,
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

/// What a package says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub summary: String,
    pub home: String,
    pub licence: String,
}

fn bad(e: impl std::fmt::Display) -> String {
    format!("the package cannot be read: {e}")
}

/// Goes through the files of the package's part `prefix` until `each` has
/// enough.
fn files(
    package: &[u8],
    prefix: &str,
    mut each: impl FnMut(&str, &mut dyn Read) -> Result<bool, String>,
) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(package)).map_err(bad)?;
    let part = zip
        .file_names()
        .filter_map(Result::ok)
        .find(|n| n.starts_with(prefix) && n.ends_with(".tar.zst"))
        .map(String::from)
        .ok_or_else(|| bad(format!("no {prefix}*.tar.zst in it")))?;
    let entry = zip.by_name(&part).map_err(bad)?;
    let zst = ruzstd::decoding::StreamingDecoder::new(entry).map_err(bad)?;
    let mut tar = tar::Archive::new(zst.take(UNPACKED_MAX));
    for f in tar.entries().map_err(bad)? {
        let mut f = f.map_err(bad)?;
        if !f.header().entry_type().is_file() {
            continue;
        }
        let path = f.path_bytes().into_owned();
        let Ok(path) = std::str::from_utf8(&path) else {
            continue;
        };
        if !each(path, &mut f)? {
            break;
        }
    }
    Ok(())
}

/// The filters of a package, by their names. A file that is no filter (a
/// folder beside them, a library of a Lua filter's) is passed over; of a
/// name with both kinds the WebAssembly is taken, which needs no pandoc.
pub fn filters(package: &[u8]) -> Result<Vec<Filter>, String> {
    let mut out: Vec<Filter> = Vec::new();
    files(package, "pkg-", |path, read| {
        let Some(file) = path.strip_prefix(FILTERS) else {
            return Ok(true);
        };
        let (name, kind) = match file.rsplit_once('.') {
            Some((n, "wasm")) => (n, Kind::Wasm),
            Some((n, "lua")) => (n, Kind::Lua),
            _ => return Ok(true),
        };
        if name.is_empty() || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
            return Ok(true);
        }
        if out.len() == FILTERS_MAX {
            return Err(bad(format!("more than {FILTERS_MAX} filters")));
        }
        let mut bytes = Vec::new();
        read.take(FILTER_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(bad)?;
        if bytes.len() as u64 > FILTER_MAX {
            return Err(bad(format!("{file} is too large")));
        }
        if kind == Kind::Wasm && !bytes.starts_with(b"\0asm") {
            return Err(bad(format!("{file} is no WebAssembly")));
        }
        out.push(Filter {
            name: name.into(),
            kind,
            bytes,
        });
        Ok(true)
    })?;
    out.sort_by(|a, b| (&a.name, a.kind == Kind::Lua).cmp(&(&b.name, b.kind == Kind::Lua)));
    out.dedup_by(|b, a| a.name == b.name);
    Ok(out)
}

/// What a package says of itself (`info/about.json`); empty where it says
/// nothing.
pub fn about(package: &[u8]) -> Result<About, String> {
    let mut about = About::default();
    files(package, "info-", |path, read| {
        if path != "info/about.json" {
            return Ok(true);
        }
        let mut text = Vec::new();
        read.take(ABOUT_MAX).read_to_end(&mut text).map_err(bad)?;
        let json: serde_json::Value = serde_json::from_slice(&text).map_err(bad)?;
        let word = |key: &str| {
            let v = &json[key];
            // (older packages have a list)
            v.as_str()
                .or_else(|| v[0].as_str())
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(300)
                .collect::<String>()
        };
        about = About {
            summary: word("summary"),
            home: Some(word("home"))
                .filter(|h| h.starts_with("https://"))
                .unwrap_or_default(),
            licence: word("license"),
        };
        Ok(false)
    })?;
    Ok(about)
}
