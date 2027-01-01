#!/usr/bin/env bash
# Disposable Linux packaging regression; no install, real build, or network.
set -euo pipefail
unset CARGO_TARGET CARGO_TARGET_DIR
[ "$(uname -s)" = Linux ] || { echo 'Linux only' >&2; exit 1; }
SOURCE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
ROOT="$TMP/repository with spaces"
DIST="$TMP/release files with spaces"
mkdir -p "$ROOT/packaging/scripts" "$ROOT/target/release" "$ROOT/crates/qt-app" "$DIST" "$TMP/bin"
cp "$SOURCE/packaging/scripts/package.sh" "$ROOT/packaging/scripts/package.sh"
cp -R "$SOURCE/packaging/linux" "$SOURCE/packaging/icons" "$ROOT/packaging/"
cp "$SOURCE/README.md" "$ROOT/README.md"
printf '[workspace.package]\nversion = "1.2.3"\n' > "$ROOT/Cargo.toml"
printf '#!/bin/sh\nexit 0\n' > "$ROOT/target/release/qt"
cp "$ROOT/target/release/qt" "$ROOT/target/release/qt-cli"
chmod +x "$ROOT/target/release/qt" "$ROOT/target/release/qt-cli"
cat > "$TMP/bin/qt-mock-packager" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
test -x "$CARGO_TARGET_DIR/release/qt"
out=''
while [ "$#" -gt 0 ]; do
    if [ "$1" = --out-dir ]; then out="$2"; shift; fi
    shift
done
[ -n "$out" ]
case "${MOCK_PACKAGER_RESULT:-success}" in
    failure) exit 23 ;;
    missing) mkdir -p "$out" ;;
    success) mkdir -p "$out"; printf 'new deb fixture\n' > "$out/generated.deb" ;;
    *) exit 24 ;;
esac
MOCK
chmod +x "$TMP/bin/qt-mock-packager"
mv "$TMP/bin/qt-mock-packager" "$TMP/bin/mock packager"
export CARGO_PACKAGER="$TMP/bin/mock packager"
triple="$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')"
stem="qt-1.2.3-$triple"
sums="SHA256SUMS-$triple.txt"
printf 'unrelated sentinel\n' > "$DIST/unrelated notes.txt"
printf 'other platform\n' > "$DIST/qt-1.2.3-other-platform.zip"
printf 'previous deb\n' > "$DIST/$stem.deb"
run() { (cd "$ROOT" && bash packaging/scripts/package.sh --skip-build --dist "$DIST" "$@"); }
verify_other_files() {
    [ "$(cat "$DIST/unrelated notes.txt")" = 'unrelated sentinel' ]
    [ "$(cat "$DIST/qt-1.2.3-other-platform.zip")" = 'other platform' ]
}
verify_sums() {
    local expected="$1" actual
    actual="$(awk '{print $2}' "$DIST/$sums" | LC_ALL=C sort)"
    [ "$actual" = "$(printf '%s\n' "$expected" | LC_ALL=C sort)" ] || { echo "Unexpected checksum entries: $actual" >&2; exit 1; }
    (cd "$DIST" && sha256sum -c "$sums")
}
run --formats none
verify_other_files
[ "$(cat "$DIST/$stem.deb")" = 'previous deb' ]
tar -tzf "$DIST/$stem.tar.gz" | grep -Fx "$stem/bin/qt" >/dev/null
verify_sums "$stem.tar.gz"
# A second target directory must never silently package the first build.
export CARGO_TARGET_DIR='alternate target'
mkdir -p "$ROOT/$CARGO_TARGET_DIR/release"
cp "$ROOT/target/release/"* "$ROOT/$CARGO_TARGET_DIR/release/"
printf '# alternate binary\n' >> "$ROOT/$CARGO_TARGET_DIR/release/qt"
run --formats deb
tar -xOzf "$DIST/$stem.tar.gz" "$stem/bin/qt" | cmp - "$ROOT/$CARGO_TARGET_DIR/release/qt"
verify_other_files
[ "$(cat "$DIST/$stem.deb")" = 'new deb fixture' ]
verify_sums "$(printf '%s\n%s' "$stem.tar.gz" "$stem.deb")"
# Snapshot every file and byte before failures, including prior checksums.
(cd "$DIST" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) > "$TMP/before"
for mode in failure missing; do
    if MOCK_PACKAGER_RESULT="$mode" run --formats deb; then
        echo "Expected packaging failure for $mode" >&2
        exit 1
    fi
    (cd "$DIST" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) > "$TMP/after"
    cmp "$TMP/before" "$TMP/after"
    verify_other_files
done
printf 'PASS: isolated Linux package preservation and transactional outputs\n'
