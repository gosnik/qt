#!/usr/bin/env python3
"""Build and retrieve a portable Windows release using the dell OpenSSH builder."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import tomllib
import urllib.request
import uuid
import zipfile

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-pc-windows-msvc"
# Only the native build tools are extracted. No Python or pip is needed on dell.
WHEELS = {
    "cmake/3.31.6": "bbaed969cef3c427f4f17591feb28db4ae595e3a4bbd45cb35522cee14df6a32",
    "libclang/18.1.1": "4dd2d3b82fab35e2bf9ca717d7b63ac990a3519c7e312f19fa8e86dcc712f7fb",
    "ninja/1.11.1.4": "4617b3c12ff64b611a7d93fd9e378275512bb36eff8babff7c83f5116b4f8d66",
}




def download(url, path, digest):
    with urllib.request.urlopen(url, timeout=120) as response, path.open("wb") as out:
        while chunk := response.read(1024 * 1024):
            out.write(chunk)
    if sha256(path) != digest:
        raise RuntimeError(f"Incorrect digest for {url}")


def tools_archive(work, archive):
    tools = work / "tools"
    for package, digest in WHEELS.items():
        print(f"Fetching {package} for Windows", flush=True)
        with urllib.request.urlopen(f"https://pypi.org/pypi/{package}/json", timeout=45) as r:
            files = json.load(r)["urls"]
        url = next(f["url"] for f in files if f["digests"]["sha256"] == digest)
        wheel = work / "tool.whl"
        download(url, wheel, digest)
        with zipfile.ZipFile(wheel) as z:
            for member in z.namelist():
                if member.startswith(("cmake/data/bin/", "cmake/data/share/")) or member.endswith(("/ninja.exe", "/libclang.dll")):
                    z.extract(member, tools)
    for name in ("libclang.dll", "ninja.exe"):
        next(tools.rglob(name)).rename(tools / name)
    with tarfile.open(archive, "w:gz", compresslevel=1) as tar:
        tar.add(tools, arcname="tools")


def sha256(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def source_archive(work, archive):
    """Only release inputs, never local settings, credentials, models or target/."""
    llama = ROOT / "third_party/llama.cpp"
    revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD:third_party/llama.cpp"], cwd=ROOT, text=True
    ).strip()
    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "--", "Cargo.toml", "Cargo.lock", "crates",
         "packaging/icons", "packaging/linux", "sdk/wit", "examples/workbenches/novelist",
         "examples/workbenches/development/init.rhai", "sdk/fixtures/publisher/title-cards.srt",
         "sdk/fixtures/publisher/split-cards.srt", "sdk/fixtures/navigation-page.rhai",
         "examples/providers/kinematics/schemas", "docs/workspace-examples/headland.obj"], cwd=ROOT
    )
    with tarfile.open(archive, "w:gz", compresslevel=1) as tar:
        # Cargo watches this directory itself. Preserve its timestamp so
        # extracting unchanged inputs does not trigger an expensive relink.
        cmake = "crates/qt-llama-sys/cmake"
        tar.add(ROOT / cmake, arcname=cmake, recursive=False)
        for name in os.fsdecode(tracked).split("\0"):
            if name:
                tar.add(ROOT / name, arcname=name, recursive=False)
        native = work / "llama.tar"
        subprocess.run(["git", "archive", "-o", str(native), "--prefix=third_party/llama.cpp/",
                        revision], cwd=llama, check=True)
        with tarfile.open(native) as contents:
            license_text = contents.extractfile("third_party/llama.cpp/LICENSE").read().decode()
            for member in contents:
                if member.isfile():
                    tar.addfile(member, contents.extractfile(member))
    return license_text


def powershell(host, script):
    command = "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; " + script
    encoded = base64.b64encode(command.encode("utf-16le")).decode("ascii")
    return subprocess.check_output(
        ["ssh", "--", host, "powershell.exe -NoProfile -NonInteractive -EncodedCommand " + encoded],
        text=True,
    ).strip()


def upload(host, job, path):
    subprocess.run(["scp", "--", str(path), f"{host}:qt-release/{job}/{path.name}"], check=True)


def vendor_archive(work, archive):
    subprocess.run(["cargo", "vendor", "--locked", "--versioned-dirs", "--quiet", str(work / "vendor")],
                   cwd=ROOT, stdout=subprocess.DEVNULL, check=True)
    # System tar handles the large Cargo tree much faster than Python tarfile.
    subprocess.run(["tar", "-czf", str(archive), "-C", str(work), "vendor"], check=True)


def job_id(value):
    if not re.fullmatch(r"job-[0-9a-f]{12}", value):
        raise argparse.ArgumentTypeError("Expected job- followed by 12 lowercase hex digits")
    return value


def retrieve(host, job, dist, stem, work):
    """Retrieve only an already verified job, without modifying it remotely."""
    job_id(job)
    receipt = powershell(
        host,
        f"$digest = Get-Content -LiteralPath $HOME/qt-release/{job}/verified.sha256 -Raw -Encoding ASCII; "
        r"if ($digest -cnotmatch '\A[0-9a-fA-F]{64}(?:\r?\n)?\z') { throw 'Invalid verification receipt' }; $digest",
    )
    if not re.fullmatch(r"[0-9a-fA-F]{64}", receipt):
        raise RuntimeError("Invalid Windows verification receipt")
    package = work / (stem + ".zip")
    subprocess.run(["scp", "--", f"{host}:qt-release/{job}/release.zip", str(package)], check=True)
    digest = sha256(package)
    if digest != receipt.lower():
        raise RuntimeError("Windows verification receipt and local ZIP checksums differ")
    names = [f"{stem}/{name}" for name in (
        "qt.exe", "qt-cli.exe", "qt.ico", "novels.md", "START-HERE.txt", "THIRD-PARTY-NOTICES.txt",
    )]
    with zipfile.ZipFile(package) as z:
        if sorted(z.namelist()) != sorted(names) or z.testzip() is not None:
            raise RuntimeError("Incorrect Windows ZIP entries or CRC")
    checksum = work / (package.name + ".sha256")
    checksum.write_text(f"{digest}  {package.name}\n", encoding="ascii")
    package.replace(dist / package.name)
    checksum.replace(dist / checksum.name)
    print(f"Ready to share: {dist / package.name}\nSHA256: {digest}")


def release(host, dist, retrieve_job=None):
    from windows_notices import write_notices

    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    stem = f"qt-{version}-{TARGET}"
    vendor = sha256(ROOT / "Cargo.lock")[:16]
    tools = hashlib.sha256(str(WHEELS).encode()).hexdigest()[:16]
    job = job_id(retrieve_job) if retrieve_job is not None else "job-" + uuid.uuid4().hex[:12]
    print(f"Windows job: {job}", flush=True)
    dist.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist) as directory:
        work = Path(directory)
        if retrieve_job is None:
            print(f"Preparing {stem} on {host}", flush=True)
            powershell(host, f"New-Item -ItemType Directory -Path $HOME/qt-release/{job} | Out-Null")
            for cache, prepare in [(f"v-{vendor}", vendor_archive), (f"t-{tools}", tools_archive)]:
                if powershell(host, f"Test-Path $HOME/qt-release/{cache}/ready") != "True":
                    print(f"Preparing builder cache {cache}", flush=True)
                    archive = work / f"{cache}.tgz"
                    prepare(work, archive)
                    upload(host, job, archive)

            # The remote vendor cache can be warm even on a fresh local checkout.
            subprocess.run(["cargo", "fetch", "--locked", "--target", TARGET], cwd=ROOT, check=True)
            llama_license = source_archive(work, work / "source.tgz")
            write_notices(ROOT, work / "THIRD-PARTY-NOTICES.txt", llama_license)
            for path in [work / "source.tgz", work / "THIRD-PARTY-NOTICES.txt",
                         ROOT / "packaging/scripts/windows-release.ps1",
                         ROOT / "packaging/scripts/check-windows-runtime.ps1",
                         ROOT / "packaging/windows/START-HERE.txt", ROOT / "docs/novels.md"]:
                upload(host, job, path)
            subprocess.run(["ssh", "--", host,
                            f"powershell.exe -NoProfile -NonInteractive -File qt-release/{job}/windows-release.ps1 "
                            f"-VendorKey {vendor} -ToolKey {tools}"], check=True)
        retrieve(host, job, dist, stem, work)
        if retrieve_job is None:
            powershell(host, f"Remove-Item -LiteralPath $HOME/qt-release/{job} -Recurse -Force")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", default="dell", help="Windows SSH alias (default: dell)")
    parser.add_argument("--dist", type=Path, default=ROOT / "target/dist", help="Local output directory")
    parser.add_argument("--retrieve", type=job_id, metavar="JOB", help="Retrieve a verified job without rebuilding or deleting it")
    args = parser.parse_args()
    release(args.host, args.dist.resolve(), args.retrieve)
