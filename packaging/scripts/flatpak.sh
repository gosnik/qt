#!/usr/bin/env bash
# Build a local x86_64 Flatpak against the installed Freedesktop Platform.
# Usage: packaging/scripts/flatpak.sh [OUTPUT_DIRECTORY]
# QT_FLATPAK_BIN_DIR can point at a prebuilt compatible qt and qt-cli pair.
set -euo pipefail

cd "$(dirname "$0")/../.."
[[ $# -le 1 && $(uname -sm) == "Linux x86_64" ]] || {
    echo "Usage on x86_64 Linux: $0 [OUTPUT_DIRECTORY]" >&2; exit 2
}
dest=${1:-target/dist}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd -P)
work=$(mktemp -d "$dest/.qt-flatpak.XXXXXXXX")
repos=$(mktemp -d)
trap 'rm -rf -- "$work" "$repos"' EXIT
id=dev.qt_agent.qt
runtime=org.freedesktop.Platform
branch=24.08
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
[[ -n $version ]]
name=qt-$version-x86_64-unknown-linux-gnu.flatpak
platform=$(flatpak info --show-location "$runtime//$branch")
stage="$work/build"
flatpak build-init "$stage" "$id" "$runtime" "$runtime" "$branch"
files="$stage/files"
mkdir -p "$files/bin" "$files/share/applications"
if [[ -z ${QT_FLATPAK_BIN_DIR:-} ]]; then
    # The host libm can supply newer symbol versions than the runtime.
    # Keep Cargo's unified app/CLI features. Only the graphical executable
    # needs the runtime math library, verified below for both binaries.
    mkdir "$work/link"
    ln -s "$platform/files/lib/x86_64-linux-gnu/libm.so.6" "$work/link/libm.so"
    cargo build --locked --release -p qt-app -p qt-cli
    cargo rustc --locked --release -p qt-app --bin qt -- -L "native=$work/link"
    install -m 0755 "${CARGO_TARGET_DIR:-target}"/release/{qt,qt-cli} "$files/bin/"
else
    install -m 0755 "$QT_FLATPAK_BIN_DIR"/{qt,qt-cli} "$files/bin/"
fi
for bin in qt qt-cli; do
    actual=$(flatpak build --runtime --env=LD_BIND_NOW=1 "$stage" "/app/bin/$bin" --version)
    [[ $actual == "$version" ]] || { echo "Unexpected $bin version: $actual" >&2; exit 1; }
done
if [[ -n ${QT_FLATPAK_EDITOR_CHECK:-} ]]; then
    python3 sdk/check-flatpak-editor.py "$stage" "$QT_FLATPAK_EDITOR_CHECK"
fi
entry="$files/share/applications/$id.desktop"
sed "s/^Icon=qt$/Icon=$id/" packaging/linux/qt.desktop > "$entry"
desktop-file-validate "$entry"
icons="$files/share/icons/hicolor"
install -Dm644 packaging/icons/qt.svg "$icons/scalable/apps/$id.svg"
install -Dm644 packaging/icons/png/qt-128.png "$icons/128x128/apps/$id.png"
flatpak build-finish --command=qt --share=ipc --share=network --socket=wayland \
    --socket=fallback-x11 --device=dri --persist=.qt --filesystem=xdg-documents/QT:create "$stage"
flatpak build-export "$repos/repo" "$stage" stable
flatpak build-bundle "$repos/repo" "$work/$name" "$id" stable
# build-import-bundle requires an initialized repository. Seed a separate
# throwaway branch with metadata and artwork only, never the binaries.
flatpak build-export --exclude='files/bin/*' --exclude='bin/*' "$repos/verify" "$stage" initialize
flatpak build-import-bundle "$repos/verify" "$work/$name"
flatpak repo --metadata="app/$id/x86_64/stable" "$repos/verify" > "$work/imported.ini"
diff -B "$stage/metadata" "$work/imported.ini"
(cd "$work" && sha256sum "$name" > "$name.sha256")
mv -f -- "$work/$name" "$work/$name.sha256" "$dest/"
echo "Published $dest/$name"
