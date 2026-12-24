use std::hash::{Hash, Hasher};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        embed_ui();
    }
    tauri_build::build();
}

/// Android's bundle holds no files the server could read: the interface
/// (`ui/dist`) goes into the library itself, and is written out at launch
/// (`src/android.rs`).
fn embed_ui() {
    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
    println!("cargo::rerun-if-changed={}", dist.display());
    let mut folders = vec![dist.clone()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("ui/dist: build the interface first") {
            let path = entry.expect("ui/dist could not be listed").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    // what tells one interface from another: a digest of names and bytes
    let mut digest = std::hash::DefaultHasher::new();
    let mut code = String::from("static UI: &[(&str, &[u8])] = &[\n");
    for path in files {
        let name = path.strip_prefix(&dist).expect("a file of ui/dist");
        name.hash(&mut digest);
        std::fs::read(&path)
            .expect("ui/dist could not be read")
            .hash(&mut digest);
        code.push_str(&format!(
            "    ({:?}, include_bytes!({:?})),\n",
            name.to_str().expect("a name in UTF-8"),
            path.to_str().expect("a path in UTF-8"),
        ));
    }
    code.push_str("];\n");
    code.push_str(&format!(
        "static UI_DIGEST: &str = \"{:016x}\";\n",
        digest.finish()
    ));
    let out = std::env::var_os("OUT_DIR").expect("OUT_DIR");
    std::fs::write(std::path::Path::new(&out).join("ui.rs"), code).expect("OUT_DIR is writable");
}
