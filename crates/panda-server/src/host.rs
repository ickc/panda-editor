//! The library switcher's channel (DESIGN, "The library switcher"): the
//! one way a page asks something of the application around its server.
//! The application gives the server a [`Host`] when it starts it
//! (`Config::host`; `shell::start` and its kin); `panda serve` and `panda
//! open` give none, and the requests are then refused. Since 2026-12-02
//! it also carries what the page's menus say now (`menus`: DESIGN, "Menus
//! that say their state"), names of the menu bar's table only.
//!
//! The rules, kept here whatever the host does:
//!
//! - **The page never sees a library's key.** The host names each library
//!   by a key of its own (a path, a bookmark's number: anything); the page
//!   gets a random token for it instead, made for this run, and the server
//!   gives the host back only keys it listed itself. A token is good while
//!   its library is in the list the host gave last.
//! - **Nothing the page sends reaches the host but a token's key**, and
//!   for the menus, names the menu bar's table has (`menubar::menu_state`).
//!   No address or free text from the page is passed on. For a file's
//!   place (DESIGN, "A file's place on the computer") the page names a note
//!   or a folder of its library, and the host is given the path that the
//!   library made of it once it was checked (`Library::place`).
//! - **Only what the host allows.** A library is forgotten only when the
//!   host said it can be, and never the current one; a switch to the
//!   current library asks nothing of the host.
//! - The requests come only from the server's own page, after `hello`, as
//!   every request does (`ws.rs`, the `Origin` check in `lib.rs`).

use std::collections::HashMap;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use panda_core::protocol::{
    Answer, ErrorCode, FileManager, LibraryKind, LibraryRow, Places, Request,
};
use panda_core::{Library, PathError, settings};

use crate::docs::Refusal;

/// A library as the application lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostLibrary {
    /// The application's own name for it, given back to it by
    /// [`Host::switch`], [`Host::forget`] and [`Host::open_folder`]; never
    /// sent to the page. Unique in a list (a second row of the same key is
    /// left out).
    pub key: String,
    /// What the person calls it: the folder's name, "Drafts", a file's.
    pub name: String,
    /// Where it is, in words for the person ("~/Notes", "On My iPhone ›
    /// Panda"); may be empty.
    pub place: String,
    pub kind: LibraryKind,
    /// The library of the server that asks (one at most: the first).
    pub current: bool,
    /// A window of the application shows it (a small dot; the Mac's).
    pub open: bool,
    /// It may be forgotten (not Panda's own folder). Never the current
    /// one, whatever this says.
    pub forgettable: bool,
}

/// What the application does for the switcher of one server's page. Each
/// call is made on a blocking thread of the server's runtime, never on the
/// async ones; the application answers once it has acted (or failed), and
/// should not wait long for its own main thread (the server stops with a
/// grace of two seconds: `shell::Running::stop`).
pub trait Host: Send + Sync + 'static {
    /// The person's libraries, the current one first, then the others,
    /// most recent first: as many as the application keeps.
    fn libraries(&self) -> Vec<HostLibrary>;
    /// Shows the library of `key` (a key [`Host::libraries`] gave): the
    /// window goes there. `Err`: one sentence for the person saying why it
    /// cannot be reached; the window stays where it is.
    fn switch(&self, key: &str) -> Result<(), String>;
    /// Shows the application's folder picker, opened at the library of
    /// `key` when the person picks one again that could not be reached.
    /// What the person picks is the application's business (it opens it
    /// as File > Open Folder… does). `Err`: one sentence.
    fn open_folder(&self, key: Option<&str>) -> Result<(), String>;
    /// Whether the application opens folders of other computers
    /// ([`Host::open_remote`]). None by default.
    fn has_remote(&self) -> bool {
        false
    }
    /// Asks where to connect, as File > Open Remote… does. `Err`: one
    /// sentence.
    fn open_remote(&self) -> Result<(), String> {
        Err(NO_REMOTE.into())
    }
    /// Takes the library of `key` off the list (its history stays in the
    /// data folder). `Err`: one sentence.
    fn forget(&self, key: &str) -> Result<(), String>;
    /// Whether the application opens the person's settings file
    /// ([`Host::settings`]): the macOS application's.
    fn has_settings(&self) -> bool {
        false
    }
    /// Shows the person's settings file, as Panda > Settings… does.
    fn settings(&self) -> Result<(), String> {
        Err(NO_SETTINGS.into())
    }
    /// Whether the application opens Panda's manual ([`Host::manual`]):
    /// the page offers its command then. None by default.
    fn has_manual(&self) -> bool {
        false
    }
    /// Shows Panda's manual (DESIGN, "The manual"), as Help > Panda Help
    /// does. `Err`: one sentence.
    fn manual(&self) -> Result<(), String> {
        Err(NO_MANUAL.to_string())
    }
    /// The file manager the application shows a file in ([`Host::reveal`]),
    /// where it can: the page then offers that, and to copy a path
    /// ([`Host::copy`]). None by default (a phone's application).
    fn file_manager(&self) -> Option<FileManager> {
        None
    }
    /// Shows `path`, a file or a folder that is there, selected in its
    /// folder in the file manager. Never opens or runs it. `Err`: one
    /// sentence.
    fn reveal(&self, _path: &Path) -> Result<(), String> {
        Err(NO_FILE_MANAGER.to_string())
    }
    /// Puts `text`, a path, on the clipboard. `Err`: one sentence.
    fn copy(&self, _text: &str) -> Result<(), String> {
        Err(NO_FILE_MANAGER.to_string())
    }
    /// Whether the application has menus that say the page's state
    /// (DESIGN, "Menus that say their state"): the page then tells it
    /// ([`Host::menus`]). None by default.
    fn wants_menus(&self) -> bool {
        false
    }
    /// What the page's menus say now: its commands of the menu bar's table
    /// that cannot act, and its switches that are on (every name checked
    /// against the table by the server first: `menubar::menu_state`). Sent
    /// when it changes; nothing to answer.
    fn menus(&self, _state: crate::menubar::MenuState) {}
    /// Shows (`true`) or ends the page that runs pandoc for the Site view
    /// in a build without pandoc of its own (the `site-store` feature:
    /// `engine/` under the server's secret path), in a web view of the
    /// application's that no one sees. Nothing by default (a test opens
    /// the page itself).
    fn engine(&self, _shown: bool) {}
}

/// Why no other computer's folder is opened where the application opens none.
pub const NO_REMOTE: &str = "This Panda opens no folder of another computer.";

/// Why the menus' state is not taken where the application has no menus.
pub const NO_MENUS: &str = "No menus here follow the page.";

/// Why the settings file is not opened where the application does not.
pub const NO_SETTINGS: &str = "Panda opens its settings file in the desktop application only.";

/// Why the manual is not opened where the application has none.
pub const NO_MANUAL: &str = "Panda’s manual opens from the desktop application’s Help menu.";

/// Why a file is not shown in its folder where the application cannot.
pub const NO_FILE_MANAGER: &str = "A file is shown in its folder by the desktop application only.";

/// What the page can do with a file's place (`hello`'s `places`; DESIGN,
/// "A file's place on the computer"): with an application around the
/// server, what that application does; in a browser, whose server may be on
/// another computer, only what needs no more than the page has.
pub(crate) fn places(switcher: Option<&Switcher>) -> Option<Places> {
    match switcher {
        None => Some(Places {
            file_manager: None,
            separator: MAIN_SEPARATOR,
        }),
        Some(s) => s.host.file_manager().map(|manager| Places {
            file_manager: Some(manager),
            separator: manager.separator(),
        }),
    }
}

/// Whether `request` is answered by the application alone
/// ([`Switcher::answer`]), whatever the library.
#[cfg(feature = "remote")]
pub(crate) fn is_the_applications(request: &Request) -> bool {
    matches!(
        request,
        Request::Libraries { .. }
            | Request::Switch { .. }
            | Request::OpenFolder { .. }
            | Request::Forget { .. }
            | Request::SettingsFile { .. }
            | Request::Manual { .. }
            | Request::Menus { .. }
    )
}

/// A row of the list the page was given last.
#[derive(Clone, Debug)]
struct Listed {
    token: String,
    key: String,
    current: bool,
    forgettable: bool,
}

/// The server's side of the switcher: the host, and the tokens of the
/// list it gave last.
pub(crate) struct Switcher {
    host: Arc<dyn Host>,
    listed: Mutex<Vec<Listed>>,
}

/// Why a token names nothing (an old list, or a made-up token).
const GONE: &str = "That library is no longer in the list: open the list again.";

impl Switcher {
    pub(crate) fn new(host: Arc<dyn Host>) -> Switcher {
        Switcher {
            host,
            listed: Mutex::new(Vec::new()),
        }
    }

    /// The host's list, as the page gets it: each library by its token (the
    /// same token for the same key all this run), one current at most, the
    /// current one never forgettable.
    pub(crate) fn list(&self) -> Result<Vec<LibraryRow>, Refusal> {
        let given = self.host.libraries();
        let mut listed = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        let before: HashMap<&str, &str> = listed
            .iter()
            .map(|l| (l.key.as_str(), l.token.as_str()))
            .collect();
        let mut now: Vec<Listed> = Vec::with_capacity(given.len());
        let mut rows = Vec::with_capacity(given.len());
        let mut seen_current = false;
        for l in given {
            if now.iter().any(|n| n.key == l.key) {
                continue;
            }
            let token = match before.get(l.key.as_str()) {
                Some(t) => (*t).to_string(),
                None => settings::random_id().map_err(|e| {
                    (
                        ErrorCode::Io,
                        format!("the list could not be made: no randomness ({e})"),
                    )
                })?,
            };
            let current = l.current && !seen_current;
            seen_current |= current;
            let forgettable = l.forgettable && !current;
            rows.push(LibraryRow {
                token: token.clone(),
                name: l.name,
                place: l.place,
                kind: l.kind,
                current,
                open: l.open,
                forget: forgettable,
            });
            now.push(Listed {
                token,
                key: l.key,
                current,
                forgettable,
            });
        }
        *listed = now;
        Ok(rows)
    }

    /// The row of `token` in the list given last.
    fn find(&self, token: &str) -> Result<Listed, Refusal> {
        self.listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|l| l.token == token)
            .cloned()
            .ok_or_else(|| (ErrorCode::NotFound, GONE.to_string()))
    }

    /// Shows the library of `token`; the current one asks nothing.
    pub(crate) fn switch(&self, token: &str) -> Result<(), Refusal> {
        let row = self.find(token)?;
        if row.current {
            return Ok(());
        }
        self.host
            .switch(&row.key)
            .map_err(|why| (ErrorCode::Unreachable, why))
    }

    /// The folder picker; at the library of `token`, if one is named.
    pub(crate) fn open_folder(&self, token: Option<&str>) -> Result<(), Refusal> {
        let key = token.map(|t| self.find(t)).transpose()?.map(|r| r.key);
        self.host
            .open_folder(key.as_deref())
            .map_err(|why| (ErrorCode::Unreachable, why))
    }

    /// Whether the application opens folders of other computers.
    pub(crate) fn has_remote(&self) -> bool {
        self.host.has_remote()
    }

    /// The application's answer to a request of the page that is its alone
    /// ([`is_the_applications`]): nothing of the library is in it, so the
    /// near end of a library over SSH answers it too.
    pub(crate) fn answer(&self, request: Request) -> Result<Answer, Refusal> {
        let done = |()| Answer::Done {};
        match request {
            Request::Libraries { .. } => {
                self.list().map(|libraries| Answer::Libraries { libraries })
            }
            Request::Switch { library, .. } => self.switch(&library).map(done),
            Request::OpenFolder { remote: true, .. } => self
                .host
                .open_remote()
                .map(done)
                .map_err(|why| (ErrorCode::Unreachable, why)),
            Request::OpenFolder { library, .. } => self.open_folder(library.as_deref()).map(done),
            Request::Forget { library, .. } => self
                .forget(&library)
                .map(|libraries| Answer::Libraries { libraries }),
            Request::SettingsFile { .. } => self.settings().map(done),
            Request::Manual { .. } => self.manual().map(done),
            Request::Menus { off, on, .. } => self.menus(off, on).map(done),
            _ => Err((ErrorCode::BadRequest, "not the application's".to_string())),
        }
    }

    /// Whether the application opens the manual.
    pub(crate) fn has_manual(&self) -> bool {
        self.host.has_manual()
    }

    /// The manual, shown by the application.
    pub(crate) fn manual(&self) -> Result<(), Refusal> {
        if !self.host.has_manual() {
            return Err((ErrorCode::NoLibraries, NO_MANUAL.to_string()));
        }
        self.host.manual().map_err(|why| (ErrorCode::Io, why))
    }

    /// Whether the application opens the person's settings file.
    pub(crate) fn has_settings(&self) -> bool {
        self.host.has_settings()
    }

    /// The settings file, shown by the application.
    pub(crate) fn settings(&self) -> Result<(), Refusal> {
        if !self.host.has_settings() {
            return Err((ErrorCode::NoLibraries, NO_SETTINGS.to_string()));
        }
        self.host.settings().map_err(|why| (ErrorCode::Io, why))
    }

    /// The place of the note or the folder `rel` of `library`, checked,
    /// where the application has a file manager.
    fn place(&self, library: &Library, rel: &str) -> Result<(FileManager, PathBuf), Refusal> {
        let manager = self
            .host
            .file_manager()
            .ok_or_else(|| (ErrorCode::NoLibraries, NO_FILE_MANAGER.to_string()))?;
        let path = library.place(rel).map_err(|e| {
            let why = match &e {
                PathError::NotFound => format!("{rel} is not there any more."),
                e => format!("{rel}: {e}"),
            };
            (e.code(), why)
        })?;
        Ok((manager, path))
    }

    /// The note or the folder `rel` of `library`, shown by the application
    /// in its folder.
    pub(crate) fn reveal(&self, library: &Library, rel: &str) -> Result<(), Refusal> {
        let (_, path) = self.place(library, rel)?;
        self.host.reveal(&path).map_err(|why| (ErrorCode::Io, why))
    }

    /// The path of the note or the folder `rel` of `library`, put on the
    /// clipboard by the application: its path in the library (`relative`)
    /// as the system writes one, or the whole.
    pub(crate) fn copy_path(
        &self,
        library: &Library,
        rel: &str,
        relative: bool,
    ) -> Result<(), Refusal> {
        let (manager, path) = self.place(library, rel)?;
        let text = if relative {
            rel.replace('/', &manager.separator().to_string())
        } else {
            path.to_str()
                .ok_or_else(|| {
                    let why = "The library’s path is not text, so it cannot be copied.";
                    (ErrorCode::Io, why.to_string())
                })?
                .to_string()
        };
        self.host.copy(&text).map_err(|why| (ErrorCode::Io, why))
    }

    /// Whether the application's menus follow the page's state.
    pub(crate) fn wants_menus(&self) -> bool {
        self.host.wants_menus()
    }

    /// What the page's menus say now, told to the application when it has
    /// such menus and every name is one of the table's.
    pub(crate) fn menus(&self, off: Vec<String>, on: Vec<String>) -> Result<(), Refusal> {
        if !self.host.wants_menus() {
            return Err((ErrorCode::NoLibraries, NO_MENUS.to_string()));
        }
        let state =
            crate::menubar::menu_state(off, on).map_err(|why| (ErrorCode::BadRequest, why))?;
        self.host.menus(state);
        Ok(())
    }

    /// Forgets the library of `token`, when it may be; the list after it.
    pub(crate) fn forget(&self, token: &str) -> Result<Vec<LibraryRow>, Refusal> {
        let row = self.find(token)?;
        if !row.forgettable {
            let why = if row.current {
                "The library you are in cannot be forgotten."
            } else {
                "This library cannot be forgotten: it is Panda’s own."
            };
            return Err((ErrorCode::BadRequest, why.to_string()));
        }
        self.host
            .forget(&row.key)
            .map_err(|why| (ErrorCode::Io, why))?;
        self.list()
    }
}

/// Why the switcher's requests are refused by a server with no
/// application around it.
pub(crate) const NO_HOST: &str =
    "This page’s server has no other library to switch to: a browser’s page serves one library.";

#[cfg(test)]
mod tests {
    use super::*;

    /// A host that records what it is asked.
    #[derive(Default)]
    struct Recording {
        list: Mutex<Vec<HostLibrary>>,
        asked: Mutex<Vec<String>>,
    }

    fn library(key: &str, current: bool, forgettable: bool) -> HostLibrary {
        HostLibrary {
            key: key.into(),
            name: format!("name of {key}"),
            place: format!("place of {key}"),
            kind: LibraryKind::Folder,
            current,
            open: false,
            forgettable,
        }
    }

    impl Host for Recording {
        fn libraries(&self) -> Vec<HostLibrary> {
            self.list.lock().unwrap().clone()
        }
        fn switch(&self, key: &str) -> Result<(), String> {
            self.asked.lock().unwrap().push(format!("switch {key}"));
            if key == "/gone" {
                Err("It was moved.".into())
            } else {
                Ok(())
            }
        }
        fn open_folder(&self, key: Option<&str>) -> Result<(), String> {
            self.asked
                .lock()
                .unwrap()
                .push(format!("open-folder {}", key.unwrap_or("-")));
            Ok(())
        }
        fn forget(&self, key: &str) -> Result<(), String> {
            self.asked.lock().unwrap().push(format!("forget {key}"));
            self.list.lock().unwrap().retain(|l| l.key != key);
            Ok(())
        }
    }

    fn switcher() -> (Arc<Recording>, Switcher) {
        let host = Arc::new(Recording::default());
        *host.list.lock().unwrap() = vec![
            library("/home/me/Notes", true, true),
            library("drafts", false, false),
            library("/home/me/Work", false, true),
            library("/gone", false, true),
            // (a key twice, a second current: the first of each counts)
            library("/home/me/Work", false, true),
            library("/home/me/Other", true, true),
        ];
        let s = Switcher::new(host.clone());
        (host, s)
    }

    #[test]
    fn the_page_gets_tokens_never_keys() {
        let (_, s) = switcher();
        let rows = s.list().unwrap();
        assert_eq!(rows.len(), 5, "the key given twice is listed once");
        let json = serde_json::to_string(&rows).unwrap();
        for key in ["/home/me", "drafts", "/gone"] {
            assert!(!json.contains(&format!("\"{key}")), "{json}");
        }
        for r in &rows {
            assert_eq!(r.token.len(), 32);
            assert!(r.token.bytes().all(|b| b.is_ascii_hexdigit()));
        }
        let tokens: std::collections::HashSet<_> = rows.iter().map(|r| &r.token).collect();
        assert_eq!(tokens.len(), rows.len(), "each its own token");
        // one current, never forgettable; the others as the host says
        assert_eq!(
            rows.iter()
                .map(|r| (r.current, r.forget))
                .collect::<Vec<_>>(),
            vec![
                (true, false),
                (false, false),
                (false, true),
                (false, true),
                (false, true)
            ]
        );
        // the same token for the same library while the server runs
        let again = s.list().unwrap();
        assert_eq!(
            rows.iter().map(|r| &r.token).collect::<Vec<_>>(),
            again.iter().map(|r| &r.token).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_host_is_given_only_its_own_keys() {
        let (host, s) = switcher();
        // nothing listed yet: no token names anything
        assert_eq!(s.switch("0").unwrap_err().0, ErrorCode::NotFound);
        let rows = s.list().unwrap();
        let token = |name: &str| {
            rows.iter()
                .find(|r| r.name == format!("name of {name}"))
                .unwrap()
                .token
                .clone()
        };
        s.switch(&token("/home/me/Work")).unwrap();
        // the current library: nothing asked
        s.switch(&token("/home/me/Notes")).unwrap();
        // what cannot be reached says why, in the host's words
        assert_eq!(
            s.switch(&token("/gone")).unwrap_err(),
            (ErrorCode::Unreachable, "It was moved.".to_string())
        );
        s.open_folder(None).unwrap();
        s.open_folder(Some(&token("/gone"))).unwrap();
        // a path, a key, a made-up token: refused before the host hears it
        for not in [
            "/home/me/Work",
            "drafts",
            "",
            "../x",
            "0123456789abcdef0123456789abcdef",
        ] {
            assert_eq!(s.switch(not).unwrap_err().0, ErrorCode::NotFound, "{not}");
            assert_eq!(s.forget(not).unwrap_err().0, ErrorCode::NotFound, "{not}");
            assert_eq!(
                s.open_folder(Some(not)).unwrap_err().0,
                ErrorCode::NotFound,
                "{not}"
            );
        }
        assert_eq!(
            *host.asked.lock().unwrap(),
            vec![
                "switch /home/me/Work",
                "switch /gone",
                "open-folder -",
                "open-folder /gone"
            ]
        );
    }

    #[test]
    fn only_what_may_be_forgotten_is() {
        let (host, s) = switcher();
        let rows = s.list().unwrap();
        let (current, drafts, work) = (&rows[0].token, &rows[1].token, &rows[2].token);
        // the current library, and one the host keeps: refused, unasked
        assert_eq!(s.forget(current).unwrap_err().0, ErrorCode::BadRequest);
        assert_eq!(s.forget(drafts).unwrap_err().0, ErrorCode::BadRequest);
        assert!(host.asked.lock().unwrap().is_empty());
        // the list after it, without it
        let after = s.forget(work).unwrap();
        assert_eq!(after.len(), 4);
        assert!(after.iter().all(|r| &r.token != work));
        // and its token names nothing any more
        assert_eq!(s.switch(work).unwrap_err().0, ErrorCode::NotFound);
        assert_eq!(*host.asked.lock().unwrap(), vec!["forget /home/me/Work"]);
        // the other tokens stay
        assert_eq!(after[0].token, rows[0].token);
    }

    /// A host with menus, which records what they are told.
    #[derive(Default)]
    struct Menus {
        told: Mutex<Vec<crate::menubar::MenuState>>,
    }

    impl Host for Menus {
        fn libraries(&self) -> Vec<HostLibrary> {
            vec![]
        }
        fn switch(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn open_folder(&self, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn forget(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn wants_menus(&self) -> bool {
            true
        }
        fn menus(&self, state: crate::menubar::MenuState) {
            self.told.lock().unwrap().push(state);
        }
    }

    #[test]
    fn the_menus_state_reaches_a_host_with_menus_names_of_the_table_only() {
        let v = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        // a host without menus: refused, as the manual is
        let (_, s) = switcher();
        assert!(!s.wants_menus());
        assert_eq!(
            s.menus(vec![], vec![]).unwrap_err().0,
            ErrorCode::NoLibraries
        );
        let host = Arc::new(Menus::default());
        let s = Switcher::new(host.clone());
        assert!(s.wants_menus());
        s.menus(v(&["view.whitespace"]), v(&["view.spelling"]))
            .unwrap();
        // a name the table has not, or not as a switch: refused, untold
        assert_eq!(
            s.menus(v(&["/home/me/Notes"]), vec![]).unwrap_err().0,
            ErrorCode::BadRequest
        );
        assert_eq!(
            s.menus(vec![], v(&["format.strong"])).unwrap_err().0,
            ErrorCode::BadRequest
        );
        let told = host.told.lock().unwrap();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].off, v(&["view.whitespace"]));
        assert_eq!(told[0].on, v(&["view.spelling"]));
    }
}
