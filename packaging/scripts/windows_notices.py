#!/usr/bin/env python3
"""Write third-party notices for the Windows portable archive.

This deliberately uses Cargo's resolved metadata rather than trying to parse
Cargo.lock.  It is intended to run on the Linux release helper too, so it
always resolves the Windows dependency graph and never downloads anything.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path
from typing import Any


WINDOWS_TARGET = "x86_64-pc-windows-msvc"
_LICENSE_NAMES = ("LICENSE*", "COPYING*", "NOTICE*", "UNLICENSE*")


def _metadata(root: Path) -> dict[str, Any]:
    command = [
        "cargo",
        "metadata",
        "--locked",
        "--offline",
        "--format-version",
        "1",
        "--filter-platform",
        WINDOWS_TARGET,
    ]
    result = subprocess.run(command, cwd=root, text=True, capture_output=True)
    if result.returncode:
        detail = result.stderr.strip() or result.stdout.strip()
        raise RuntimeError(f"cargo metadata failed: {detail}")
    return json.loads(result.stdout)


def _runtime_package_ids(metadata: dict[str, Any]) -> set[str]:
    """Return the non-dev closure of the two shipped executables."""
    packages = {package["id"]: package for package in metadata["packages"]}
    roots = {
        package_id
        for package_id, package in packages.items()
        if package["name"] in {"qt-app", "qt-cli"}
    }
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    seen: set[str] = set()
    pending = list(roots)
    while pending:
        package_id = pending.pop()
        if package_id in seen:
            continue
        seen.add(package_id)
        for dependency in nodes.get(package_id, {}).get("deps", []):
            # A dependency may have several kinds.  Keep it when it is used
            # normally or by a build script, but leave test/example-only deps
            # out of the distributed-binary notice file.
            if any(kind.get("kind") != "dev" for kind in dependency["dep_kinds"]):
                pending.append(dependency["pkg"])
    return seen


def _license_files(package: dict[str, Any]) -> list[Path]:
    manifest = Path(package["manifest_path"])
    directory = manifest.parent
    configured = package.get("license_file")
    candidates: list[Path] = []
    if configured:
        candidate = Path(configured)
        candidates.append(candidate if candidate.is_absolute() else directory / candidate)
    for pattern in _LICENSE_NAMES:
        candidates.extend(directory.glob(pattern))
        candidates.extend(directory.glob(pattern.lower()))

    result: list[Path] = []
    for candidate in sorted(set(candidates), key=lambda path: path.name.lower()):
        if candidate.is_file():
            result.append(candidate)
    return result


def _append_package(lines: list[str], package: dict[str, Any]) -> None:
    name = package["name"]
    version = package["version"]
    declared = package.get("license") or "not declared"
    lines.extend(("=" * 78, f"{name} {version}", f"Declared license: {declared}", ""))
    license_files = _license_files(package)
    if not license_files:
        lines.extend((
            "No license text was found in this package's local Cargo source.",
            "",
        ))
        return
    for license_file in license_files:
        lines.append(f"--- {license_file.name} ---")
        lines.append(license_file.read_text(encoding="utf-8", errors="replace").rstrip())
        lines.append("")


def write_notices(root: Path, output: Path, llama_license: str | None = None) -> None:
    """Write UTF-8 third-party notices for a Windows x86-64 portable build."""
    root = root.resolve()
    metadata = _metadata(root)
    packages = {package["id"]: package for package in metadata["packages"]}
    package_ids = _runtime_package_ids(metadata)
    # Workspace crates are qt code.  llama.cpp is vendored separately below.
    third_party = [
        packages[package_id]
        for package_id in package_ids
        if packages[package_id].get("source") is not None
    ]
    third_party.sort(key=lambda package: (package["name"].lower(), package["version"]))

    lines = [
        "qt third-party notices",
        "",
        f"Generated from Cargo metadata for {WINDOWS_TARGET}.",
        "Includes normal and build dependencies of qt and qt-cli; dev-only dependencies are excluded.",
        "",
    ]
    for package in third_party:
        _append_package(lines, package)

    if llama_license is None:
        llama_license = (root / "third_party/llama.cpp/LICENSE").read_text(encoding="utf-8")
    lines.extend(("=" * 78, "llama.cpp (vendored)", "", llama_license.rstrip(), ""))

    runtimes = root / "crates/qt-novel/vendor"
    lines.extend(("=" * 78, "SugarCube 2.37.3", "",
                  (runtimes / "sugarcube-2.37.3/LICENSE").read_text(encoding="utf-8").rstrip(), "",
                  "Harlowe 3.3.9 by Leon Arnott (Zlib license)", "",
                  "The Twine 2.12.1 runtime template retains its embedded notices.", ""))

    output = output if output.is_absolute() else root / output
    output = output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text("\n".join(lines), encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="write Windows portable third-party notices")
    parser.add_argument("output", type=Path, help="output notices.txt path")
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="repository root (default: inferred from this script)",
    )
    args = parser.parse_args()
    try:
        write_notices(args.root, args.output)
    except (OSError, RuntimeError, json.JSONDecodeError) as error:
        print(f"windows_notices.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
