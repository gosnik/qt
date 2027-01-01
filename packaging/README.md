# Packaging

Everything needed to turn a release build of `qt` (GUI, crate `qt-app`) and `qt-cli`
into installable packages. Both binaries always ship together: subagent workers, the
memory pre-handler and Dreaming start the `qt-cli` that sits next to the running `qt`.

| Platform | Artifacts (in `target/dist/`) | Tool |
| --- | --- | --- |
| Linux | `qt-<ver>-<triple>.tar.gz`, `.AppImage`, `.deb` | `package.sh` (tarball), cargo-packager (`appimage`, `deb`) |
| macOS | `qt-<ver>-<triple>.app.zip` (ad hoc signed `qt.app`) | cargo-packager (`app`), `ditto` |
| Windows | `qt-<ver>-<triple>.zip`, `.msi` | `package.sh` (zip), cargo-packager (`wix`) |

Each `package.sh` run also writes `SHA256SUMS-<triple>.txt`.

## Layout

| Path | Purpose |
| --- | --- |
| `scripts/package.sh` | Builds `-p qt-app -p qt-cli` in release mode and produces the artifacts above (bash; Git Bash on Windows). `--help` lists the options. |
| `icons/generate.py` | Draws the icon (original artwork: a "q" ring and an amber block cursor) and writes the SVG, PNG, Windows ICO and macOS ICNS assets. Needs Pillow. |
| `linux/qt.desktop` | Desktop entry shipped in the tarball (`Icon=qt`, `StartupWMClass=qt`). |
| `linux/qt.desktop.hbs` | Same entry as a cargo-packager template, used for the AppImage and `.deb`. |
| `linux/install.sh` | Installs an unpacked tarball into `PREFIX` (default `~/.local`); `--uninstall` removes it. |

The packager configuration lives in `crates/qt-app/Cargo.toml` under
`[package.metadata.packager]` (product name `qt`, identifier `dev.qt-agent.qt`, both
binaries, icons, desktop template, macOS baseline 10.15.7, WiX `en-US`).

The app id is `qt` on every platform: the Bevy window sets `app_id = "qt"`, the desktop
file is `qt.desktop`, and the icon is installed as `hicolor/*/apps/qt.png` plus
`hicolor/scalable/apps/qt.svg`, so Wayland and X11 docks match the window to its entry.

## Add qt to your launcher

Open **Settings → General** in qt and choose the launcher action for your platform.
The action works with your current account.

| Platform | Action | Result |
| --- | --- | --- |
| Linux | **Add to Applications Menu** | Writes `qt.desktop` and hicolor icons under `${XDG_DATA_HOME:-$HOME/.local/share}`. Keep the executable or AppImage at its registered location, or run the action again after moving it. |
| macOS | **Add to Applications** | Uses qt in Applications when it is already there, or copies it to `~/Applications/qt.app`. For a Cargo build, build both binaries together with `cargo build -p qt-app -p qt-cli`. |
| Windows | **Add to Start Menu** | Uses the existing MSI shortcut when it targets this copy of qt, or creates a shortcut under your Start menu's Programs folder. Keep the unpacked binaries together at their registered location, or run the action again after moving them. |

### Windows shortcut verification

The native COM test writes only under a temporary directory. It copies the GUI executable to two paths with spaces and checks its version, registration, icon, arguments, working directory, repeated registration and repair of stale user links. A matching common installer shortcut may keep the installer’s own icon and working directory. A stale user shortcut can shadow that common entry, so QT repairs the user link first.

Run the following in PowerShell with the GUI already built. Set the executable variable to the packaged copy to check a distribution.

```powershell
$env:QT_SHORTCUT_TEST_ROOT = $env:TEMP
$env:QT_SHORTCUT_TEST_EXE = (Resolve-Path target/debug/qt.exe).Path
cargo test --locked -p qt-app --bin qt launcher::windows::tests::native_shortcuts_in_disposable_folders -- --ignored --exact --test-threads=1
```

On dell the native MSVC harness ran the workspace test with the packaged 0.1.0 GUI, using the production launcher module (SHA-256 prefix a470c722) and workspace test (61f90006). One test ran and passed. No known-folder lookup, actual Start menu update or graphical launch was involved. Hosted Windows CI has a separate step that checks the named test ran.

## Portable Windows release from dell

Run from a Linux checkout with Git, Cargo, tar, Python 3.11+ and OpenSSH.
Check that `ssh dell hostname` works and that the host key is trusted.

```sh
git submodule update --init third_party/llama.cpp
python3 packaging/scripts/build-windows.py
(cd target/dist && sha256sum -c qt-*-x86_64-pc-windows-msvc.zip.sha256)
```

Share the ZIP in `target/dist/` and provide its SHA-256 through a trusted
channel. Recipients extract the whole folder and open `qt.exe`. The unsigned
bundle includes the sibling CLI, CPU llama.cpp support, an icon, quick start,
novel guide and third-party notices. It contains no models or user settings.
Review the notices before publication. Some crates provide only a license
identifier in their published sources.

The script sends tracked build inputs from the working tree, including local
edits, and the llama.cpp revision pinned by HEAD. Stage new source files first.
Use `--dist PATH` to choose another local output directory or `--host ALIAS`
for another Windows OpenSSH machine configured like dell.

The builder needs Windows PowerShell 5.1, tar.exe, Rust via rustup with the
x86_64-pc-windows-msvc toolchain, and dell's existing user-local tools under
`%USERPROFILE%\cc-build-tools` (release-msvc/link.exe, llvm-mingw-*/bin,
sdkroot/crt and sdkroot/sdk). The first run fetches Cargo dependencies and
digest-pinned Windows CMake, Ninja and libclang wheels from PyPI. It sends
those inputs to `%USERPROFILE%\qt-release` and caches them by lockfile and
tool versions. Cargo runs frozen on Windows. The script keeps build outputs
for subsequent runs and removes its own job directory after successful retrieval.

If SSH disconnects, keep the job identifier printed at startup. Check the
original Windows process before attempting another build. When the original
job has finished, use the same source version and retrieve its verified ZIP
with the printed identifier in place of the example below.

```sh
python3 packaging/scripts/build-windows.py --host dell --retrieve job-012345abcdef
```

This command reads the receipt and downloads the existing ZIP. It never
starts another build or deletes that job. A missing receipt means the builder
has yet to certify the extracted binaries. Check the original job for a
failure or a build still in progress. The download must match the recorded
SHA-256, six file names and CRCs before replacing a local release. Failed
jobs can retain source and build inputs on the private builder. Remove only
the specific job directory after checking the process has ended and the
needed artifacts have been recovered.

Before returning the ZIP, the builder checks DLL imports, extracts the archive
and runs both programs with `--version` using only Windows directories on PATH.
The runtime check reads ordinary and delay-loaded imports on both x64 executables,
rejects dynamic VC runtimes and requires declared operating system DLLs or
bundled dependencies. This covers static imports. Native drivers and libraries
loaded by application code still require runtime testing. The controller
verifies the downloaded SHA-256 and ZIP integrity. Test the GUI
on a desktop with a working graphics driver before publishing a release.

## Local build

Prerequisites: the toolchain and system packages from the top-level README's "Build"
section, the llama.cpp submodule (`git submodule update --init third_party/llama.cpp`),
and cargo-packager:

```sh
cargo install cargo-packager --version 0.11.8 --locked
```

Then, from the repository root:

```sh
QT_LLAMA_GPU_BACKENDS=cpu packaging/scripts/package.sh            # host defaults
packaging/scripts/package.sh --skip-build --formats deb           # reuse target/release
packaging/scripts/package.sh --formats none                       # tarball / zip only
CARGO_PACKAGER=/path/to/cargo-packager packaging/scripts/package.sh
```

The script uses `CARGO_TARGET_DIR` when set. It builds in a private staging
directory under `--dist` and replaces the matching artifacts after every
requested format succeeds. Other versions, platforms and unrelated files
stay in place. The per-target checksum file lists only this invocation's
artifacts. Use a new output directory for a clean release upload. Run
`bash packaging/scripts/test-package.sh` on Linux to check preservation on
failure without building QT.

Two checkouts can share a Cargo target directory. The native llama.cpp build
uses the existing CMake cache when its source paths, output directory and
requested generator match. Otherwise it selects a separate directory under
Cargo’s build output. This also applies to the CPU fallback. Switching source
paths can therefore require more disk space and a new native compilation.
See the [relocation check](../docs/audit-e0.md#shared-cargo-build-directories).

`QT_LLAMA_GPU_BACKENDS` (and the other `QT_LLAMA_*` variables) are forwarded to the
llama.cpp build. Pick a backend the target machines have: `cpu` is portable, `vulkan`
needs `libvulkan-dev`, `spirv-headers` and `glslc` at build time and a Vulkan driver at
run time; macOS `auto` builds Metal. `GGML_NATIVE` is always off, so CPU code is not tied
to the build machine.

Notes per format:

- **AppImage** uses QT's `packaging/linux/AppRun`, which preserves the caller's
  working directory and starts the bundled executable with its library path.
  Packaging uses a job-private cache; it copies the two linuxdeploy tools from
  the user cache when present and downloads missing tools into the private cache.
  It never changes the user's cached AppRun or tools. Set
  `APPIMAGE_EXTRACT_AND_RUN=1` in environments without FUSE.
- **.deb:** pure cargo-packager, no downloads. Installs `/usr/bin/qt`, `/usr/bin/qt-cli`,
  `/usr/share/applications/qt.desktop` and the hicolor icons, and depends on the
  libraries above (`libvulkan1 | libegl1`, `libwayland-client0`, ...).
- **macOS .app:** the ad hoc signature covers local bundle integrity.
  The build has no Developer ID or Apple notarization. Gatekeeper may
  prevent launch after download.
  `qt.app/Contents/MacOS/` contains both `qt` and `qt-cli`. The packager uses
  the same `qt.icns` as Add to Applications. See [macOS package verification](#macos-package-verification).
- **Windows .msi:** cargo-packager downloads the WiX 3 toolset on first use. The MSI
  installs `qt.exe` and `qt-cli.exe` into one directory and adds Start-menu and desktop
  shortcuts. Release builds of `qt.exe` use the Windows GUI subsystem (no console window).
  The Windows SDK resource compiler or a compatible tool embeds the icon in `qt.exe`.

### Windows installer checks

Use Python 3.11 or newer and cargo-packager 0.11.8 installed from source.
`windows-msi.py` checks the original WiX template digest in Cargo's registry,
then puts both executables in the required application feature. The generated
configuration resolves binaries beside itself. The ZIP and MSI carry the same
writing guide and third-party notices. The MSI creates shortcuts and requires
machine-wide installation privileges. The portable ZIP requires no installer.

To check a **trusted local build** in Windows PowerShell, extract its portable
ZIP first, then pass the extracted folder and a fresh directory to

```powershell
./packaging/scripts/check-windows-msi.ps1 -Msi ./qt.msi -Payload ./qt-0.1.0-x86_64-pc-windows-msvc -Version 0.1.0 -Scratch ./qt-admin
```

This inspects the MSI database, creates an administrative image with
`msiexec /a`, compares the four file hashes and checks both executable loads.
It also checks the stable upgrade identity, equal-version replacement,
downgrade blocking, mandatory main program, shortcut destinations, working
directories and removal sequence. The release workflow repeats startup and
import checks on the administrative image. It runs
`test-windows-msi.ps1` against four disposable copies with intentionally
broken metadata and requires refusal before extraction.

The checker leaves the image and log available for inspection. Interactive install,
shortcut launch, upgrades and removal require separate Windows testing.

## Changing the icon

Edit the geometry or colours at the top of `icons/generate.py`, run
`python3 packaging/icons/generate.py`, and commit the regenerated files. CI checks that
`qt.svg` matches the script.

## CI

- `.github/workflows/ci.yml`: rustfmt; clippy (`-D warnings`), build and test of the whole
  workspace on Ubuntu 24.04, macOS 14 (arm64) and Windows 2022 with the llama.cpp submodule
  (`QT_LLAMA_REQUIRE=1`, CPU backend on Linux/Windows, Metal on macOS); validation of the
  desktop entry, packaging scripts (shellcheck) and icon source.
- `.github/workflows/release.yml`: on `v*` tags or manual dispatch, runs `package.sh` on
  the three platforms, smoke-tests both packaged executables with `--version`, and uploads
  `target/dist/*` as workflow artifacts. It does not create a GitHub release.

The startup check requires Python 3.11 or newer. Run
`python packaging/scripts/check-startup.py PATH_TO_BIN_DIRECTORY` from the
repository root. It checks the GUI and CLI versions against the workspace
manifest and prints their SHA-256 hashes and configured build backend. The backend label records the build environment. It does not probe the graphics hardware. CI checks the extracted portable,
Debian and AppImage pairs on Linux, the app bundle on macOS, and the ZIP and
administrative MSI image on Windows. The GUI exits before display initialization
for this check. Interactive desktop, graphics backend and native installation
qualification remain separate.

### macOS package verification

On a native Mac, install the Xcode command line tools, Python 3.11 or newer
and cargo-packager 0.11.8. From the repository root, with the pinned llama.cpp
submodule available, run the following in Bash.

```sh
set -euo pipefail
export QT_LLAMA_REQUIRE=1 QT_LLAMA_GPU_BACKENDS=auto
bash packaging/scripts/package.sh --formats app
triple=$(rustc -vV | sed -n 's/^host: //p')
(cd target/dist && shasum -a 256 -c "SHA256SUMS-$triple.txt")
scratch=$(mktemp -d)
archives=(target/dist/qt-*-"$triple".app.zip)
test "${#archives[@]}" = 1
ditto -x -k "${archives[0]}" "$scratch/Extracted release"
export QT_TEST_MAC_BUNDLE="$scratch/Extracted release/qt.app"
export QT_TEST_MAC_BIN_DIR="$PWD/target/release"
python3 packaging/scripts/check-startup.py "$QT_TEST_MAC_BUNDLE/Contents/MacOS"
python3 packaging/scripts/test-macos-app.py "${archives[0]}" "$QT_TEST_MAC_BIN_DIR" --arch "$(uname -m)"
cargo test --locked -p qt-app --bin qt launcher::macos::tests -- --include-ignored --test-threads=1
```

The configuration uses the highest of the manifest baseline and the two
Mach-O deployment targets. The helper checks each CPU architecture and
rejects linked libraries outside the system directories. It gives the
packager an explicit binary directory and the existing ICNS artwork.
The shared PNG set includes a 48-pixel size that 0.11.8 cannot convert.
The script compares both staged executables to the release build before
signing. It then seals the bundle using `codesign --sign -` and extracts
the ZIP into a temporary path with spaces. The checks cover identity,
version, minimum OS, icon bytes and executable permissions. Since the
signature changes the main executable, the checker recreates the seal on
a separate copy of the release binaries and compares both SHA-256 hashes.
It also requires strict verification of the extracted bundle and nested code.

The separate test changes the identifier, executable name, OS minimum,
CLI mode and CLI contents in disposable copies. The native launcher tests
install the extracted application and the standalone pair into temporary
homes, check the copied executables and repeat installation. They leave
incomplete and unrelated destinations intact. No Finder launch or changes
to a user's Applications folder are required. These checks leave Developer ID signing,
notarization, quarantine, GUI startup and installed interactions separate.

#### Apple silicon result

On macbook, macOS 26.6.2 arm64, Rust 1.98.1 and cargo-packager 0.11.8
produced QT 0.1.0 with the Metal backend. The [release receipt](../docs/workspace-examples/macos-release/arm64.txt)
covers the 70,426,438-byte ZIP. The build used the 3bd0a8d6 release inputs
with the updated macOS launcher and packaging scripts. Both binaries
required macOS 11.0. The extracted bundle passed strict nested signature
verification and both version commands. All four launcher tests and five
archive rejection checks passed. The first unsigned rehearsal had passed
startup but failed strict verification because its resources lacked a seal.
The ad hoc signed ZIP supersedes that rehearsal.

### Linux package verification

On Linux x86-64 the 0.1.0 qualification used a CPU release pair built with
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --locked --release -j4 -p qt-app -p qt-cli`.
The two executables had SHA-256 prefixes `1fb5a6ea` and `c7ecc1bf`.
The default package command ran with `--skip-build`, cargo-packager 0.11.8,
a separate Cargo target directory and an output path containing spaces.
The three checksums verified, and an unrelated sentinel survived both a
failed AppImage build and the successful retry.

| Artifact | SHA-256 | Local check |
| --- | --- | --- |
| AppImage | `b2daa6b7bf03796021f0de175ebc08bbc5a063a3be396214b6d9a014104b4559` | Direct extract-and-run version, extracted AppRun and CLI |
| Debian | `0a7619069386419d15e9abd1ec494eba441f6a9eb9a48cf4847febac2f809380` | Extracted with dpkg-deb and compared both binaries |
| Portable | `727c2164f3ef8e04f21e8beb0abaed070fbb56b6978cd60d8213295257c63b70` | Extracted with tar and compared both binaries |

All three desktop entries passed desktop-file-validate.
[The isolated Story Memory check](../sdk/check-context-reasons.py) used the
extracted Debian and AppImage binaries on separate private displays. Each
preview included two explanations, and each loopback request included only
the reviewed content. This run used the build host and left system packages
unchanged. Clean-machine compatibility and the hosted release workflow are
separate checks.

### AppImage launcher working directory

The owner141 Linux AppImage used the existing owner135 release binaries and the
QT-owned AppRun. On an isolated X11 display and home, direct launch without
`--cwd` opened the caller's project, and the twice-registered GIO launcher
opened the configured home. The GIO window painted and its command palette
responded to Ctrl+K. The process working directories matched those locations;
the AppImage was in a directory containing spaces. The image SHA-256 was
`47555e36301352ee3ba6426c1861bead1c04cb43272546ef7d596051d696db04`.
This Linux check does not qualify macOS or Windows launcher behavior.

### Local Flatpak for Linux x86_64

The optional [Flatpak build](scripts/flatpak.sh) uses the installed
`org.freedesktop.Platform//24.08`, the Flatpak CLI, desktop-file-utils and
QT's usual host build tools. It does not install a runtime, change system
repositories or require flatpak-builder. Run it from the project root.

```sh
QT_FLATPAK_EDITOR_CHECK="$PWD/target/flatpak-smoke" \
    packaging/scripts/flatpak.sh target/dist
(cd target/dist && sha256sum -c qt-*-x86_64-unknown-linux-gnu.flatpak.sha256)
```

The optional editor check needs the [private X11 harness](../sdk/check-flatpak-editor.py),
including Xvfb, ImageMagick, Tesseract and a Vulkan driver. Both binaries
must pass eager symbol resolution in the selected runtime. The GUI link
selects that runtime's math library because newer Linux hosts can request
symbols unavailable in 24.08. For prebuilt executables set
`QT_FLATPAK_BIN_DIR` to a directory containing both compatible binaries.
A runtime mismatch stops the build before it replaces an existing bundle.

The unsigned bundle uses `dev.qt_agent.qt`. Flatpak disallows a hyphen in
the middle component of QT's standard bundle ID. It exports the app icon
and desktop entry, uses Wayland with X11 fallback, and grants GPU, IPC and
network access. The sandbox persists its own `~/.qt`. Its default project
folder grant is the QT subdirectory of Documents. Grant additional project
folders explicitly through Flatpak. The CLI is also available as
`flatpak run --command=qt-cli dev.qt_agent.qt`.

Build export and verification use temporary local repositories under
`TMPDIR`. The script imports the completed bundle into a second temporary
repository before publishing it alongside its SHA-256 file. This does not
register an installed application. The standard package script and hosted
workflow still produce their original formats.

The [installed editor check](../docs/workspace-examples/flatpak-writing.png) ran
with a disposable user installation, a private session bus and a temporary
project folder. The test disabled network, portal and accessibility bus
access. It checked the original user installation list and document portal
mount again afterwards. It leaves the normal installation untouched.

```sh
python3 sdk/check-flatpak-editor.py --bundle \
  target/dist/qt-0.1.0-x86_64-unknown-linux-gnu.flatpak target/flatpak-installed
```

The verified local 0.1.0 bundle SHA-256 was
`09adbaa34740bc7372ff5ad03d8f77e62cc1f628700933599c003851aeb9d044`.
The installed CLI reported 0.1.0. The GUI saved a heading edit with the
Markdown marker and following paragraph intact. Bundle hashes can vary with
the export timestamp.
