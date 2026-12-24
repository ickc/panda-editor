//! What Panda for Android has of its own (DESIGN, "The Android
//! application"): where it keeps what, the interface written out of the
//! library, and a web address given to the system.

use std::path::Path;

use jni::JNIEnv;
use jni::objects::{JObject, JValue};
use tauri::{AppHandle, Manager};

use crate::Places;

include!(concat!(env!("OUT_DIR"), "/ui.rs"));

/// The notes in the application's folder on the shared storage
/// (`Android/data/…/files/Documents`), which needs no permission; the data
/// folder and the settings in the application's private folder; the
/// interface in its cache.
pub fn places(app: &AppHandle) -> Result<Places, Box<dyn std::error::Error>> {
    let own = app.path().document_dir()?;
    let data = app.path().app_data_dir()?.join("panda");
    let ui = app.path().app_cache_dir()?.join("ui");
    write_ui(&ui)?;
    Ok(Places {
        own,
        settings: Some(data.join(panda_core::user::FILE_NAME)),
        data,
        ui,
    })
}

/// The interface written out, unless this one is there already: its digest is
/// written last, so that a folder half written is written again.
fn write_ui(folder: &Path) -> std::io::Result<()> {
    let digest = folder.join(".digest");
    if std::fs::read_to_string(&digest).is_ok_and(|d| d == UI_DIGEST) {
        return Ok(());
    }
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    for (name, bytes) in UI {
        let path = folder.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    std::fs::write(digest, UI_DIGEST)
}

/// `ACTION_VIEW` of `address`, from the window's activity.
pub fn open_in_browser(app: &AppHandle, address: String) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let asked = window.with_webview(move |webview| {
        webview.jni_handle().exec(move |env, activity, _| {
            if view(env, activity, &address).is_err() {
                // (no application takes it: the exception is not left
                // pending, which would end the process at the next call)
                let _ = env.exception_clear();
                eprintln!("panda: the system did not take a web address");
            }
        });
    });
    if let Err(e) = asked {
        eprintln!("panda: a web address could not be opened: {e}");
    }
}

fn view(env: &mut JNIEnv, activity: &JObject, address: &str) -> jni::errors::Result<()> {
    let address = env.new_string(address)?;
    let uri = env
        .call_static_method(
            "android/net/Uri",
            "parse",
            "(Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(&address)],
        )?
        .l()?;
    let action = env.new_string("android.intent.action.VIEW")?;
    let intent = env.new_object(
        "android/content/Intent",
        "(Ljava/lang/String;Landroid/net/Uri;)V",
        &[JValue::Object(&action), JValue::Object(&uri)],
    )?;
    env.call_method(
        activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&intent)],
    )?;
    Ok(())
}
