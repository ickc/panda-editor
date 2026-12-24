//! A trusted site's environment (DESIGN, "The Site view", "A site's
//! environment"): the pixi environment of the site's folder, or of the
//! nearest folder above it within the library, whose programs
//! (`pandoc-crossref`, `pantable`, `pdf2svg`, `typst`) the site's own build
//! finds on its `PATH` when it runs inside `pixi run`. Found by reading
//! files, never by running pixi; never installed or fetched by Panda; used
//! by a trusted library's worker only (a restricted library's programs are
//! the library's code). Plain `std` and `toml`: the worker
//! (`src/bin/panda-site.rs`) compiles this file as its own, and hands what
//! it finds to para as `parasite::Programs`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use panda_core::paths::real;

/// What was found for a site.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// No pixi manifest at or above the site, within the library.
    None,
    /// A manifest whose default environment is installed: the
    /// environment's folder (its prefix), links resolved (a detached
    /// environment is reached through the link pixi leaves at
    /// `.pixi/envs`).
    Installed(PathBuf),
    /// A manifest whose default environment is not installed: the folder
    /// to run `pixi install` in.
    NotInstalled(PathBuf),
}

/// The most of a `pyproject.toml` read to see whether it has a pixi table.
const PYPROJECT_MAX: u64 = 1 << 20;

/// The environment of the site in `site`, a folder of `library` (both as
/// the worker has them): the nearest folder from `site` up to `library`
/// that has a pixi manifest decides, as pixi itself finds the manifest
/// from the folder it runs in.
pub fn find(library: &Path, site: &Path) -> Found {
    let Ok(rel) = site.strip_prefix(library) else {
        return Found::None;
    };
    let mut dir = Some(rel);
    while let Some(d) = dir {
        let folder = library.join(d);
        if manifest(&folder) {
            let prefix = folder.join(".pixi").join("envs").join("default");
            // (pixi writes `conda-meta/pixi` when it has installed it)
            return match prefix.join("conda-meta").join("pixi").is_file() {
                true => Found::Installed(real(&prefix).unwrap_or(prefix)),
                false => Found::NotInstalled(folder),
            };
        }
        dir = d.parent();
    }
    Found::None
}

/// Whether `dir` has a pixi manifest: `pixi.toml`, or a `pyproject.toml`
/// with a `[tool.pixi]` table.
fn manifest(dir: &Path) -> bool {
    if dir.join("pixi.toml").is_file() {
        return true;
    }
    let py = dir.join("pyproject.toml");
    let Ok(meta) = std::fs::metadata(&py) else {
        return false;
    };
    if !meta.is_file() || meta.len() > PYPROJECT_MAX {
        return false;
    }
    std::fs::read_to_string(&py)
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .and_then(|t| t.get("tool")?.get("pixi").map(toml::Value::is_table))
        .unwrap_or(false)
}

/// The most of one of an environment's `env_vars.d` files read.
const ENV_VARS_MAX: u64 = 1 << 16;

/// The folders put first on the `PATH` of the programs a site's build
/// starts, for the environment in `prefix` (a conda environment's
/// layout), and the variables they are given: `CONDA_PREFIX`, which
/// conda's own programs and Python's packages read to find their
/// environment, and the variables its packages declare as data in
/// `etc/conda/env_vars.d/*.json` (Typst's `TYPST_PACKAGE_PATH` and
/// `TYPST_FONT_PATHS`), in the files' order, as conda's activation sets
/// them. Nothing of the environment's activation scripts
/// (`activate.d/*.sh`) is run (DESIGN: what that leaves out).
pub fn programs(prefix: &Path) -> (Vec<PathBuf>, Vec<(OsString, OsString)>) {
    #[cfg(windows)]
    let path = vec![
        prefix.to_path_buf(),
        prefix.join("Library").join("bin"),
        prefix.join("Scripts"),
    ];
    #[cfg(not(windows))]
    let path = vec![prefix.join("bin")];
    let mut env = vec![("CONDA_PREFIX".into(), prefix.as_os_str().to_owned())];
    let dir = prefix.join("etc").join("conda").join("env_vars.d");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    for f in files {
        let small = std::fs::metadata(&f).is_ok_and(|m| m.is_file() && m.len() <= ENV_VARS_MAX);
        let Some(vars) = small
            .then(|| std::fs::read(&f).ok())
            .flatten()
            .and_then(|b| serde_json::from_slice::<serde_json::Map<_, _>>(&b).ok())
        else {
            continue;
        };
        for (k, v) in vars {
            // (Windows has one variable by all its spellings)
            let is_path = k == "PATH" || cfg!(windows) && k.eq_ignore_ascii_case("PATH");
            if let (Some(v), false) = (v.as_str(), k.is_empty() || is_path || k.contains('=')) {
                env.push((k.into(), v.into()));
            }
        }
    }
    (path, env)
}

/// What the Site view says, once per opening, of an environment that is
/// not installed.
pub fn not_installed(folder: &Path) -> String {
    format!(
        "This site has a pixi environment that is not installed, so its programs (filters, \
         pdf2svg) are looked for on Panda’s own PATH: run `pixi install` in {}.",
        folder.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn installed(at: &Path) {
        fs::create_dir_all(at.join(".pixi/envs/default/conda-meta")).unwrap();
        fs::write(at.join(".pixi/envs/default/conda-meta/pixi"), "{}").unwrap();
    }

    #[test]
    fn the_nearest_manifest_within_the_library_decides() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = panda_core::paths::real(tmp.path()).unwrap().join("lib");
        let site = lib.join("a/site");
        fs::create_dir_all(&site).unwrap();
        // nothing: none
        assert_eq!(find(&lib, &site), Found::None);
        // a manifest above the library is not the library's
        fs::write(tmp.path().join("pixi.toml"), "").unwrap();
        installed(tmp.path());
        assert_eq!(find(&lib, &site), Found::None);
        // the library's own, not installed
        fs::write(lib.join("pixi.toml"), "").unwrap();
        assert_eq!(find(&lib, &site), Found::NotInstalled(lib.clone()));
        // installed
        installed(&lib);
        let prefix = lib.join(".pixi/envs/default");
        assert_eq!(find(&lib, &site), Found::Installed(prefix.clone()));
        // the site's own manifest is nearer, and not installed: it decides
        fs::write(site.join("pixi.toml"), "").unwrap();
        assert_eq!(find(&lib, &site), Found::NotInstalled(site.clone()));
        installed(&site);
        assert_eq!(
            find(&lib, &site),
            Found::Installed(site.join(".pixi/envs/default"))
        );
        // a site outside the library: none
        assert_eq!(find(&lib, tmp.path()), Found::None);
    }

    #[test]
    fn a_pyproject_counts_with_a_pixi_table_only() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = panda_core::paths::real(tmp.path()).unwrap();
        installed(&lib);
        fs::write(lib.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap();
        assert_eq!(find(&lib, &lib), Found::None);
        fs::write(lib.join("pyproject.toml"), "[tool.ruff]\nline-length = 9\n").unwrap();
        assert_eq!(find(&lib, &lib), Found::None);
        fs::write(lib.join("pyproject.toml"), "not toml [").unwrap();
        assert_eq!(find(&lib, &lib), Found::None);
        fs::write(
            lib.join("pyproject.toml"),
            "[project]\nname = \"x\"\n\n[tool.pixi.workspace]\nchannels = []\n",
        )
        .unwrap();
        assert_eq!(
            find(&lib, &lib),
            Found::Installed(lib.join(".pixi/envs/default"))
        );
    }

    /// A detached environment (pixi's `detached-environments`): pixi
    /// leaves `.pixi/envs` a link to where it put it (seen with pixi
    /// 0.84.2), which is followed.
    #[test]
    fn a_detached_environment_is_found_through_pixis_link() {
        let tmp = tempfile::tempdir().unwrap();
        let root = panda_core::paths::real(tmp.path()).unwrap();
        let lib = root.join("lib");
        let away = root.join("cache/envs/lib-123/envs");
        fs::create_dir_all(away.join("default/conda-meta")).unwrap();
        fs::write(away.join("default/conda-meta/pixi"), "{}").unwrap();
        fs::create_dir_all(lib.join(".pixi")).unwrap();
        fs::write(lib.join("pixi.toml"), "").unwrap();
        crate::test_system::symlink(&away, lib.join(".pixi/envs"));
        assert_eq!(find(&lib, &lib), Found::Installed(away.join("default")));
        let (path, env) = programs(&away.join("default"));
        assert_eq!(
            path[0],
            match cfg!(windows) {
                true => away.join("default"),
                false => away.join("default/bin"),
            }
        );
        assert_eq!(env[0].0, "CONDA_PREFIX");
    }

    /// The variables an environment's packages declare as data
    /// (`etc/conda/env_vars.d/*.json`), in the files' order; a file that is
    /// not such a map, a value that is not text and `PATH` left out.
    #[test]
    fn the_variables_an_environment_declares_are_given() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("etc/conda/env_vars.d");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("b.json"), r#"{"B": "2", "A": "later"}"#).unwrap();
        fs::write(
            d.join("a.json"),
            r#"{"A": "1", "PATH": "/x", "N": 3, "": "e"}"#,
        )
        .unwrap();
        fs::write(d.join("c.json"), "[1]").unwrap();
        fs::write(d.join("d.sh"), "export X=1").unwrap();
        let (_, env) = programs(tmp.path());
        let env: Vec<(String, String)> = env
            .into_iter()
            .skip(1)
            .map(|(k, v)| (k.into_string().unwrap(), v.into_string().unwrap()))
            .collect();
        let want = [("A", "1"), ("A", "later"), ("B", "2")];
        assert_eq!(
            env,
            want.map(|(k, v)| (k.to_string(), v.to_string())).to_vec()
        );
    }
}
