# Building Panda

There is an application for macOS, Windows and Linux, there are ones for iOS
and Android, and there is `panda`, a program that serves a folder to a browser
on the same machine. The last one is the quickest to build, on Linux, macOS
and Windows.

It needs Rust 1.97, Node 22 or later and npm, and six repositories beside
this one, which it builds with:

```sh
git clone https://github.com/ickc/pandadown
git clone https://github.com/ickc/pandablack
git clone https://github.com/ickc/panclude
git clone https://github.com/ickc/csv-table
git clone https://github.com/ickc/pandoc-xref
git clone https://github.com/ickc/parasite
git clone https://github.com/ickc/panda-editor
cd panda-editor
(cd ui && npm ci && npm run build)       # the interface, into ui/dist
cargo build --release -p panda-server    # target/release/panda
target/release/panda try                 # or: open path/to/folder-or-note.md
```

On Windows these are for Git's bash, with Visual Studio's C++ build tools; the
program is `target/release/panda.exe`. On ARM they need clang too (LLVM's
installer), and the Site view's worker is built for x86-64, since libpandoc is
(`rustup target add x86_64-pc-windows-msvc`): the scripts below do it.

`scripts/pack OUT` makes what a release holds: `panda` with the interface,
the Site view and the licences, in one folder that runs anywhere. GitHub runs
it at each change of the code and replaces the pre-release `continuous`;
DESIGN.md, "Releases", says how. On Linux it builds OpenSSL into the programs
(a plain `cargo build` uses the system's, and needs its headers), which takes
`perl` with `IPC::Cmd` and `Time::Piece`, and `make`. A release's Linux
programs are compiled by `scripts/build-release` in the containers of
their C libraries, so one packed here asks for this system's.

## The applications

On Windows and Linux, after the interface is built as above, one command
makes what is installed (an installer, or a `.deb` and an `.rpm`):

```sh
TAURI_CLI=2.12.6 scripts/pack-app OUT    # Tauri's command, fetched by npx
```

Windows needs what `panda` needs; Linux the headers of WebKitGTK 4.1, GTK 3 and
OpenSSL (`libwebkit2gtk-4.1-dev libgtk-3-dev libssl-dev` on Ubuntu). Both need
`pixi`, for the licences, and GitHub's `gh`, which fetches libpandoc.
`scripts/try-app PACKAGE OUT` installs a Linux package in plain containers and
opens it there, with pictures; `scripts/windows-smoke.ps1` does it on a Windows
that may be changed.

Apple's are built on a Mac, with Xcode and Tauri's command
(`cargo install tauri-cli`):

```sh
cd crates/panda-app && cargo tauri build --bundles app     # Panda.app
scripts/ios-project && cd crates/panda-ios && \
    cargo tauri ios build --target aarch64-sim              # for the simulator
```

`cargo tauri ios build --target aarch64 --no-sign` builds for a device without
signing, which shows that it links: such a build installs on no phone.
GitHub does both when the iOS application's code changes
(`.github/workflows/ios.yml`), and opens the simulator's with
`scripts/ios-smoke`, built with `--features bench`.

**The Android application** is built on Linux or a Mac, with Android's SDK and
NDK (`ANDROID_HOME`, `NDK_HOME`), Java 17 (`JAVA_HOME`), Tauri's command and
`rustup target add aarch64-linux-android`, after the interface:

```sh
scripts/android-project                    # Tauri's project, with Panda's files
cd crates/panda-ios && cargo tauri android build --debug --apk --target aarch64
```

The APK is under `gen/android/app/build/outputs/apk/universal/debug/`, signed
with the debug key of the machine that built it: an APK from another machine
does not install over it, and removing Panda to install it **removes its
notes**. GitHub builds it when its code changes, keeps it as the run's artifact
`android-apk` and opens its x86_64 twin in an emulator
(`.github/workflows/android.yml`).

DESIGN.md, "Two builds", says what the macOS application's two builds may
do, and `crates/panda-app/site.sh` stages the Site view's parts.

## The repository

- `crates/panda-pieces`: writes what a filter changed as HTML; it runs in
  the page, as WebAssembly. `npm run build` builds it and pandoc-xref into
  `ui/filters` (`ui/filters.mjs`), and adds the Rust target
  `wasm32-wasip1` when rustup has not got it; `npm run dev` needs that done
  once.
- `crates/panda-core`: the core, plain synchronous Rust: the library,
  documents, the integrity rules, the history, rendering and styling
  through pandadown, notebooks, tables, git.
- `crates/panda-server`: `panda`, and the server the applications hold:
  HTTP and a WebSocket over the core.
- `crates/panda-app`, `crates/panda-ios` (iOS and Android): the
  applications, on Tauri 2.
- `crates/panda-keychain`, `crates/panda-gitmem` and `crates/panda-windows`
  hold the few calls that need `unsafe`.
- `ui/`: the interface: strict TypeScript, CodeMirror 6 and MathJax 4, with
  no framework.
- `manual/`: the manual, a site of its own.
- `e2e/`: the end-to-end tests (Playwright) and their small library of
  invented text.
- `scripts/`: `ci-local` (every check), `e2e`, `pack` (a release of `panda`),
  `pack-app` (the Windows and Linux applications), `pictures` (the manual's, taken again), `deploy-dev` (a server kept running,
  published to a tailnet) and the smaller checks.

DESIGN.md, "Architecture", has the modules.

For work on the interface, `cd ui && npm run dev` serves it with Vite and
sends `/ws`, `/library` and `/tree` to a `panda serve` on port 7263.

## Test

GitHub runs the Rust tests on Linux (glibc and musl), macOS and Windows, and the lints, at each change
(`.github/workflows/ci.yml`), and builds the iOS application and opens it in
a simulator when its code changes (`ios.yml`), and likewise the Android
application in an emulator (`android.yml`); the browser tests and the
licences are run here.

The tests need `podman`, with the image
`mcr.microsoft.com/playwright:v1.65.1-noble`, and
[`pixi`](https://pixi.sh) (cargo-deny and a Jupyter server, from
conda-forge).

```sh
scripts/ci-local                  # format, clippy, Rust tests, the interface's build, licences, end to end
scripts/ci-local lint test        # some of them
cargo test --workspace            # the Rust tests alone
scripts/e2e                       # the browsers alone; arguments go to Playwright:
scripts/e2e --project webkit tests/hostile.spec.ts
```

`cargo run --release -p panda-core --example durability [FOLDER]` measures
what a synchronous commit costs on a disk (DESIGN.md, rule 3).

`scripts/e2e` builds the server and the interface, starts the server on
the host on a free port against a temporary copy of `e2e/library` (with a
temporary data folder), and a second one that a loop restarts whenever a
test asks for it to be killed (`tests/restart.spec.ts`), and runs
Playwright in the container, in WebKit, Chromium and Firefox, and the
small screens' tests also as Playwright's iPhone and iPad (WebKit,
`--project iphone`, `--project ipad`). It prints each project's count and
the times the tests record (a key to the preview, 500 formulas, 3000
files) and what became of each hostile TeX case.

Licences: every dependency, Rust or JavaScript, must be permissive, with the
exceptions DESIGN's decision 9 names. `pixi run deny` checks the Rust ones (`deny.toml`);
`node scripts/check-js-licences.mjs` checks the JavaScript that ships in
the page: the packages the build put in it (`ui/dist/shipped.json`, so
build the interface first). The build also writes their licences' texts
to `ui/dist/third-party-licences.txt`, served beside the page. The icons are Tabler's
(MIT): `node scripts/icons.mjs` writes those the page uses into
`ui/src/icondata.ts` from the package, and the build counts the package as
shipped.
