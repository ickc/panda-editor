//! A para site kept built (DESIGN, "The Site view", "The whole site"): the
//! site opened at once, for the open note's page from its text now, and
//! built behind it into a folder of its cache, for the pages and files that
//! only a whole build makes (listings, tags, sidebars, feeds, search).
//! Shared by the worker (`bin/panda-site.rs`) and the App Store build
//! (`store.rs`).
//!
//! A build opens the site anew and takes the old one's place when it ends:
//! para's previews then have the new build's records, none of them ever
//! waits for a build, and a build that changed nothing costs an opening
//! and a walk (20 to 400 ms on the largest sites measured).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use panda_core::paths;
use parasite::{Options, Resource, Site, Trust};

pub struct Whole {
    root: PathBuf,
    trust: Trust,
    options: Options,
    /// The site as opened, or as built last.
    now: RwLock<Arc<Site>>,
    /// Built since it was opened: the output is this trust's, and as new as
    /// the last build. Before, whatever an earlier run left there is not
    /// served.
    built: AtomicBool,
    /// One build at a time.
    building: Mutex<()>,
}

/// What a build did.
pub struct Built {
    /// Whether an output was written.
    pub changed: bool,
    /// What could not be built, in para's words; the rest was.
    pub failed: Option<String>,
}

impl Whole {
    /// The site in `root`, its cache and its output folders of `cache`.
    pub fn open(
        root: PathBuf,
        trust: Trust,
        cache: &Path,
        options: Options,
    ) -> Result<Whole, String> {
        let options = Options {
            output: Some(cache.join("output")),
            cache: Some(cache.join("cache")),
            ..options
        };
        let site = Site::open(&root, trust, options.clone()).map_err(|e| e.to_string())?;
        Ok(Whole {
            root,
            trust,
            options,
            now: RwLock::new(Arc::new(site)),
            built: AtomicBool::new(false),
            building: Mutex::new(()),
        })
    }

    /// The site as it is now.
    pub fn site(&self) -> Arc<Site> {
        self.now.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Builds what is out of date. A page that fails stops no other: the
    /// site is as built as it could be either way.
    pub fn build(&self) -> Result<Built, String> {
        let _one = self.building.lock().unwrap_or_else(|e| e.into_inner());
        let mut site =
            Site::open(&self.root, self.trust, self.options.clone()).map_err(|e| e.to_string())?;
        let (changed, failed) = match site.build() {
            Ok(s) => (s.write + s.search + s.derivatives > 0, None),
            // (what was written is not said with an error)
            Err(e) => (true, Some(e.to_string())),
        };
        *self.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(site);
        self.built.store(true, Ordering::SeqCst);
        Ok(Built { changed, failed })
    }

    /// What `url` is: para's answer, else the file the build made there.
    pub fn resource(&self, url: &str) -> Option<Resource> {
        self.site()
            .resource(url)
            .or_else(|| self.output(url).map(Resource::File))
    }

    /// The file the build made at `url` (a folder's is its `index.html`),
    /// within the output, links resolved.
    pub fn output(&self, url: &str) -> Option<PathBuf> {
        if !self.built.load(Ordering::SeqCst) {
            return None;
        }
        let names = url.strip_suffix('/').unwrap_or(url);
        if !names.is_empty()
            && (names
                .split("/")
                .any(|n| matches!(n, "" | "." | "..") || !paths::nameable(n)))
        {
            return None;
        }
        let root = paths::real(self.options.output.as_ref()?).ok()?;
        let at = paths::real_in(&root, &root.join(names)).ok()?;
        let file = match at.is_dir() {
            true => paths::real_in(&root, &at.join("index.html")).ok()?,
            false => at,
        };
        (file.starts_with(&root) && file.is_file()).then_some(file)
    }
}
