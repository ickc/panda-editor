//! "Open Remote…" on the phone (DESIGN, "A library over SSH", "With one
//! window"): a library of another computer in the one window. The near end
//! (`panda_server::remote`) runs here as a library's server does and connects
//! with Panda's own SSH, since iOS lets an application start no `ssh`. Its page
//! that asks where to connect takes the window, with a way back; what a lost
//! connection asks is shown in the library's page itself (ui/src/remote.ts).

use std::sync::{Arc, OnceLock};

use panda_core::git::key::{FileStore, FirstOrFile};
use panda_core::git::own::{FOLDER, Own};
use panda_server::remote::{Events, OwnSsh, Setup};
use panda_server::shell::{self, Running};
use tauri::{AppHandle, Manager, Url};

use crate::{IosHost, OWN, Served, Shell, go, lock, serve, show, tell};

/// A near end that has no library yet: one at a time, the window's.
pub struct Connecting {
    /// Its page's host, by which it is known.
    host: Arc<IosHost>,
    running: Running,
}

impl Connecting {
    pub fn running(&self) -> &Running {
        &self.running
    }
}

/// Panda's own SSH, one for the application: its key in the Keychain, or in a
/// file of the data folder where the Keychain refuses the build. No user's
/// name is known here: an address names it.
pub fn own_ssh(data: &std::path::Path) -> OwnSsh {
    let folder = data.join(FOLDER);
    let store = FirstOrFile::new(Arc::new(crate::keychain::Keychain), FileStore::new(&folder));
    Arc::new(Own::new(Arc::new(store), &folder, String::new()))
}

/// The other computers' libraries connected to, by their keys, the latest
/// first.
pub fn kept(shell: &Shell) -> Vec<String> {
    panda_server::remote::kept(&shell.data)
}

/// Where to connect is asked, or the library of `connect` ([`kept`])
/// connected to: the window shows that page.
pub fn start(app: &AppHandle, connect: Option<String>) -> Result<(), String> {
    let shell = app.state::<Shell>();
    let host = Arc::new(IosHost {
        app: app.clone(),
        key: OnceLock::new(),
    });
    // (held until it is there: it may be open at once)
    let mut connecting = lock(&shell.connecting);
    let running = shell::start_remote(Setup {
        ui: shell.ui.clone(),
        data: shell.data.clone(),
        settings: shell.settings.clone(),
        path: Box::new(|| None),
        askpass: Default::default(),
        own_ssh: Some(shell.ssh.clone()),
        host: Some(host.clone()),
        connect,
        one_window: true,
        events: Arc::new(Told {
            app: app.clone(),
            host: host.clone(),
        }),
    })
    .map_err(|e| format!("No connection can be made: {e}."))?;
    let page = format!("{}{}", running.base(), shell::CONNECT_PAGE);
    lock(&shell.bases).push(running.base().to_string());
    #[cfg(feature = "bench")]
    shell.log.say(&format!("address {page}"));
    let before = connecting.replace(Connecting { host, running });
    drop(connecting);
    if let Some(before) = before {
        before.running.stop();
    }
    let url = Url::parse(&page).map_err(|e| format!("Panda made a wrong address: {e}"))?;
    go(app, url)
}

/// What one near end tells the application. (On its own threads, where it
/// cannot be stopped: what is done is done on another.)
struct Told {
    app: AppHandle,
    host: Arc<IosHost>,
}

/// The near end of `host`, if it still has no library.
fn take(shell: &Shell, host: &Arc<IosHost>) -> Option<Running> {
    lock(&shell.connecting)
        .take_if(|c| Arc::ptr_eq(&c.host, host))
        .map(|c| c.running)
}

impl Told {
    fn then(
        &self,
        what: impl FnOnce(&AppHandle, &Arc<IosHost>) -> Result<(), String> + Send + 'static,
    ) {
        let (app, host) = (self.app.clone(), self.host.clone());
        std::thread::spawn(move || {
            if let Err(why) = what(&app, &host) {
                tell(&app, why);
            }
        });
    }
}

impl Events for Told {
    fn is_open(&self, key: &str) -> bool {
        let open = self.app.state::<Shell>().servers.contains(key);
        if open {
            let key = key.to_string();
            self.then(move |app, host| {
                let (key, address) = serve(app, &key)?;
                show(app, &key, &address)?;
                if let Some(running) = take(&app.state::<Shell>(), host) {
                    running.stop();
                }
                Ok(())
            });
        }
        open
    }

    fn opened(&self, key: &str, note: Option<String>) {
        let key = key.to_string();
        self.then(move |app, host| {
            let shell = app.state::<Shell>();
            // (none: the person went back meanwhile)
            let Some(running) = take(&shell, host) else {
                return Ok(());
            };
            let _ = host.key.set(key.clone());
            let note = note.map(|n| panda_server::open::fragment(&n));
            let address = format!("{}{}", running.base(), note.unwrap_or_default());
            shell.servers.insert(
                key.clone(),
                Served {
                    running,
                    watching: None,
                    scope: None,
                    looks: shell::Looks::default(),
                },
            );
            shell.log.say("another computer's library is open");
            show(app, &key, &address)
        });
    }

    // (the page asks and answers in the window itself)
    fn asks(&self) {}
    fn settled(&self) {}

    /// Back to the library the window came from; from a library whose
    /// connection is lost, to Panda's own folder.
    fn left(&self) {
        self.then(|app, host| {
            let shell = app.state::<Shell>();
            let given_up = take(&shell, host);
            let gone = host.key.get().and_then(|k| shell.servers.remove(k));
            let before = lock(&shell.current).clone();
            let to = match gone.is_none() && shell.servers.contains(&before) {
                true => before,
                false => OWN.to_string(),
            };
            let (key, address) = serve(app, &to)?;
            show(app, &key, &address)?;
            if let Some(running) = given_up {
                running.stop();
            }
            if let Some(gone) = gone {
                shell::Servers::stop(gone, |s| s.running.stop());
            }
            Ok(())
        });
    }
}
