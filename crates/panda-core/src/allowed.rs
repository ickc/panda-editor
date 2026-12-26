//! Which plugins may run on this device (DESIGN.md, "Plugins"): a list of
//! packages' digests in the data folder, `DATA/plugins.json`, for all its
//! libraries, kept and doubted as the list of trusted libraries is
//! (`trust.rs`): one that others may write, or that cannot be read, allows
//! nothing.
//!
//! What the person adds in Panda is allowed by that; what came with a
//! library is not, until they say so. A new version is another digest.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::trust::{lock_mine, read_mine, write_mine};

pub const ALLOWED_FILE: &str = "plugins.json";
const LOCK_FILE: &str = "plugins.lock";

/// The most kept: past it the oldest are dropped (not allowed again, the
/// safe way).
pub const PLUGINS_MAX: usize = 2000;

/// A package, by the SHA-256 of its file in lower-case hexadecimal; its name
/// and version are for a person who reads the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    pub sha256: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    allowed: Vec<Allowed>,
}

fn read(data: &Path) -> Result<List, String> {
    let Some(bytes) = read_mine(&data.join(ALLOWED_FILE))? else {
        return Ok(List::default());
    };
    let list: List =
        serde_json::from_slice(&bytes).map_err(|e| format!("it is not a list of plugins ({e})"))?;
    if list.allowed.len() > PLUGINS_MAX {
        return Err(format!("it holds more than {PLUGINS_MAX} plugins"));
    }
    Ok(list)
}

/// The digests allowed, or why the list is not believed, in a sentence.
pub fn all(data: &Path) -> Result<Vec<String>, String> {
    match read(data) {
        Ok(list) => Ok(list.allowed.into_iter().map(|a| a.sha256).collect()),
        Err(why) => Err(format!(
            "The list of allowed plugins ({}) is not used: {why}. No plugin runs until it is \
             allowed again.",
            data.join(ALLOWED_FILE).display()
        )),
    }
}

/// Allows `plugins` on this device, or no longer (`allowed` false). A list
/// that could not be believed is replaced.
pub fn set(data: &Path, plugins: &[Allowed], allowed: bool) -> io::Result<()> {
    let _lock = lock_mine(data, LOCK_FILE)?;
    let mut list = read(data).unwrap_or_default();
    list.allowed
        .retain(|a| plugins.iter().all(|p| p.sha256 != a.sha256));
    if allowed {
        list.allowed.extend_from_slice(plugins);
        let over = list.allowed.len().saturating_sub(PLUGINS_MAX);
        list.allowed.drain(..over);
    }
    let bytes = serde_json::to_vec_pretty(&list).map_err(io::Error::other)?;
    write_mine(&data.join(ALLOWED_FILE), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(c: char) -> Allowed {
        Allowed {
            sha256: c.to_string().repeat(64),
            name: format!("plugin-{c}"),
            version: "1.0".into(),
        }
    }

    #[test]
    fn allowed_and_no_longer() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        assert_eq!(all(&data).unwrap(), Vec::<String>::new());
        set(&data, &[plugin('a'), plugin('b')], true).unwrap();
        set(&data, &[plugin('a')], true).unwrap();
        assert_eq!(
            all(&data).unwrap(),
            [plugin('b').sha256, plugin('a').sha256]
        );
        set(&data, &[plugin('b')], false).unwrap();
        assert_eq!(all(&data).unwrap(), [plugin('a').sha256]);
    }

    #[test]
    fn a_damaged_list_allows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(ALLOWED_FILE);
        set(dir.path(), &[plugin('a')], true).unwrap();
        for bad in ["", "[]", "{\"allowed\": 1}"] {
            std::fs::write(&file, bad).unwrap();
            assert!(
                all(dir.path()).unwrap_err().contains("No plugin runs"),
                "{bad}"
            );
        }
        set(dir.path(), &[plugin('b')], true).unwrap();
        assert_eq!(all(dir.path()).unwrap(), [plugin('b').sha256]);
    }

    #[cfg(unix)]
    #[test]
    fn a_list_that_others_may_write_allows_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        set(dir.path(), &[plugin('a')], true).unwrap();
        let file = dir.path().join(ALLOWED_FILE);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(all(dir.path()).is_err());
    }
}
