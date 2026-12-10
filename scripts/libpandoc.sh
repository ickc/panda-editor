# shellcheck shell=bash
# libpandoc for the build with the Site view (DESIGN, "The Site view"),
# found as parasite-rs's CI finds it: sourced from the repository's root
# by scripts/ci-local and scripts/deploy-dev, it exports LIBPANDOC_PREFIX
# (an unpacked release) and LIBPANDOC_WASM (libpandoc.wasm, which runs
# pandoc in a directory sandbox for a restricted library). Set already,
# they are kept; unset, libpandoc's `continuous` release is fetched once
# into .libpandoc/ (git-ignored; delete it to fetch again) and checked
# against the release's SHA256SUMS.
if [ -z "${LIBPANDOC_PREFIX:-}" ]; then
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) libpandoc_subdir=linux-64 ;;
        Linux-aarch64) libpandoc_subdir=linux-aarch64 ;;
        Darwin-x86_64) libpandoc_subdir=osx-64 ;;
        Darwin-arm64) libpandoc_subdir=osx-arm64 ;;
        *) echo "libpandoc.sh: set LIBPANDOC_PREFIX" >&2; exit 1 ;;
    esac
    if [ ! -d ".libpandoc/$libpandoc_subdir" ]; then
        mkdir -p .libpandoc
        (
            cd .libpandoc || exit 1
            gh release download continuous -R ickc/libpandoc --clobber \
                -p "libpandoc-$libpandoc_subdir.tar.gz" -p libpandoc.wasm -p SHA256SUMS
            if command -v sha256sum >/dev/null; then sha256sum -c --ignore-missing SHA256SUMS
            else shasum -a 256 -c --ignore-missing SHA256SUMS; fi
            mkdir "$libpandoc_subdir.tmp"
            tar -xzf "libpandoc-$libpandoc_subdir.tar.gz" -C "$libpandoc_subdir.tmp"
            mv "$libpandoc_subdir.tmp" "$libpandoc_subdir"
        )
    fi
    export LIBPANDOC_PREFIX="$PWD/.libpandoc/$libpandoc_subdir"
    export LIBPANDOC_WASM="${LIBPANDOC_WASM:-$PWD/.libpandoc/libpandoc.wasm}"
fi
