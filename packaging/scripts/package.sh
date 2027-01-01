#!/usr/bin/env bash
# Build qt (GUI) and qt-cli in release mode and package them for the host
# platform. Used by .github/workflows/release.yml and for local builds.
#
# Usage: packaging/scripts/package.sh [--skip-build] [--formats LIST] [--dist DIR]
#
#   --skip-build    reuse target/<triple>/release binaries (or target/release)
#   --formats LIST  comma list overriding the defaults below; "none" packages
#                   only the archive (tar.gz / zip) without cargo-packager
#   --dist DIR      output directory (default: target/dist)
#
# Defaults per host:
#   Linux   qt-<ver>-<triple>.tar.gz + AppImage + .deb   (cargo-packager: appimage,deb)
#   macOS   qt-<ver>-<triple>.app.zip (ad hoc signed .app)   (cargo-packager: app)
#   Windows qt-<ver>-<triple>.zip + .msi                (cargo-packager: wix)
#
# Environment:
#   CARGO_PACKAGER   cargo-packager command (default: "cargo packager")
#   CARGO_TARGET     optional target triple passed to cargo build / packager
#   QT_LLAMA_*       forwarded to the qt-llama-sys build (see README "Build")
#
# The AppImage step uses a private cache, seeding available linuxdeploy tools
# from the user cache; cargo-packager downloads missing tools. The WiX step
# downloads the WiX 3 toolset. Everything else works offline.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SKIP_BUILD=0
FORMATS=""
DIST="$ROOT/target/dist"

while [ $# -gt 0 ]; do
    case "$1" in
        --skip-build) SKIP_BUILD=1 ;;
        --formats) FORMATS="${2:?--formats needs a value}"; shift ;;
        --formats=*) FORMATS="${1#*=}" ;;
        --dist) DIST="${2:?--dist needs a value}"; shift ;;
        --dist=*) DIST="${1#*=}" ;;
        -h|--help) sed -n '2,25p' "$0"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

cd "$ROOT"
if [ -f "${CARGO_PACKAGER:-}" ]; then
    PACKAGER=("$CARGO_PACKAGER")
else
    read -r -a PACKAGER <<< "${CARGO_PACKAGER:-cargo packager}"
fi

HOST_TRIPLE="$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')"
TRIPLE="${CARGO_TARGET:-$HOST_TRIPLE}"
# [workspace.package] version (CR stripped for Windows checkouts).
VERSION="$(tr -d '\r' < Cargo.toml | sed -n 's/^version = "\(.*\)"$/\1/p' | head -n1)"
if [ -z "$VERSION" ]; then
    echo "could not read the workspace version from Cargo.toml" >&2
    exit 1
fi
STEM="qt-$VERSION-$TRIPLE"

case "$(uname -s)" in
    Linux) PLATFORM=linux; EXE="" ; DEFAULT_FORMATS="appimage,deb" ;;
    Darwin) PLATFORM=macos; EXE="" ; DEFAULT_FORMATS="app" ;;
    MINGW*|MSYS*|CYGWIN*) PLATFORM=windows; EXE=".exe"; DEFAULT_FORMATS="wix" ;;
    *) echo "unsupported host: $(uname -s)" >&2; exit 1 ;;
esac
FORMATS="${FORMATS:-$DEFAULT_FORMATS}"

BUILD_ARGS=(--release --locked -p qt-app -p qt-cli)
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
if [ "$PLATFORM" = windows ]; then
    TARGET_DIR="$(cygpath -am "$TARGET_DIR")"
elif [[ "$TARGET_DIR" != /* ]]; then
    TARGET_DIR="$ROOT/$TARGET_DIR"
fi
# cargo-packager 0.11.8 derives this from cargo metadata in crates/qt-app.
export CARGO_TARGET_DIR="$TARGET_DIR"
BIN_DIR="$TARGET_DIR/release"
if [ -n "${CARGO_TARGET:-}" ]; then
    BUILD_ARGS+=(--target "$CARGO_TARGET")
    BIN_DIR="$TARGET_DIR/$CARGO_TARGET/release"
fi

if [ "$SKIP_BUILD" -eq 0 ]; then
    cargo build "${BUILD_ARGS[@]}"
fi
for bin in qt qt-cli; do
    if [ ! -f "$BIN_DIR/$bin$EXE" ]; then
        echo "missing $BIN_DIR/$bin$EXE (build with: cargo build --release -p qt-app -p qt-cli)" >&2
        exit 1
    fi
done

# Build on the destination filesystem and publish only verified outputs.
# A shared dist folder can contain earlier releases and other platforms.
mkdir -p -- "$DIST"
OUTPUT="$(cd -- "$DIST" && pwd -P)"
WORK="$(mktemp -d "$OUTPUT/.qt-package.XXXXXXXX")"
trap 'rm -rf -- "$WORK"' EXIT
STAGE="$WORK/stage"
DIST="$WORK/dist"
mkdir -p "$STAGE" "$DIST"

# --- portable archive -------------------------------------------------------
case "$PLATFORM" in
    linux)
        dir="$STAGE/$STEM"
        mkdir -p "$dir/bin" "$dir/share/applications" "$dir/share/icons/hicolor/scalable/apps"
        install -m 0755 "$BIN_DIR/qt" "$BIN_DIR/qt-cli" "$dir/bin/"
        install -m 0644 packaging/linux/qt.desktop "$dir/share/applications/qt.desktop"
        install -m 0644 packaging/icons/qt.svg "$dir/share/icons/hicolor/scalable/apps/qt.svg"
        for png in packaging/icons/png/qt-*.png; do
            size="${png##*/qt-}"; size="${size%.png}"
            mkdir -p "$dir/share/icons/hicolor/${size}x${size}/apps"
            install -m 0644 "$png" "$dir/share/icons/hicolor/${size}x${size}/apps/qt.png"
        done
        install -m 0755 packaging/linux/install.sh "$dir/install.sh"
        install -m 0644 README.md "$dir/README.md"
        tar -C "$STAGE" -czf "$DIST/$STEM.tar.gz" "$STEM"
        ;;
    windows)
        dir="$STAGE/$STEM"
        mkdir -p "$dir"
        cp "$BIN_DIR/qt.exe" "$BIN_DIR/qt-cli.exe" packaging/windows/START-HERE.txt docs/novels.md packaging/icons/qt.ico "$dir/"
        python packaging/scripts/windows_notices.py "$dir/THIRD-PARTY-NOTICES.txt"
        # Check the actual staged executables before creating either package.
        powershell.exe -NoProfile -NonInteractive \
            -File "$(cygpath -w "$ROOT/packaging/scripts/check-windows-runtime.ps1")" \
            -BinDirectory "$(cygpath -w "$dir")" -Version "$VERSION"
        # Write exactly the portable payload, without a directory entry or
        # platform-specific separators, as in build-windows.py.
        python - "$dir" "$DIST/$STEM.zip" "$STEM" <<'PY'
from pathlib import Path
import sys
import zipfile

source, archive, stem = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
names = ("qt.exe", "qt-cli.exe", "qt.ico", "novels.md", "START-HERE.txt", "THIRD-PARTY-NOTICES.txt")
with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as output:
    for name in names:
        output.write(source / name, f"{stem}/{name}")
PY
        ;;
    macos) ;; # the .app bundle below is the macOS archive
esac

# --- cargo-packager formats -------------------------------------------------
if [ "$FORMATS" != "none" ]; then
    # Keep cargo-packager's downloads and our AppRun private to this job.
    # Seed only its two reusable tools; never modify the user's cache.
    if [[ "$PLATFORM" == linux && ",$FORMATS," == *,appimage,* ]]; then
        user_tools="${XDG_CACHE_HOME:-$HOME/.cache}/.cargo-packager/AppImage"
        private_tools="$WORK/cache/.cargo-packager/AppImage"
        mkdir -p "$private_tools"
        case "$TRIPLE" in
            x86_64-*) arch=x86_64; deploy_arch=x86_64 ;;
            aarch64-*) arch=aarch64; deploy_arch=aarch64 ;;
            i?86-*) arch=i686; deploy_arch=i386 ;;
            arm*-*) arch=armhf; deploy_arch=arm ;;
            *) echo "unsupported AppImage target: $TRIPLE" >&2; exit 1 ;;
        esac
        for tool in "linuxdeploy-$deploy_arch.AppImage" linuxdeploy-plugin-appimage.AppImage; do
            if [ -f "$user_tools/$tool" ]; then
                install -m 0755 "$user_tools/$tool" "$private_tools/$tool"
            fi
        done
        install -m 0755 packaging/linux/AppRun "$private_tools/AppRun-$arch"
        export XDG_CACHE_HOME="$WORK/cache"
    fi
    PACKAGER_OUT="$WORK/packager"
    PACKAGER_DIR=crates/qt-app
    PACKAGER_ARGS=(--release --formats "$FORMATS" --out-dir "$PACKAGER_OUT")
    if [ -n "${CARGO_TARGET:-}" ]; then
        PACKAGER_ARGS+=(--target "$CARGO_TARGET")
    fi
    if [ "$PLATFORM" = windows ]; then
        # Build the installer from the same staged files as the portable archive.
        python packaging/scripts/windows-msi.py "$ROOT" "$dir"
        PACKAGER_DIR="$dir"
        PACKAGER_ARGS+=(--config qt.json)
    else
        PACKAGER_ARGS+=(--binaries-dir "$BIN_DIR")
        if [ "$PLATFORM" = macos ]; then
            config="$(python3 packaging/scripts/macos-app.py "$BIN_DIR" "$TRIPLE")"
            PACKAGER_ARGS+=(--config "$config")
        fi
    fi
    (cd "$PACKAGER_DIR" && "${PACKAGER[@]}" "${PACKAGER_ARGS[@]}")

    shopt -s nullglob
    for appimage in "$PACKAGER_OUT"/*.AppImage; do
        cp "$appimage" "$DIST/$STEM.AppImage"
    done
    for deb in "$PACKAGER_OUT"/*.deb; do
        cp "$deb" "$DIST/$STEM.deb"
    done
    for msi in "$PACKAGER_OUT"/*.msi; do
        cp "$msi" "$DIST/$STEM.msi"
    done
    for app in "$PACKAGER_OUT"/*.app; do
        for bin in qt qt-cli; do
            if [ ! -x "$app/Contents/MacOS/$bin" ]; then
                echo "$app is missing Contents/MacOS/$bin" >&2
                exit 1
            fi
        done
        python3 packaging/scripts/macos-app.py "$BIN_DIR" "$TRIPLE" --seal "$app"
        # ditto keeps the bundle's symlinks, permissions and resource forks.
        ditto -c -k --sequesterRsrc --keepParent "$app" "$DIST/$STEM.app.zip"
        python3 packaging/scripts/macos-app.py "$BIN_DIR" "$TRIPLE" --verify "$DIST/$STEM.app.zip"
    done
    shopt -u nullglob
    IFS=, read -r -a requested <<< "$FORMATS"
    for format in "${requested[@]}"; do
        case "$format" in
            appimage) suffix=AppImage ;;
            deb) suffix=deb ;;
            wix) suffix=msi ;;
            app) suffix=app.zip ;;
            *) echo "unsupported package format: $format" >&2; exit 1 ;;
        esac
        if [ ! -s "$DIST/$STEM.$suffix" ]; then
            echo "packager produced no $format package" >&2
            exit 1
        fi
    done
elif [ "$PLATFORM" = macos ]; then
    echo "macOS requires the app format" >&2
    exit 1
fi

# --- checksums --------------------------------------------------------------
(
    cd "$DIST"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum -- * > "SHA256SUMS-$TRIPLE.txt"
    else
        shasum -a 256 -- * > "SHA256SUMS-$TRIPLE.txt"
    fi
)
for artifact in "$DIST"/*; do
    if [ -d "$OUTPUT/${artifact##*/}" ]; then
        echo "a directory occupies the package filename: ${artifact##*/}" >&2
        exit 1
    fi
done
# Publish the checksum last so an interrupted replacement is detectable.
for artifact in "$DIST"/"$STEM".* "$DIST/SHA256SUMS-$TRIPLE.txt"; do
    mv -f -- "$artifact" "$OUTPUT/"
    printf 'Published %s\n' "$OUTPUT/${artifact##*/}"
done
