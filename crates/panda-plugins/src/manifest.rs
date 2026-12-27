//! `.panda/pixi.toml`. Panda reads any that pixi would, as far as it needs
//! it, and writes only one as simple as its own: one with more in it is
//! pixi's to change.

use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::{CHANNEL, PLATFORM};

/// The largest that is read, in bytes.
pub const MAX: usize = 256 << 10;

/// What an environment asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The channels' addresses, in their order, without a last `/`.
    pub channels: Vec<String>,
    /// Each package asked for, by its name, with the versions that will do.
    pub wants: Vec<(String, String)>,
    /// Why Panda does not change it: what it has that Panda's own has not.
    pub foreign: Option<String>,
}

/// Whether `name` is one a conda package can have.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
        })
        && !name.starts_with(['.', '-'])
}

fn parse(text: &str) -> Result<DocumentMut, String> {
    if text.len() > MAX {
        return Err("pixi.toml: too large".into());
    }
    text.parse().map_err(|e: toml_edit::TomlError| {
        let line = e.span().map_or(1, |s| {
            text[..s.start.min(text.len())].lines().count().max(1)
        });
        format!("pixi.toml, line {line}: {}", e.message())
    })
}

fn strings(item: Option<&Item>) -> Option<Vec<String>> {
    item?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(String::from))
        .collect()
}

impl Manifest {
    pub fn read(text: &str) -> Result<Self, String> {
        let doc = parse(text)?;
        let mut foreign = None;
        let mut odd = |what: String| {
            foreign.get_or_insert(what);
        };
        for (key, _) in doc.iter() {
            if !matches!(key, "workspace" | "project" | "dependencies") {
                odd(format!("[{key}]"));
            }
        }
        let workspace = doc
            .get("workspace")
            .or_else(|| doc.get("project"))
            .and_then(Item::as_table_like)
            .ok_or("pixi.toml: no [workspace]")?;
        for (key, _) in workspace.iter() {
            if !matches!(
                key,
                "name" | "channels" | "platforms" | "version" | "description"
            ) {
                odd(format!("“{key}” in [workspace]"));
            }
        }
        let platforms = strings(workspace.get("platforms"))
            .ok_or("pixi.toml: “platforms” is no list of names")?;
        if !platforms.iter().any(|p| p == PLATFORM) {
            return Err(format!("pixi.toml: “platforms” is without {PLATFORM}"));
        }
        if platforms.len() > 1 {
            odd("more than one platform".into());
        }
        let mut channels = Vec::new();
        for c in strings(workspace.get("channels"))
            .ok_or("pixi.toml: “channels” is no list of addresses")?
        {
            // (a name alone is a channel of anaconda.org's, as pixi has it)
            let c = match c.contains("://") {
                true => c.trim_end_matches('/').to_string(),
                false => format!("https://conda.anaconda.org/{}", c.trim_matches('/')),
            };
            if !c.starts_with("https://") {
                return Err(format!(
                    "pixi.toml: the channel {c} is not at an https address"
                ));
            }
            channels.push(c);
        }
        let mut wants = Vec::new();
        if let Some(d) = doc.get("dependencies") {
            let d = d
                .as_table_like()
                .ok_or("pixi.toml: “dependencies” is no table")?;
            for (name, spec) in d.iter() {
                if !is_name(name) {
                    return Err(format!("pixi.toml: “{name}” is no package’s name"));
                }
                match (spec.as_str(), spec.as_table_like()) {
                    (Some(s), _) => wants.push((name.into(), s.into())),
                    (None, Some(t)) => {
                        odd(format!("how {name} is asked for"));
                        let version = t.get("version").and_then(Item::as_str).unwrap_or("*");
                        wants.push((name.into(), version.into()));
                    }
                    _ => return Err(format!("pixi.toml: {name} has no version")),
                }
            }
        }
        Ok(Self {
            channels,
            wants,
            foreign,
        })
    }
}

/// `text` with the package `name` asked for, in versions that match
/// `spec`; `None`: there is no `pixi.toml` yet.
pub fn with(text: Option<&str>, name: &str, spec: &str) -> Result<String, String> {
    if !is_name(name) {
        return Err(format!("“{name}” is no package’s name"));
    }
    let mut doc = match text {
        Some(text) => ours(text)?,
        None => {
            let mut workspace = Table::new();
            workspace["name"] = value("panda-plugins");
            workspace["channels"] = value(Array::from_iter([CHANNEL]));
            workspace["platforms"] = value(Array::from_iter([PLATFORM]));
            let mut doc = DocumentMut::new();
            doc["workspace"] = Item::Table(workspace);
            doc.decor_mut().set_prefix(
                "# The plugins of this library, for Panda. pixi reads this file and\n# pixi.lock too: https://pixi.sh\n\n",
            );
            doc
        }
    };
    if doc.get("dependencies").is_none() {
        doc["dependencies"] = Item::Table(Table::new());
    }
    doc["dependencies"][name] = value(spec);
    Ok(doc.to_string())
}

/// `text` without the package `name`.
pub fn without(text: &str, name: &str) -> Result<String, String> {
    let mut doc = ours(text)?;
    if let Some(d) = doc
        .get_mut("dependencies")
        .and_then(Item::as_table_like_mut)
    {
        d.remove(name);
    }
    Ok(doc.to_string())
}

fn ours(text: &str) -> Result<DocumentMut, String> {
    match Manifest::read(text)?.foreign {
        Some(what) => Err(format!(
            "pixi.toml has {what}, which Panda does not change: use pixi"
        )),
        None => parse(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_changed_and_read_back() {
        let one = with(None, "list-table", "*").unwrap();
        assert_eq!(
            one,
            "# The plugins of this library, for Panda. pixi reads this file and\n# pixi.lock too: https://pixi.sh\n\n\
             [workspace]\nname = \"panda-plugins\"\nchannels = [\"https://prefix.dev/pandoc-forge\"]\nplatforms = [\"wasi-wasm32\"]\n\n\
             [dependencies]\nlist-table = \"*\"\n"
        );
        let two = with(Some(&one), "amsthm", ">=3,<4").unwrap();
        let read = Manifest::read(&two).unwrap();
        assert_eq!(read.channels, [CHANNEL]);
        assert_eq!(
            read.wants,
            [
                ("list-table".into(), "*".into()),
                ("amsthm".into(), ">=3,<4".into())
            ]
        );
        assert_eq!(read.foreign, None);
        assert_eq!(without(&two, "amsthm").unwrap(), one);
    }

    #[test]
    fn a_persons_words_stay() {
        let text = "# mine\n[workspace] # here\nchannels = ['https://prefix.dev/pandoc-forge/']\nplatforms = ['wasi-wasm32']\n\n[dependencies]\n# why\na = \"1.*\" # pinned\n";
        let more = with(Some(text), "b", "*").unwrap();
        assert_eq!(more, format!("{text}b = \"*\"\n"));
        assert_eq!(without(&more, "b").unwrap(), text);
    }

    #[test]
    fn what_pixi_has_more_of_is_read_and_not_changed() {
        let base = "[workspace]\nchannels = ['conda-forge']\nplatforms = ['wasi-wasm32']\n";
        assert_eq!(
            Manifest::read(base).unwrap().channels,
            ["https://conda.anaconda.org/conda-forge"]
        );
        for more in [
            "[tasks]\na = 'b'\n",
            "[dependencies]\na = { version = '1', channel = 'x' }\n",
        ] {
            let text = format!("{base}{more}");
            assert!(Manifest::read(&text).unwrap().foreign.is_some(), "{more}");
            assert!(
                with(Some(&text), "b", "*")
                    .unwrap_err()
                    .contains("use pixi")
            );
        }
        let two = base.replace("['wasi-wasm32']", "['linux-64', 'wasi-wasm32']");
        assert!(Manifest::read(&two).unwrap().foreign.is_some());
    }

    #[test]
    fn what_cannot_be_read_says_why() {
        for (text, why) in [
            ("[workspace", "line 1"),
            ("a = 1", "no [workspace]"),
            (
                "[workspace]\nchannels = []\nplatforms = ['linux-64']",
                "without wasi-wasm32",
            ),
            (
                "[workspace]\nchannels = ['http://x']\nplatforms = ['wasi-wasm32']",
                "not at an https",
            ),
            (
                "[workspace]\nchannels = ['file:///etc']\nplatforms = ['wasi-wasm32']",
                "not at an https",
            ),
            (
                "[workspace]\nchannels = 1\nplatforms = ['wasi-wasm32']",
                "channels",
            ),
            (
                "[workspace]\nchannels = []\nplatforms = ['wasi-wasm32']\n[dependencies]\n'../x' = '*'",
                "no package’s name",
            ),
            (
                "[workspace]\nchannels = []\nplatforms = ['wasi-wasm32']\n[dependencies]\nx = 1",
                "no version",
            ),
        ] {
            let e = Manifest::read(text).unwrap_err();
            assert!(e.contains(why), "{text}: {e}");
        }
        assert!(with(None, "a b", "*").is_err());
    }
}
