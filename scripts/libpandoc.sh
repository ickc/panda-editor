# shellcheck shell=bash
# libpandoc for the build with the Site view (DESIGN, "The Site view"),
# found as parasite's CI finds it: sourced from the repository's root
# by scripts/ci-local and scripts/deploy-dev, it exports LIBPANDOC_PREFIX
# (an unpacked release) and LIBPANDOC_WASM (libpandoc.wasm, which runs
# pandoc in a directory sandbox for a restricted library). Set already,
# they are kept; unset, libpandoc's `continuous` release is fetched once
# into .libpandoc/ (git-ignored) and checked against the release's
# SHA256SUMS, and fetched again whenever `continuous` has moved (its
# SHA256SUMS compared, when `gh` can reach it: a copy kept from before
# pandoc 3.15 went on building with pandoc 3.14, 2026-12-19).
if [ -z "${LIBPANDOC_PREFIX:-}" ]; then
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) libpandoc_subdir=linux-64 ;;
        Linux-aarch64) libpandoc_subdir=linux-aarch64 ;;
        Darwin-x86_64) libpandoc_subdir=osx-64 ;;
        Darwin-arm64) libpandoc_subdir=osx-arm64 ;;
        *) echo "libpandoc.sh: set LIBPANDOC_PREFIX" >&2; exit 1 ;;
    esac
    if [ -f .libpandoc/SHA256SUMS ]; then
        libpandoc_now=$(gh release download continuous -R ickc/libpandoc -p SHA256SUMS -O - 2>/dev/null || true)
        # (or a copy from before the notices were fetched with it)
        if { [ -n "$libpandoc_now" ] && [ "$libpandoc_now" != "$(cat .libpandoc/SHA256SUMS)" ]; } ||
            [ ! -f .libpandoc/libpandoc-wasm-THIRD-PARTY-NOTICES.txt ]; then
            echo "libpandoc.sh: libpandoc's continuous has moved, or the copy is not whole: fetched again" >&2
            rm -rf .libpandoc.old && mv .libpandoc .libpandoc.old
        fi
        unset libpandoc_now
    fi
    if [ ! -d ".libpandoc/$libpandoc_subdir" ]; then
        mkdir -p .libpandoc
        (
            cd .libpandoc || exit 1
            gh release download continuous -R ickc/libpandoc --clobber \
                -p "libpandoc-$libpandoc_subdir.tar.gz" -p libpandoc.wasm \
                -p libpandoc-wasm-THIRD-PARTY-NOTICES.txt -p SHA256SUMS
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
