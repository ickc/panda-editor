// With the Site view (the `site` feature), its worker `panda-site` finds
// libpandoc at run time where libpandoc-sys found it at build time (its
// rpath, which Cargo passes only to a package depending on it directly),
// or where `LIBPANDOC_RPATH` said: `@executable_path/../Frameworks` in the
// macOS application (DESIGN, "The Site view", "The macOS application's
// worker and libpandoc"). `panda` itself does not link it.
fn main() {
    println!("cargo:rerun-if-env-changed=DEP_PANDOC_RPATH");
    if std::env::var_os("CARGO_FEATURE_SITE").is_none() {
        return;
    }
    if let Ok(rpath) = std::env::var("DEP_PANDOC_RPATH")
        && !rpath.is_empty()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
    {
        println!("cargo:rustc-link-arg-bin=panda-site=-Wl,-rpath,{rpath}");
    }
}
