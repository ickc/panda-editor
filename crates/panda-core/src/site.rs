//! The para site a note is in, and what its `parasite.toml` says of the
//! note's numbers and references (DESIGN, "Cross-references"). It is only
//! read: nothing it names is run, so a restricted library's is read too.

use std::path::Path;

use pandadown::Options;
use pandadown::panir::Meta;
use serde::Deserialize;

use crate::library::{Library, read_capped};
use crate::render::Extensions;

/// The name of a para site's config, in its folder.
pub const CONFIG: &str = "parasite.toml";

/// The para site a library's file is in: the nearest folder at or above
/// it, within the library, that holds `parasite.toml`, as a path from the
/// library's root (`""`: the root). `None` for a file opened alone or one
/// outside the root (the person's own files).
pub fn site_of(library: &Library, file: &Path) -> Option<String> {
    if library.lone().is_some() {
        return None;
    }
    let root = library.root();
    let rel = file.strip_prefix(root).ok()?;
    let mut dir = rel.parent();
    while let Some(d) = dir {
        if root.join(d).join(CONFIG).is_file() {
            let names: Option<Vec<&str>> = d.components().map(|c| c.as_os_str().to_str()).collect();
            return Some(names?.join("/"));
        }
        dir = d.parent();
    }
    None
}

/// What a site says of its notes' numbers.
#[derive(Clone, Debug, Default)]
pub struct Numbers {
    /// Its notes are numbered whatever their headers have: `pandoc-xref` is
    /// among its filters.
    pub always: bool,
    /// `xref` and `amsthm` in its metadata file, for a note that has none
    /// of its own.
    pub meta: Meta,
}

/// What is read of `parasite.toml`; the rest is para's to judge.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Config {
    read: Read,
    profiles: std::collections::BTreeMap<String, Profile>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Read {
    filters: Vec<Filter>,
    metadata_file: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Profile {
    filters: Vec<Filter>,
}

/// `{ builtin = "pandoc-xref" }` or `{ external = "pandoc-xref" }`, or
/// `wasm` or `lua` and a path: whatever its kind, its name is what counts.
type Filter = std::collections::BTreeMap<String, String>;

impl Numbers {
    /// The site's that `file` is in; `None` without a site, or one that
    /// numbers nothing. A few small files, read again at each call: the
    /// site's as it is now, whoever changed it.
    pub fn of(library: &Library, file: &Path, extensions: Extensions) -> Option<Numbers> {
        let site = site_of(library, file)?;
        let read = |name: &str| {
            let rel = match site.as_str() {
                "" => name.to_string(),
                site => format!("{site}/{name}"),
            };
            String::from_utf8(read_capped(&library.resolve(&rel).ok()?).ok()?).ok()
        };
        let config: Config = toml::from_str(&read(CONFIG)?).ok()?;
        let named = |names: &[&str]| {
            let profiles = config.profiles.values().flat_map(|p| &p.filters);
            (config
                .read
                .filters
                .iter()
                .chain(profiles)
                .flat_map(|f| f.values()))
            .filter_map(|p| Path::new(p).file_stem()?.to_str())
            .any(|stem| names.contains(&stem))
        };
        let always = named(&["pandoc-xref"]);
        if !always && !named(&["amsthm", "pandoc-amsthm"]) {
            return None;
        }
        let mut meta = Meta::new();
        if let Some(text) = config.read.metadata_file.as_deref().and_then(read) {
            // (as a header, which is between two lines of its own)
            let body = text.trim();
            let body = body.strip_prefix("---").unwrap_or(body);
            let body = (body.strip_suffix("---").or(body.strip_suffix("..."))).unwrap_or(body);
            let head = format!("---\n{}\n---\n", body.trim());
            let mut all = pandadown::parse_with(&head, &Options::new(extensions)).meta;
            for key in ["xref", "amsthm"] {
                if let Some(value) = all.remove(key) {
                    meta.insert(key.into(), value);
                }
            }
        }
        Some(Numbers { always, meta })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{default_extensions, render_note};

    #[test]
    fn a_site_numbers_its_notes() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir_all(at("site/deep")).unwrap();
        std::fs::write(at("site/deep/a.md"), "x\n").unwrap();
        std::fs::write(at("b.md"), "x\n").unwrap();
        let library = Library::open(dir.path()).unwrap();
        let ext = default_extensions();
        let meta = |config: &str, note: &str, text: &str| {
            std::fs::write(at("site/parasite.toml"), config).unwrap();
            let file = library.root().join(note);
            let numbers = Numbers::of(&library, &file, ext);
            render_note(text, ext, numbers.as_ref(), &[], None)
                .filtered
                .map_or(String::new(), |f| f.meta + ";")
        };
        let figure = "![A](a.png){#fig:a}\n\n@fig:a\n";
        let inside = "site/deep/a.md";
        let marked = |meta: String| !meta.is_empty();
        for filter in [
            "[read]\nfilters = [{ builtin = \"pandoc-xref\" }]\n",
            "[read]\nfilters = [{ external = \"pandoc-xref\" }]\n",
            "[profiles.html]\nfilters = [{ wasm = \"filters/pandoc-xref.wasm\" }]\n",
        ] {
            assert!(marked(meta(filter, inside, figure)));
            assert!(!marked(meta(filter, "b.md", figure)));
            // the note's own word is over the site's
            let off = format!("---\nxref: false\n---\n\n{figure}");
            assert!(!marked(meta(filter, inside, &off)));
        }
        for other in [
            "",
            "[read",
            "[read]\nfilters = [{ external = \"pandoc-crossref\" }]\n",
        ] {
            assert!(!marked(meta(other, inside, figure)));
        }
        // the site's settings, and those of the header in their place
        let config =
            "[read]\nmetadata-file = \"meta.yaml\"\nfilters = [{ external = \"pandoc-xref\" }]\n";
        for text in [
            "xref: {within: section}\n",
            "---\nxref: {within: section}\n...\n",
        ] {
            std::fs::write(at("site/meta.yaml"), text).unwrap();
            assert!(meta(config, inside, figure).contains("\"within\""));
            let own = format!("---\nxref: true\n---\n\n{figure}");
            assert!(!meta(config, inside, &own).contains("\"within\""));
        }
        // a file outside the library is not read
        let out = config.replace("meta.yaml", "../../meta.yaml");
        assert!(!meta(&out, inside, figure).contains("\"within\""));
    }
}
