//! `.panda/pixi.lock`: which packages the library's environment is, as
//! pixi writes it, resolved by the solver that pixi uses.

use std::path::Path;
use std::time::Duration;

use rattler_conda_types::{
    Channel, ChannelConfig, MatchSpec, Matches, PackageRecord, ParseStrictness, RepoData,
    RepoDataRecord, Subdir,
};
use rattler_lock::{LockFile, PlatformData, PlatformName, UrlOrPath};
use rattler_solve::{ChannelPriority, SolverImpl, SolverTask, resolvo::Solver};

use crate::manifest::Manifest;
use crate::store::{Sha, hex};
use crate::{API, PLATFORM};

/// The largest lock file and channel index read, in bytes.
pub const MAX: usize = 1 << 20;
pub const INDEX_MAX: usize = 64 << 20;
/// The longest the solver may think.
const SOLVE_TIME: Duration = Duration::from_secs(10);

/// A package of a library's environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub name: String,
    pub version: String,
    pub build: String,
    /// Where it is fetched from, an https address.
    pub url: String,
    pub sha: Sha,
}

/// An environment as its lock file has it.
pub struct Lock {
    records: Vec<RepoDataRecord>,
}

/// A channel's index of `noarch` packages (its `repodata.json`).
pub struct Index {
    records: Vec<RepoDataRecord>,
}

/// Where a channel's index is.
pub fn index_url(channel: &str) -> String {
    format!("{channel}/noarch/repodata.json")
}

impl Index {
    pub fn read(channel: &str, json: &[u8]) -> Result<Self, String> {
        let bad = |e: &dyn std::fmt::Display| format!("the index of {channel}: {e}");
        if json.len() > INDEX_MAX {
            return Err(bad(&"too large"));
        }
        let from = Channel::from_str(channel, &ChannelConfig::default_with_root_dir("/".into()))
            .map_err(|e| bad(&e))?;
        let data: RepoData = serde_json::from_slice(json).map_err(|e| bad(&e))?;
        let mut records = data.into_repo_data_records(&from);
        // (what could not be fetched or checked cannot be chosen)
        records.retain(|r| r.url.scheme() == "https" && r.package_record.sha256.is_some());
        Ok(Self { records })
    }
}

fn spec(name: &str, versions: &str) -> Result<MatchSpec, String> {
    // (by itself, so that no version makes another package of it)
    MatchSpec::from_str(&format!("{name} {versions}"), ParseStrictness::Lenient)
        .map_err(|e| format!("{name} {versions}: {e}"))
}

/// The versions of [`API`] that `api`, such as `1.24`, stands for.
fn api_spec(api: &str) -> Result<MatchSpec, String> {
    spec(API, &format!("{api}.*"))
}

fn locked(record: &PackageRecord, url: String) -> Option<Locked> {
    Some(Locked {
        name: record.name.as_normalized().into(),
        version: record.version.to_string(),
        build: record.build.to_string(),
        url,
        sha: Sha::parse(&hex(record.sha256.as_ref()?))?,
    })
}

impl Lock {
    pub fn read(text: &str) -> Result<Self, String> {
        let bad = |e: &dyn std::fmt::Display| format!("pixi.lock: {e}");
        if text.len() > MAX {
            return Err(bad(&"too large"));
        }
        let file = LockFile::from_str_with_base_directory(text, None).map_err(|e| bad(&e))?;
        let env = file
            .default_environment()
            .ok_or_else(|| bad(&"no default environment"))?;
        let platform = file
            .platform(PLATFORM)
            .ok_or_else(|| bad(&format!("nothing for {PLATFORM}")))?;
        let mut records = Vec::new();
        for p in env.packages(platform).into_iter().flatten() {
            let Some(p) = p.as_binary_conda() else {
                return Err(bad(&format!("{} is no conda package", p.name())));
            };
            let name = p.package_record.name.as_normalized();
            let UrlOrPath::Url(url) = &p.location else {
                return Err(bad(&format!("{name} is a file’s path")));
            };
            if url.scheme() != "https" {
                return Err(bad(&format!("{name} is not at an https address")));
            }
            if p.package_record.sha256.is_none() {
                return Err(bad(&format!("{name} has no sha256")));
            }
            records.push(RepoDataRecord {
                package_record: p.package_record.clone(),
                identifier: p.file_name.clone(),
                url: url.clone(),
                channel: p.channel.as_ref().map(|c| c.to_string()),
            });
        }
        Ok(Self { records })
    }

    /// As pixi writes it.
    pub fn write(&self, manifest: &Manifest) -> Result<String, String> {
        let bad = |e: &dyn std::fmt::Display| format!("pixi.lock: {e}");
        let platform = PlatformData {
            name: PlatformName::try_from(PLATFORM).map_err(|e| bad(&e))?,
            subdir: PLATFORM.parse::<Subdir>().map_err(|e| bad(&e))?,
            virtual_packages: Vec::new(),
        };
        let mut file = LockFile::builder()
            .with_platforms(vec![platform])
            .map_err(|e| bad(&e))?
            .with_channels("default", manifest.channels.iter().map(|c| format!("{c}/")));
        for r in &self.records {
            file.add_conda_package("default", PLATFORM, r.clone().into())
                .map_err(|e| bad(&e))?;
        }
        file.finish().render_to_string().map_err(|e| bad(&e))
    }

    /// The packages, by their names.
    pub fn packages(&self) -> Vec<Locked> {
        let mut out: Vec<Locked> = self
            .records
            .iter()
            .filter_map(|r| locked(&r.package_record, r.url.to_string()))
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Whether this is what `manifest` asks for, and for a Panda whose
    /// documents are of the version `api`; else why not. Nothing is
    /// fetched for it: a lock file from elsewhere is held to the same as
    /// one made here.
    pub fn agrees(&self, manifest: &Manifest, api: &str) -> Result<(), String> {
        let find = |name: &str| {
            self.records
                .iter()
                .find(|r| r.package_record.name.as_normalized() == name)
        };
        for (name, versions) in &manifest.wants {
            let r = find(name).ok_or_else(|| format!("{name} is not in pixi.lock"))?;
            if !spec(name, versions)?.matches(&r.package_record) {
                return Err(format!(
                    "pixi.lock has {name} {}, and pixi.toml asks for {versions}",
                    r.package_record.version
                ));
            }
        }
        if let Some(r) = find(API)
            && !api_spec(api)?.matches(&r.package_record)
        {
            return Err(format!(
                "these plugins are for documents of version {}, and this Panda’s are {api}",
                r.package_record.version
            ));
        }
        for r in &self.records {
            let p = &r.package_record;
            for (what, needed) in p
                .depends
                .iter()
                .map(|d| (d, true))
                .chain(p.constrains.iter().map(|d| (d, false)))
            {
                let s = MatchSpec::from_str(what, ParseStrictness::Lenient)
                    .map_err(|e| format!("{}: {what}: {e}", p.name.as_normalized()))?;
                let name = what
                    .split([' ', '=', '<', '>', '!', '~', '['])
                    .next()
                    .unwrap_or("");
                // (conda's `__unix` and such: a system's, which this has not)
                match find(&name.to_ascii_lowercase()) {
                    Some(r) if s.matches(&r.package_record) => {}
                    None if !needed => {}
                    _ => {
                        return Err(format!(
                            "{} needs {what}, which pixi.lock has not",
                            p.name.as_normalized()
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// The packages for `manifest`, from its channels' `indexes` in their
/// order, for documents of the version `api`. What `before` has stays as
/// it is where it can, so that adding one plugin does not raise the
/// others; `None` raises all to the newest.
pub fn resolve(
    manifest: &Manifest,
    indexes: &[Index],
    before: Option<&Lock>,
    api: &str,
) -> Result<Lock, String> {
    let specs = manifest
        .wants
        .iter()
        .map(|(name, versions)| spec(name, versions))
        .collect::<Result<Vec<_>, _>>()?;
    let mut task: SolverTask<_> = indexes.iter().map(|i| &i.records).collect();
    task.specs = specs;
    task.constraints = vec![api_spec(api)?];
    task.locked_packages = before
        .map(|l| l.records.iter().collect())
        .unwrap_or_default();
    task.timeout = Some(SOLVE_TIME);
    task.channel_priority = ChannelPriority::Strict;
    let solved = Solver.solve(task).map_err(|e| e.to_string())?;
    Ok(Lock {
        records: solved.records,
    })
}

/// A package that a library could add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub locked: Locked,
}

/// The plugins there are in `indexes`: every package that names the
/// version of the documents it is for, and that can be chosen for this
/// Panda. pandoc's own is no plugin, and what needs Python, or a program,
/// cannot be chosen (`PLATFORM`).
pub fn offers(channels: &[String], indexes: &[Index], api: &str) -> Vec<Offer> {
    let mut names: Vec<&str> = indexes
        .iter()
        .flat_map(|i| &i.records)
        .map(|r| &r.package_record)
        .filter(|p| {
            p.depends
                .iter()
                .any(|d| d.split([' ', '=', '<', '>']).next() == Some(API))
        })
        .map(|p| p.name.as_normalized())
        .filter(|n| crate::manifest::is_name(n) && *n != "pandoc" && !n.ends_with("pandoc-wasm"))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| {
            let alone = Manifest {
                channels: channels.to_vec(),
                wants: vec![(name.into(), "*".into())],
                foreign: None,
            };
            let lock = resolve(&alone, indexes, None, api).ok()?;
            let locked = lock.packages().into_iter().find(|p| p.name == name)?;
            Some(Offer { locked })
        })
        .collect()
}

/// Reads the two files of a library's environment, where it has them.
pub fn read_folder(folder: &Path) -> Result<Option<(Manifest, Option<Lock>)>, String> {
    let read = |name: &str, max: usize| -> Result<Option<String>, String> {
        let path = folder.join(name);
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{name}: {e}")),
            Ok(m) if !m.is_file() => Err(format!("{name}: not a file")),
            Ok(m) if m.len() > max as u64 => Err(format!("{name}: too large")),
            Ok(_) => std::fs::read_to_string(&path)
                .map(Some)
                .map_err(|e| format!("{name}: {e}")),
        }
    };
    let Some(manifest) = read("pixi.toml", crate::manifest::MAX)? else {
        return Ok(None);
    };
    let manifest = Manifest::read(&manifest)?;
    let lock = read("pixi.lock", MAX)?
        .map(|l| Lock::read(&l))
        .transpose()?;
    Ok(Some((manifest, lock)))
}
