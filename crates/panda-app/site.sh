#!/usr/bin/env bash
# The Site view in Panda.app (DESIGN, "The Site view", "The macOS
# application's worker and libpandoc"). Run on the Mac, around
# `cargo tauri build --features site --config tauri.site.conf.json`:
#
#   bash site.sh stage
#       builds the worker, `panda-site`, against libpandoc (LIBPANDOC_PREFIX:
#       an unpacked `libpandoc-osx-arm64` release; LIBPANDOC_WASM: its
#       libpandoc.wasm; unset, scripts/libpandoc.sh fetches them with `gh`),
#       finding libpandoc at `@executable_path/../Frameworks`, and puts in
#       site/ what tauri.site.conf.json bundles: the worker (Contents/MacOS),
#       libpandoc.dylib (Contents/Frameworks), libpandoc.wasm
#       (Contents/Resources) and libpandoc's licence texts
#       (Contents/Resources/licences/libpandoc).
#   bash site.sh sign APP
#       signs APP's worker again with its own entitlements
#       (Worker.entitlements: the sandbox inherited; Tauri signs every
#       program of the bundle with the application's), then APP, inside
#       out; SIGN_IDENTITY, else ad hoc (`-`), as tauri.conf.json's.
#
# CARGO_TARGET_DIR is honoured. POSIX tools and Xcode's only.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
identity=${SIGN_IDENTITY:--}

stage() {
    cd "$root"
    # shellcheck source=SCRIPTDIR/../../scripts/libpandoc.sh
    . scripts/libpandoc.sh
    local lib=$LIBPANDOC_PREFIX/lib/libpandoc.dylib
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
    cp "$lib" "$here/site/libpandoc.dylib"
    cp "$LIBPANDOC_WASM" "$here/site/libpandoc.wasm"
    chmod u+w "$here/site/panda-site-$triple" "$here/site/libpandoc.dylib"
    # The library found by its rpath: its own name `@rpath/libpandoc.dylib`
    # (set if the release says another), and the worker naming it so.
    local id
    id=$(otool -D "$here/site/libpandoc.dylib" | sed -n 2p)
    if [ "$id" != "@rpath/libpandoc.dylib" ]; then
        install_name_tool -id @rpath/libpandoc.dylib "$here/site/libpandoc.dylib"
        install_name_tool -change "$id" @rpath/libpandoc.dylib "$here/site/panda-site-$triple"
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
    # nothing of the worker's or the library's may point at this machine:
    # each library they load the system's or libpandoc by its rpath, and
    # each rpath the bundle's
    local bins=("$here/site/panda-site-$triple" "$here/site/libpandoc.dylib")
    local stray
    stray=$(otool -L "${bins[@]}" | grep -E '^[[:space:]]' |
        grep -v -E '^[[:space:]]+(/usr/lib/|/System/Library/|@rpath/libpandoc\.dylib )' || true)
    stray+=$(otool -l "${bins[@]}" | grep -A2 LC_RPATH | sed -n 's/^ *path \(.*\) (offset.*/\1/p' |
        grep -v -x '@executable_path/../Frameworks' || true)
    if [ -n "$stray" ]; then
        echo "site.sh: outside the system and the bundle: $stray" >&2
        exit 1
    fi
    ls -l "$here/site" "$here/site/licences"
}

sign() {
    local app=$1
    codesign --force --sign "$identity" --options runtime \
        --entitlements "$here/Worker.entitlements" "$app/Contents/MacOS/panda-site"
    codesign --force --sign "$identity" --options runtime \
        --entitlements "$here/Entitlements.plist" "$app"
    codesign --verify --deep --strict "$app"
}

case "${1:-}" in
stage) stage ;;
sign) sign "${2:?site.sh sign APP}" ;;
*) echo "usage: site.sh stage | site.sh sign APP" >&2; exit 2 ;;
esac
