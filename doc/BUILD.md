# Build

Start by cloning the repository:

```sh
git clone https://github.com/Crocmagnon/reader-kobo.git
cd reader-kobo
```

## reader-kobo

#### Preliminary

Install the appropriate [compiler toolchain](https://drive.google.com/drive/folders/1YT6x2X070-cg_E8iWvNUUrWg5-t_YcV0) (the binaries of the `bin` directory need to be in your path).

Install the required dependencies: `wget`, `curl`, `git`, `pkg-config`, `unzip`, `jq`, `patchelf`.

Install *rustup*:
```sh
curl https://sh.rustup.rs -sSf | sh
```

Install the appropriate target:
```sh
rustup target add arm-unknown-linux-gnueabihf
```

#### Notes for MacOS

Install [homebrew](https://brew.sh/) if you haven't already and follow on screen instruction to add brew to your `PATH`. Then `brew install` the dependencies above (`curl` and `git` are usually already installed).

The compiler toolchain for Intel Macs can be found [here](https://www.dropbox.com/s/u4wtdik36f6mbqq/gcc-linaro-4.9.4-2017.01-20170615_darwin.tar.bz2?dl=1). MD5 checksum: `17f56603c9ceb8d6fc0bab87645fe430`

The above toolchain will also run on Apple Silicon Macs (M1/M2) using Rosetta, but you may want to get the native build [here](https://github.com/messense/homebrew-macos-cross-toolchains). Direct download link [here](https://github.com/messense/homebrew-macos-cross-toolchains/releases/download/v11.2.0/arm-unknown-linux-gnueabihf-aarch64-darwin.tar.gz).

For Catalina and later versions, sign the binaries to (hopefully) keep MacOS from blocking execution.

```sh
cd /full/path/to/extracted/toolchain/
find ./ -type f -perm +111 | xargs -n1 sudo codesign --force --deep --sign -
```

If you chose to install the Silicon Mac toolchain, create the following symlinks to compensate for a different naming scheme.

```sh
cd /full/path/to/extracted/toolchain/bin
ln -s arm-unknown-linux-gnueabihf-gcc arm-linux-gnueabihf-gcc
ln -s arm-unknown-linux-gnueabihf-ar arm-linux-gnueabihf-ar
ln -s arm-unknown-linux-gnueabihf-strip arm-linux-gnueabihf-strip
```

### Build Phase

```sh
./build.sh
```

If you are returning to an existing checkout, note that `build.sh` reuses
`libs/` when it already exists. It repairs missing linker symlinks, but does
not update the libraries themselves. The MuPDF headers in
`thirdparty/mupdf/include` and `libs/libmupdf.so` must match the `FZ_VERSION`
in `crates/core/src/document/mupdf_sys.rs` (currently 1.27.0). Older libraries
can cause undefined font-symbol errors at link time or fail at runtime.
Rebuild matching native dependencies with `./build.sh slow` after upgrading
them; keep a backup of any locally built libraries first.

MuPDF must also use the configured headers from `thirdparty/libjpeg` when
linking Plato's external JPEG library. Do not substitute MuPDF's bundled
`scripts/libjpeg/jconfig.h`: its boolean layout differs from the shipped IJG
library. This causes `JPEG parameter struct mismatch` errors and missing
JPEG images in EPUBs, even when the JPEG version numbers match. The Kobo
build script checks for these headers and recompiles JPEG consumers to avoid
reusing objects built with the wrong configuration.

### Distribution

```sh
./dist.sh
```

## Kindle Voyage

See the [Kindle Voyage build guide](../tools/kindle-build/README.md) for the
static ARMv7 build, KUAL ZIP, and upgrade steps.

## Developer Tools

See [Host development](#host-development) for what `cargo test` and the emulator need.

### Importer

You can install the importer with:
```sh
mise run host-libs
./install-importer.sh
```


## Reproducible Kobo build (reader-kobo)

```sh
mise run build
```

It runs `./build.sh` then `./dist.sh` (`tools/kobo-build.sh`) and produces `dist/`. [SSH access](SSH.md#installing-a-build) says how to install it on an e-reader without a cable. It needs [mise](https://mise.jdx.dev), the system packages of [Host development](#host-development) (`mise run` first installs every tool of `mise.toml`, MuPDF included), `wget`, `jq` and `unzip`; the toolchain described under « reader-kobo / Preliminary » above is upstream Plato's way and is not needed.

The koxtoolchain `kobov4` (`arm-linux-gnueabihf-*`) and `patchelf` are tools of the `build` task in `mise.toml`, pinned by SHA-256. mise downloads them (about 100 MB) at the first `mise run build`, one copy for all worktrees; `mise install`, the tests and the hooks do not. To move one, change its version, URL and checksum there: Renovate does not.

`READER_KOBO_VERSION=AAAA.M.N` sets the version shown in « À propos » and sent to reader-hub; without it the build is `dev`. `dist.sh` writes `dist/MANIFEST` (`sha256sum` format, every shipped file): the over-the-air update checks the files against it and keeps, as the user's, any file it does not list.

## Releases (reader-kobo)

`.github/workflows/reader-kobo-release.yml` builds the package on GitHub with `mise run build`, so with the Rust, cross toolchain and `patchelf` of `mise.toml`; the workflow pins mise itself, without cache, and Plato's `0.9.45` release by SHA-256 (MuPDF's sources, used only for the wrapper's headers, fetched by `thirdparty/download.sh` as in a local build), checks it with `tools/release_check.py` (ARM hard-float, GLIBC ≤ 2.18, no `.note.ABI-tag`, needed libraries shipped, version in the binary, `MANIFEST` matching), and publishes `reader-kobo-<version>-kobo.zip` (the contents of `dist/`) and `SHA256SUMS`. reader-hub offers it to the e-readers (board `kobo`).

- Release: tag a commit of `main` with `kobo-AAAA.M.N` (greater than the latest release) and push the tag. The release is published once built. Push one tag at a time: GitHub keeps only one waiting run, and cancels the others.
- Dry run: run the workflow by hand with a version; it builds `main` and leaves a draft release, to delete by hand before tagging that version.
- The `build` job turns off, in `MISE_DISABLE_TOOLS`, the tools of `mise.toml` that only the tests and the hooks need: add a new one there.
- A pull request touching the build scripts, `mise.toml` or the workflow builds the package without releasing it (artifact `release`).
- Releases are never edited: a bad release is replaced by the next version.
- `READER_KOBO_TEST_CRASH=1 mise run build` builds a reader-kobo that exits before its first screen, to try the rollback of an update on a device. The release workflow refuses to build with it.
- `python3 -m unittest discover -s contrib/tests` runs the tests of `contrib/plato.sh` and `contrib/reader-kobo-launch.sh` (restart, USB sharing, update switch and rollback); `mise run test:scripts` runs them, as the `rust tests` workflow does.
- `python3 -m unittest discover -s tools/tests` runs the tests of `tools/install_dictionaries.py` (the dictionary installer); `mise run test:scripts` runs them too.

## Host development

`mise.toml` holds the tools (Rust, prek, shellcheck, MuPDF) and the tasks; the commit hooks and the CI run the same tasks. Install [mise](https://mise.jdx.dev) and the system packages (`tools/check-system-deps.sh` names the missing ones), then:

```sh
mise run setup
```

It checks the packages and installs the commit hooks, for every worktree of the clone.

| Task | Does |
|---|---|
| `mise run lint` | `lint:shell`: shellcheck, Kindle scripts aside. `lint:rust`: Clippy, without its style and complexity groups. |
| `mise run test` | `test:rust`: `cargo test --workspace`. `test:scripts`: the Python tests of `contrib/` and `tools/`. |
| `mise run emulator` | The emulator in a window. `tools/emu-start.sh` starts it headless; `tools/emu` drives it. |
| `mise run e2e` | The [end-to-end scenarios](../tools/e2e/README.md). |
| `mise run build` | The [Kobo build](#reproducible-kobo-build-reader-kobo). |

- mise compiles MuPDF as static libraries when it installs it, one copy for all worktrees. After changing its `make` options: `mise install --force http:mupdf`, then `cargo clean -p plato-core` in each worktree.
- The tasks that compile for the host first build the MuPDF wrapper in `target/`; plain `cargo` works from then on.
- The `rust tests` workflow runs every hook on all files (`prek run --all-files`); `contrib tests` runs the tests of `contrib/` with BusyBox ash. The `reader_hub_integration` tests are `#[ignore]`d everywhere: they need reader-hub's local stack (see the file's header to run them).
