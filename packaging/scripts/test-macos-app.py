#!/usr/bin/env python3
"""Exercise bundle rejection using disposable copies of the trusted CI artifact."""
from pathlib import Path
import argparse
import plistlib
import runpy
import subprocess
import tempfile

checker = runpy.run_path(str(Path(__file__).with_name("macos-app.py")))


def check(archive, binaries, arch):
    root = Path(__file__).resolve().parents[2]
    expected = checker["config"](root, binaries, arch)
    checker["verify"](archive, binaries, expected)
    with tempfile.TemporaryDirectory(prefix="QT disposable app ") as temp:
        folder = Path(temp)
        subprocess.run(["ditto", "-x", "-k", archive, folder], check=True)
        bundle = folder / "qt.app"
        contents = bundle / "Contents"

        def reject(reason):
            altered = folder / "altered.zip"
            subprocess.run(["ditto", "-c", "-k", "--keepParent", bundle, altered], check=True)
            try:
                checker["verify"](altered, binaries, expected)
            except ValueError as error:
                if reason not in str(error):
                    raise
                print(f"Rejected {reason}")
            else:
                raise AssertionError(f"Accepted {reason}")
            altered.unlink()

        plist = contents / "Info.plist"
        original = plist.read_bytes()
        for field in ("CFBundleIdentifier", "CFBundleExecutable", "LSMinimumSystemVersion"):
            info = plistlib.loads(original)
            info[field] = "wrong"
            plist.write_bytes(plistlib.dumps(info))
            reject(field)
            plist.write_bytes(original)
        helper = contents / "MacOS/qt-cli"
        mode = helper.stat().st_mode
        helper.chmod(0o644)
        reject("qt-cli lost execute permission")
        helper.chmod(mode)
        with helper.open("ab") as f:
            f.write(b"changed")
        reject("qt-cli differs from release build")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("binaries", type=Path)
    parser.add_argument("--arch", choices=("arm64", "x86_64"), default="arm64")
    args = parser.parse_args()
    check(args.archive, args.binaries, args.arch)
