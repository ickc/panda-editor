# shellcheck shell=bash
# libpandoc for the build with the Site view (DESIGN, "The Site view"),
# found as parasite's CI finds it: sourced from the repository's root
# by scripts/ci-local and scripts/deploy-dev, it exports LIBPANDOC_PREFIX
# (an unpacked release) and LIBPANDOC_WASM (libpandoc.wasm, which runs
# pandoc in a directory sandbox for a restricted library). Set already,
# they are kept; unset, libpandoc's release below is fetched once into
# .libpandoc/ (git-ignored) and checked: its SHA256SUMS against the checksum
# here, and the files against that.
libpandoc_release=v0.1.0
libpandoc_sums=0cf10e980495099a682f304f364653815455487c5e7978ee0f81965189fa6e9e
if [ -z "${LIBPANDOC_PREFIX:-}" ]; then
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) libpandoc_subdir=linux-64 ;;
        Linux-aarch64) libpandoc_subdir=linux-aarch64 ;;
        Darwin-x86_64) libpandoc_subdir=osx-64 ;;
        Darwin-arm64) libpandoc_subdir=osx-arm64 ;;
        *) echo "libpandoc.sh: set LIBPANDOC_PREFIX" >&2; exit 1 ;;
    esac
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
    export LIBPANDOC_PREFIX="$PWD/.libpandoc/$libpandoc_release/$libpandoc_subdir"
    export LIBPANDOC_WASM="${LIBPANDOC_WASM:-$PWD/.libpandoc/$libpandoc_release/libpandoc.wasm}"
fi
