"""Prepare a standalone cargo-packager config beside a verified QT portable payload."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import tomllib

TEMPLATE_SHA = "393b9e4b821eb824864fab0637a3f7e77c1d2f50a7c8f9ab3e2d4d12437f2b67"


def prepare(root, packager, out):
    if packager is None:
        cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
        packager = next((cargo / "registry/src").glob("*/cargo-packager-0.11.8"), None)
        if packager is None:
            raise ValueError("Install cargo-packager 0.11.8 from source or specify --packager")
    template = (packager / "src/package/wix/main.wxs").read_bytes()
    if hashlib.sha256(template).hexdigest() != TEMPLATE_SHA:
        raise ValueError("Expected the original cargo-packager 0.11.8 WiX template")
    text = template.decode()
    # The stock template puts the worker in an optional PATH feature that
    # doesn't actually set PATH. Both executables belong to the application.
    start = text.index('            <Feature\n                Id="Environment"')
    end = text.index("</Feature>", start) + len("</Feature>")
    refs = text[text.index("<ComponentRef", start):text.index("</Feature>", start)]
    text = text[:start] + text[end:]
    text = text.replace('<ComponentRef Id="Path"/>', "").replace(
        '<ComponentRef Id="RegistryEntries"/>',
        '<ComponentRef Id="RegistryEntries"/>\n            ' + refs
    )
    manifest = tomllib.loads((root / "crates/qt-app/Cargo.toml").read_text())
    config = manifest["package"]["metadata"]["packager"]
    config["name"] = manifest["package"]["name"]
    config["version"] = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    config.update(icons=["qt.ico"], resources=["novels.md", "THIRD-PARTY-NOTICES.txt"])
    config["out-dir"] = "installer"
    config["binaries-dir"] = "."
    config["windows"] = {"allow-downgrades": False}
    config["wix"]["template"] = "qt.wxs"
    out.mkdir(exist_ok=True, parents=True)
    (out / "qt.wxs").write_text(text)
    (out / "qt.json").write_text(json.dumps(config, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--packager", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    prepare(args.root, args.packager, args.out)
