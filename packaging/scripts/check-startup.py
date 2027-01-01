#!/usr/bin/env python3
"""Check a packaged GUI/CLI pair without starting a desktop session."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin_dir", type=Path)
    parser.add_argument("--manifest", type=Path, default=Path("Cargo.toml"))
    args = parser.parse_args()
    with args.manifest.open("rb") as manifest:
        expected = tomllib.load(manifest)["workspace"]["package"]["version"]
    print("Package", args.bin_dir, "configured QT_LLAMA_GPU_BACKENDS=" +
          os.environ.get("QT_LLAMA_GPU_BACKENDS", "unspecified"))
    suffix = ".exe" if os.name == "nt" else ""
    with tempfile.TemporaryDirectory(prefix="qt-startup-") as home:
        env = os.environ.copy()
        for key in ("HOME", "USERPROFILE", "QT_HOME", "QT_CODING_AGENT_DIR",
                    "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"):
            env[key] = home
        for name in ("qt", "qt-cli"):
            path = (args.bin_dir / (name + suffix)).resolve(strict=True)
            with path.open("rb") as executable:
                digest = hashlib.file_digest(executable, "sha256").hexdigest()
            result = subprocess.run(
                [str(path), "--version"], env=env, cwd=home,
                capture_output=True, text=True, timeout=30, check=True,
            )
            if result.stdout.strip() != expected:
                raise ValueError(f"{name}: expected version {expected!r}, got {result.stdout.strip()!r}")
            print(f"{name} {expected} sha256={digest}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        print(f"Packaged startup check failed: {error}", file=sys.stderr)
        sys.exit(1)
