# shellcheck shell=bash
# libpandoc for the build with the Site view (DESIGN, "The Site view"),
# found as parasite's CI finds it: sourced from the repository's root
# by scripts/ci-local and scripts/deploy-dev, it exports LIBPANDOC_PREFIX
# (an unpacked release) and LIBPANDOC_WASM (libpandoc.wasm, which runs
# pandoc in a directory sandbox for a restricted library). Set already,
# they are kept (on Windows, Git's bash, its DLL is put on PATH, where a
# program built here finds it); unset, libpandoc's release below is fetched once into
# .libpandoc/ (git-ignored) and checked: its SHA256SUMS against the checksum
# here, and the files against that.
# (the App Store build fetches the same release's wasm by itself: PANDOC in
# crates/panda-server/src/site/fetch.rs changes with it)
libpandoc_release=v0.2.0
libpandoc_sums=06313af164b70631eac55dba3dddd4f6379ed65f870513806d2dbf7da3813ce7
# "-musl" on musl's systems (Alpine), which take libpandoc's musl build.
# LIBPANDOC_SUBDIR names another platform's (release.yml: the musl one,
# fetched outside the container that builds against it). (musl's `ldd
# --version` exits 1: no pipe, under `pipefail`.)
libpandoc_libc=
# Windows on ARM takes x86_64's (GHC, pandoc's compiler, has no release for
# it): the Site view's worker is built for that, and Windows runs it
# emulated beside a native Panda. The target it is built for, or nothing
# where it is this machine's. (The bash there says x86_64 of the machine: it
# is emulated too.)
worker_target=
case "$(uname -s)" in *_NT-*-ARM64) worker_target=x86_64-pc-windows-msvc ;; esac
case "${LIBPANDOC_SUBDIR:-}" in
    *-musl) libpandoc_libc=-musl ;;
    "") case "$(ldd --version 2>&1 || :)" in *musl*) libpandoc_libc=-musl ;; esac ;;
esac
if [ -z "${LIBPANDOC_PREFIX:-}" ]; then
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) libpandoc_subdir=linux-64 ;;
        Linux-aarch64) libpandoc_subdir=linux-aarch64 ;;
        Darwin-x86_64) libpandoc_subdir=osx-64 ;;
        Darwin-arm64) libpandoc_subdir=osx-arm64 ;;
        MINGW64_NT-*-x86_64 | MSYS_NT-*-x86_64) libpandoc_subdir=win-64 ;;
        *) echo "libpandoc.sh: set LIBPANDOC_PREFIX" >&2; exit 1 ;;
    esac
    libpandoc_subdir=${LIBPANDOC_SUBDIR:-$libpandoc_subdir$libpandoc_libc}
    if [ ! -d ".libpandoc/$libpandoc_release/$libpandoc_subdir" ]; then
        mkdir -p ".libpandoc/$libpandoc_release"
        (
            cd ".libpandoc/$libpandoc_release" || exit 1
            gh release download "$libpandoc_release" -R ickc/libpandoc --clobber \
                -p "libpandoc-$libpandoc_subdir.tar.gz" -p libpandoc.wasm \
                -p libpandoc-wasm-THIRD-PARTY-NOTICES.txt -p SHA256SUMS
            if ! command -v sha256sum >/dev/null; then sha256sum() { shasum -a 256 "$@"; }; fi
            echo "$libpandoc_sums  SHA256SUMS" | sha256sum -c - || exit 1
            sha256sum -c --ignore-missing SHA256SUMS || exit 1
            mkdir "$libpandoc_subdir.tmp"
            tar -xzf "libpandoc-$libpandoc_subdir.tar.gz" -C "$libpandoc_subdir.tmp"
            mv "$libpandoc_subdir.tmp" "$libpandoc_subdir"
        )
    fi
    libpandoc_here=$PWD
    # (as a Windows program reads it: `D:/…`, not `/d/…`)
    if [ "$libpandoc_subdir" = win-64 ]; then libpandoc_here=$(cygpath -m "$PWD"); fi
    export LIBPANDOC_PREFIX="$libpandoc_here/.libpandoc/$libpandoc_release/$libpandoc_subdir"
    export LIBPANDOC_WASM="${LIBPANDOC_WASM:-$libpandoc_here/.libpandoc/$libpandoc_release/libpandoc.wasm}"
fi
case "$(uname -s)" in
    MINGW* | MSYS*) PATH="$(cygpath -u "$LIBPANDOC_PREFIX")/bin:$PATH" ;;
esac
