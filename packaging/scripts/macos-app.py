#!/usr/bin/env python3
"""Prepare QT's macOS packager config and verify a ditto round trip."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib


def require(ok, message):
    if not ok:
        raise ValueError(message)


def version_tuple(value):
    require(re.fullmatch(r"[0-9]+(?:\.[0-9]+){1,2}", value), f"Invalid macOS version {value}")
    return tuple(map(int, value.split(".")))


def inspect_binary(path, arch):
    require(path.is_file() and not path.is_symlink() and os.access(path, os.X_OK),
            f"Expected an executable file at {path}")
    actual = subprocess.check_output(["/usr/bin/lipo", "-archs", path], text=True).strip()
    require(actual == arch, f"{path.name} architecture {actual} differs from {arch}")
    commands = subprocess.check_output(["/usr/bin/otool", "-l", path], text=True)
    minimum = re.findall(r"^\s*minos\s+([.0-9]+)$", commands, re.MULTILINE)
    if not minimum:
        minimum = re.findall(r"cmd LC_VERSION_MIN_MACOSX\s+cmdsize \d+\s+version ([.0-9]+)", commands)
    require(len(minimum) == 1, f"Expected a single deployment target in {path}")
    libraries = subprocess.check_output(["/usr/bin/otool", "-L", path], text=True).splitlines()[1:]
    require(libraries, f"Missing library list in {path}")
    for line in libraries:
        library = line.strip().split(" (compatibility version", 1)[0]
        require(library.startswith(("/usr/lib/", "/System/Library/")) and ".." not in Path(library).parts,
                f"{path.name} needs a non-system library: {library}")
    return minimum[0]


def config(root, binaries, arch):
    package = tomllib.loads((root / "crates/qt-app/Cargo.toml").read_text())["package"]
    workspace = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]
    result = package["metadata"]["packager"]
    result.update(name=package["name"], version=workspace["package"]["version"])
    result["binaries-dir"] = str(binaries.resolve(strict=True))
    # The shared PNG list includes a 48px image with no modern ICNS type.
    result["icons"] = ["../../packaging/icons/qt.icns"]
    # An arm64 binary can require a newer OS than the common manifest floor.
    minimum = result["macos"]["minimum-system-version"]
    targets = [inspect_binary(binaries / name, arch) for name in ("qt", "qt-cli")]
    result["macos"]["minimum-system-version"] = max([minimum, *targets], key=version_tuple)
    return result


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def seal(bundle, binaries):
    # Do not replace the identity of an already signed distribution.
    require(not (bundle / "Contents/_CodeSignature").exists(), "Bundle already has a signature")
    for name in ("qt", "qt-cli"):
        path = bundle / "Contents/MacOS" / name
        require(not path.is_symlink() and digest(path) == digest(binaries / name),
                f"{name} differs before signing")
    subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", bundle],
                   check=True)


def verify(archive, binaries, expected):
    with tempfile.TemporaryDirectory(prefix="qt macOS check ") as directory:
        subprocess.run(["/usr/bin/ditto", "-x", "-k", archive, directory], check=True)
        bundle = Path(directory) / "qt.app"
        require(list(Path(directory).iterdir()) == [bundle], "Expected only qt.app in archive")
        require(not any(p.is_symlink() for p in [bundle, *bundle.rglob("*")]),
                "Unexpected symlink in standalone QT bundle")
        contents = bundle / "Contents"
        with (contents / "Info.plist").open("rb") as plist:
            info = plistlib.load(plist)
        fields = {
            "CFBundleIdentifier": expected["identifier"],
            "CFBundleName": expected["product-name"],
            "CFBundleShortVersionString": expected["version"],
            "CFBundleExecutable": "qt",
            "CFBundlePackageType": "APPL",
            "LSMinimumSystemVersion": expected["macos"]["minimum-system-version"],
        }
        for key, value in fields.items():
            require(info.get(key) == value, f"{key}: expected {value}, got {info.get(key)}")
        require(info.get("CFBundleVersion"), "Missing build number")
        icon = info.get("CFBundleIconFile", "")
        require(icon.endswith(".icns") and Path(icon).name == icon, "Invalid CFBundleIconFile")
        data = (contents / "Resources" / icon).read_bytes()
        require(data.startswith(b"icns") and len(data) > 8 and int.from_bytes(data[4:8], "big") == len(data),
                "Malformed application icon")
        require(data == (Path(__file__).resolve().parents[1] / "icons/qt.icns").read_bytes(),
                "The bundled icon differs from QT's artwork")
        # Ad hoc signing changes the main executable. Recreate that seal
        # from the original binaries without trusting the archived code.
        reference = Path(directory) / "reference.app"
        for subdir in ("MacOS", "Resources"):
            (reference / "Contents" / subdir).mkdir(parents=True)
        for resource in ("Info.plist", "Resources/" + icon):
            shutil.copyfile(contents / resource, reference / "Contents" / resource)
        for name in ("qt", "qt-cli"):
            path = contents / "MacOS" / name
            require(path.is_file() and os.access(path, os.X_OK), f"{name} lost execute permission")
            shutil.copy(binaries / name, reference / "Contents/MacOS" / name)
        seal(reference, binaries)
        for name in ("qt", "qt-cli"):
            path = Path("Contents/MacOS") / name
            require(digest(bundle / path) == digest(reference / path), f"{name} differs from release build")
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", bundle], check=True)
        print(f"Verified {archive.name}, minimum macOS {fields['LSMinimumSystemVersion']}, icon {icon}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin_dir", type=Path)
    parser.add_argument("triple", choices=["aarch64-apple-darwin", "x86_64-apple-darwin"])
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--verify", type=Path, metavar="APP_ZIP")
    action.add_argument("--seal", type=Path, metavar="BUNDLE")
    args = parser.parse_args()
    try:
        config_data = config(Path(__file__).resolve().parents[2], args.bin_dir,
                             "arm64" if args.triple.startswith("aarch64") else "x86_64")
        if args.seal:
            seal(args.seal, args.bin_dir)
        elif args.verify:
            verify(args.verify, args.bin_dir, config_data)
        else:
            print(json.dumps(config_data))
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, plistlib.InvalidFileException) as error:
        sys.exit(f"macOS package check failed: {error}")
