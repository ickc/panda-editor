//! The end-to-end tests' library with plugins (DESIGN, "Plugins"): a server
//! of LIBRARY as `panda serve` runs one, whose channel is made up here and
//! not on the network: `numbers`, which is the filter FILTER (WebAssembly)
//! under another name, as a stranger's plugin would be; and `in-lua`, which
//! Panda cannot run. Built only for the tests (`scripts/e2e`): an example,
//! never part of `panda`.
//!
//!     plugins_host LIBRARY --data DIR --ui DIR --filter FILTER

#[path = "../../panda-plugins/tests/made/mod.rs"]
mod made;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use made::{Channel, conda};
use panda_server::{AppState, Config, DEBOUNCE, stopped};
use serde_json::json;

const FORGE: &str = "https://prefix.dev/pandoc-forge";

fn channel(filter: &[u8]) -> Channel {
    let mut c = Channel::default();
    let api = ["pandoc-api >=1.23,<1.25"];
    c.put(FORGE, "pandoc-api", "1.24", &[], conda(&[], &json!({})));
    let about = json!({"summary": "Numbers everything", "home": "https://example.org/numbers",
        "license": "MIT"});
    let numbers = conda(&[("share/pandoc/filters/numbers.wasm", filter)], &about);
    c.put(FORGE, "numbers", "1.0", &api, numbers);
    let lua = conda(
        &[("share/pandoc/filters/in-lua.lua", b"return {}")],
        &json!({}),
    );
    c.put(FORGE, "in-lua", "0.1", &api, lua);
    c.describe(&[("numbers", "Numbers everything")]);
    c
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("plugins_host: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut library, mut data, mut ui, mut filter) = (None, None, None, None);
    while let Some(arg) = args.next() {
        let to = match arg.as_str() {
            "--data" => &mut data,
            "--ui" => &mut ui,
            "--filter" => &mut filter,
            _ => {
                library = Some(PathBuf::from(arg));
                continue;
            }
        };
        *to = Some(PathBuf::from(
            args.next().ok_or(format!("{arg} needs a value"))?,
        ));
    }
    let (Some(library), Some(data), Some(ui), Some(filter)) = (library, data, ui, filter) else {
        return Err("usage: plugins_host LIBRARY --data DIR --ui DIR --filter FILTER".into());
    };
    let filter = std::fs::read(&filter).map_err(|e| format!("{}: {e}", filter.display()))?;
    let files = Arc::new(channel(&filter).files);
    let state = AppState::new(Config {
        library,
        data,
        ui,
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: DEBOUNCE,
        watch: true,
        settings: None,
        memory: false,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: None,
        read_only: false,
        git: false,
        application: false,
        sync: None,
    })
    .map_err(|e| e.to_string())?;
    let plugins = state.docs.shared().plugins.get().ok_or("no plugins")?;
    plugins.fetch_with(Box::new(move |url, _, _| {
        let found = files.get(&url).cloned();
        Box::pin(async move { found.ok_or(format!("{url}: 404")) })
    }));
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .map_err(|e| e.to_string())?;
    let at = listener.local_addr().map_err(|e| e.to_string())?;
    println!(
        "plugins_host: serving {} at http://{at}/",
        state.docs.library().root().display()
    );
    tokio::select! {
        served = panda_server::serve(listener, state.clone()) => served.map_err(|e| e.to_string())?,
        () = stopped() => {}
    }
    let ending = state.clone();
    let _ = tokio::task::spawn_blocking(move || ending.end()).await;
    Ok(())
}
