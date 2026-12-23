#!/usr/bin/env bash
# The Site view in Panda.app (DESIGN, "The Site view", "The macOS
# application's worker and libpandoc"). Run on the Mac, around
# `cargo tauri build --features site --config tauri.site.conf.json`:
#
#   bash site.sh stage
#       builds the worker, `panda-site`, against libpandoc (LIBPANDOC_PREFIX:
#       an unpacked `libpandoc-osx-arm64` or `-osx-64` release; LIBPANDOC_WASM: its
#       libpandoc.wasm; unset, scripts/libpandoc.sh fetches them with `gh`),
#       finding libpandoc at `@executable_path/../Frameworks`, and puts in
#       site/ what tauri.site.conf.json bundles: the worker (Contents/MacOS),
#       libpandoc.1.dylib (Contents/Frameworks), libpandoc.wasm
#       (Contents/Resources) and libpandoc's licence texts
#       (Contents/Resources/licences/libpandoc).
#   bash site.sh stage-store
#       the store build's (DESIGN, "The Site view in the App Store build"):
#       no worker and no libpandoc library, only libpandoc.wasm
#       (LIBPANDOC_WASM; unset, scripts/libpandoc.sh fetches it with `gh`)
#       and libpandoc's licence texts (its COPYING.md, GPL-2.0-or-later, and
#       the wasm module's notices) into site/, which tauri.store.conf.json
#       bundles as Contents/Resources/libpandoc.wasm and
#       Contents/Resources/licences/libpandoc. Bundled for now,
#       fetched once pandoc-forge publishes libpandoc-wasm:
#       never submitted to the App Store with it in the bundle (GPL).
#   bash site.sh module
#       after `stage`: libpandoc.wasm compiled by the staged worker itself
#       (`panda-site --prepare` in a home of its own: wasmtime's version and
#       settings the bundle's by construction; about 20 s and 9.5 GB on a
#       laptop), into site/libpandoc-compiled/SHA256.cwasm, which
#       tauri.module.conf.json (a second --config) bundles as
#       Contents/Resources/libpandoc-compiled. The server gives that folder
#       to the worker (LIBPANDOC_COMPILED_DIR); libpandoc maps the module
#       from it, read-only, and never compiles on the person's Mac. A build
#       without it compiles on first use (`preparing`). +505 MB in the
#       bundle; on in the launch check's and the release's builds.
#   bash site.sh sign APP
#       signs APP's worker again with its own entitlements (Tauri signs
#       every program of the bundle with the application's), then APP,
#       inside out; SIGN_IDENTITY, else ad hoc (`-`), as tauri.conf.json's.
#       FLAVOUR (DESIGN, "The macOS application", "Two builds") says which:
#       `github` (the default: no App Sandbox; Worker.github.entitlements,
#       Entitlements.github.plist) or `store` (the App Sandbox, inherited
#       by the worker; Worker.entitlements, Entitlements.plist).
#
# Both stages also put the licences of the Rust crates in site/
# (Contents/Resources/licences/third-party-licences.txt): PANDA_NOTICES, a
# file scripts/notices made (for a Mac without pixi); unset, made here.
#
# CARGO_TARGET_DIR is honoured. POSIX tools and Xcode's only.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
identity=${SIGN_IDENTITY:--}
flavour=${FLAVOUR:-github}
case "$flavour" in
github) worker_ents=Worker.github.entitlements app_ents=Entitlements.github.plist ;;
store) worker_ents=Worker.entitlements app_ents=Entitlements.plist ;;
*) echo "site.sh: FLAVOUR is github or store, not $flavour" >&2; exit 2 ;;
esac

notices() {
    if [ -n "${PANDA_NOTICES:-}" ]; then
        cp "$PANDA_NOTICES" "$here/site/third-party-licences.txt"
    else
        "$root/scripts/notices" mac "$here/site/third-party-licences.txt"
    fi
}

stage() {
    cd "$root"
    # shellcheck source=SCRIPTDIR/../../scripts/libpandoc.sh
    . scripts/libpandoc.sh
    local lib=$LIBPANDOC_PREFIX/lib/libpandoc.1.dylib
    [ -f "$lib" ] || { echo "site.sh: no $lib" >&2; exit 1; }
    [ -f "$LIBPANDOC_WASM" ] || { echo "site.sh: no $LIBPANDOC_WASM" >&2; exit 1; }
    # (libpandoc-sys's override of the rpath, for the bundle's layout)
    LIBPANDOC_RPATH='@executable_path/../Frameworks' \
        cargo build --release -p panda-server --bin panda-site --features site
    local target=${CARGO_TARGET_DIR:-$root/target}
    local triple
    triple=$(rustc -vV | sed -n 's/^host: //p')
    rm -rf "$here/site"
    mkdir -p "$here/site/licences"
    cp "$target/release/panda-site" "$here/site/panda-site-$triple"
    cp "$lib" "$here/site/libpandoc.1.dylib"
    cp "$LIBPANDOC_WASM" "$here/site/libpandoc.wasm"
    chmod u+w "$here/site/panda-site-$triple" "$here/site/libpandoc.1.dylib"
    # The library found by its rpath: its own name `@rpath/libpandoc.1.dylib`
    # (set if the release says another), and the worker naming it so.
    local id
    id=$(otool -D "$here/site/libpandoc.1.dylib" | sed -n 2p)
    if [ "$id" != "@rpath/libpandoc.1.dylib" ]; then
        install_name_tool -id @rpath/libpandoc.1.dylib "$here/site/libpandoc.1.dylib"
        install_name_tool -change "$id" @rpath/libpandoc.1.dylib "$here/site/panda-site-$triple"
    fi
    # libpandoc's licence texts: its own (GPL-2.0-or-later) and the notices
    # of what it is built from, the native library's and the wasm module's
    for f in COPYING.md THIRD-PARTY-NOTICES; do
        cp "$LIBPANDOC_PREFIX/$f" "$here/site/licences/$f"
    done
    local wasm_notices
    wasm_notices=$(dirname "$LIBPANDOC_WASM")/libpandoc-wasm-THIRD-PARTY-NOTICES.txt
    if [ -f "$wasm_notices" ]; then
        cp "$wasm_notices" "$here/site/licences/THIRD-PARTY-NOTICES-wasm.txt"
    else
        echo "site.sh: no $wasm_notices (libpandoc.wasm's notices)" >&2
        exit 1
    fi
    notices
    # nothing of the worker's or the library's may point at this machine:
    # each library they load the system's or libpandoc by its rpath, and
    # each rpath relative to the bundle (the release's library has
    # `@loader_path/libpandoc`, where pandoc's own libraries would be: its
    # osx-arm64 archive has none, the folder is empty, so it is not carried)
    local bins=("$here/site/panda-site-$triple" "$here/site/libpandoc.1.dylib")
    local stray
    stray=$(otool -L "${bins[@]}" | grep -E '^[[:space:]]' |
        grep -v -E '^[[:space:]]+(/usr/lib/|/System/Library/|@rpath/libpandoc\.1\.dylib )' || true)
    stray+=$(otool -l "${bins[@]}" | grep -A2 LC_RPATH | sed -n 's/^ *path \(.*\) (offset.*/\1/p' |
        grep -v -E '^@(executable|loader)_path/' || true)
    if [ -n "$(find "$LIBPANDOC_PREFIX/lib/libpandoc" -type f 2>/dev/null)" ]; then
        stray+="pandoc's own libraries in $LIBPANDOC_PREFIX/lib/libpandoc (carry them: Frameworks/libpandoc)"
    fi
    if [ -n "$stray" ]; then
        echo "site.sh: outside the system and the bundle: $stray" >&2
        exit 1
    fi
    ls -l "$here/site" "$here/site/licences"
}

stage_store() {
    cd "$root"
    # shellcheck source=SCRIPTDIR/../../scripts/libpandoc.sh
    . scripts/libpandoc.sh
    [ -f "$LIBPANDOC_WASM" ] || { echo "site.sh: no $LIBPANDOC_WASM" >&2; exit 1; }
    rm -rf "$here/site"
    mkdir -p "$here/site/licences"
    cp "$LIBPANDOC_WASM" "$here/site/libpandoc.wasm"
    cp "$LIBPANDOC_PREFIX/COPYING.md" "$here/site/licences/COPYING.md"
    local wasm_notices
    wasm_notices=$(dirname "$LIBPANDOC_WASM")/libpandoc-wasm-THIRD-PARTY-NOTICES.txt
    if [ -f "$wasm_notices" ]; then
        cp "$wasm_notices" "$here/site/licences/THIRD-PARTY-NOTICES-wasm.txt"
    else
        echo "site.sh: no $wasm_notices (libpandoc.wasm's notices)" >&2
        exit 1
    fi
    notices
    ls -l "$here/site" "$here/site/licences"
}

module() {
    local triple
    triple=$(rustc -vV | sed -n 's/^host: //p')
    local tmp
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/panda-module.XXXXXX")
    # the staged worker beside its library, as in the bundle, and a home
    # of its own for libpandoc-rs's cache
    mkdir -p "$tmp/MacOS" "$tmp/Frameworks" "$tmp/home"
    cp "$here/site/panda-site-$triple" "$tmp/MacOS/panda-site"
    cp "$here/site/libpandoc.1.dylib" "$tmp/Frameworks/libpandoc.1.dylib"
    codesign --force --sign - "$tmp/MacOS/panda-site" "$tmp/Frameworks/libpandoc.1.dylib" 2>/dev/null
    HOME=$tmp/home LIBPANDOC_WASM=$here/site/libpandoc.wasm "$tmp/MacOS/panda-site" --prepare
    rm -rf "$here/site/libpandoc-compiled"
    mkdir "$here/site/libpandoc-compiled"
    # named as libpandoc looks for it in LIBPANDOC_COMPILED_DIR: the
    # module's SHA-256
    local sum
    sum=$(shasum -a 256 "$here/site/libpandoc.wasm" | cut -d' ' -f1)
    cp "$tmp"/home/Library/Caches/libpandoc/compiled/"$sum"-*.cwasm "$here/site/libpandoc-compiled/$sum.cwasm"
    rm -rf "$tmp"
    ls -l "$here/site/libpandoc-compiled"
}

sign() {
    local app=$1
    local ents=$here/$worker_ents
    if [ "$identity" = - ]; then
        # Signed ad hoc, the worker and libpandoc.1.dylib have no team, and
        # the hardened runtime's library validation refuses the library
        # ("different Team IDs"): an ad hoc build's worker alone may load
        # it. Signed with an identity, both have its team, and this is not
        # added.
        ents=$(mktemp "${TMPDIR:-/tmp}/panda-worker-entitlements.XXXXXX")
        cp "$here/$worker_ents" "$ents"
        /usr/libexec/PlistBuddy -c 'Add :com.apple.security.cs.disable-library-validation bool true' "$ents" >/dev/null
    fi
    codesign --force --sign "$identity" --options runtime \
        --entitlements "$ents" "$app/Contents/MacOS/panda-site"
    if [ "$identity" = - ]; then rm -f "$ents"; fi
    codesign --force --sign "$identity" --options runtime \
        --entitlements "$here/$app_ents" "$app"
    codesign --verify --deep --strict "$app"
}

case "${1:-}" in
stage) stage ;;
stage-store) stage_store ;;
module) module ;;
sign) sign "${2:?site.sh sign APP}" ;;
*) echo "usage: site.sh stage | site.sh stage-store | site.sh module | site.sh sign APP" >&2; exit 2 ;;
esac
