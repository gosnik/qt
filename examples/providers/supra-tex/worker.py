#!/usr/bin/env python3
"""Loopback HTTP bridge for a provisioned SUPRA-Tex existing-mesh installation."""

import argparse
import base64
from contextlib import suppress
import hashlib
import io
import json
import math
import os
from pathlib import Path
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import zipfile
from http.server import BaseHTTPRequestHandler, HTTPServer

MIME = "application/vnd.qt.supra-observations+zip"
LIMIT = 64 * 1024 * 1024
GLB_LIMIT = 512 * 1024 * 1024
ROUTE = "/v1/3d/texturing"
CAMERA = ("camera_angle_x", "distance", "mesh_scale")
MAPS = {
    "geometry.npz": "geometry_sha256",
    "condition_rgba.png": "condition_sha256",
    "albedo.png": "albedo_sha256",
    "mra.png": "mra_sha256",
}
MEMBERS = {*MAPS, "camera.json", "alignment.json"}


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def validate_camera(camera):
    if set(camera) != set(CAMERA) or not all(
        type(camera[key]) in (int, float) and math.isfinite(camera[key]) and camera[key] > 0
        for key in CAMERA
    ):
        raise ValueError("Invalid camera calibration")
    effective_distance = camera["distance"] * camera["mesh_scale"]
    if camera["camera_angle_x"] >= math.pi or not 0 < effective_distance < math.inf:
        raise ValueError("Invalid camera angle or effective distance")


def write_alignment(argv):
    parser = argparse.ArgumentParser(description="Record artifacts from one calibrated observation.")
    labels = ("reference", "mesh", "geometry", "condition", "albedo", "mra")
    for label in (*labels, "camera", "output"):
        parser.add_argument(f"--{label}", type=Path, required=True)
    args = parser.parse_args(argv)
    paths = {label: getattr(args, label) for label in labels}
    record = alignment_record(json.loads(args.camera.read_text()), paths)
    with args.output.open("x") as file:
        json.dump(record, file, indent=2)
        file.write("\n")


def alignment_record(camera, paths):
    record = {"camera_angle_x": camera["camera_angle_x"], "distance": camera["distance"],
              "mesh_scale": camera.get("mesh_scale", 1.0)}
    validate_camera(record)
    for label, path in paths.items():
        record[f"{label}_sha256"] = digest(path)
    return record


def read_bundle(encoded, directory):
    prefix = f"data:{MIME};base64,"
    if not isinstance(encoded, str) or not encoded.startswith(prefix):
        raise ValueError("Expected a Qt aligned observations upload")
    data = base64.b64decode(encoded[len(prefix):], validate=True)
    if len(data) > LIMIT:
        raise ValueError("Observation bundle exceeds 64 MiB")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        if set(archive.namelist()) != MEMBERS or len(archive.infolist()) != len(MEMBERS):
            raise ValueError("Unexpected observation bundle members")
        for item in archive.infolist():
            max_size = 16384 if item.filename.endswith(".json") else LIMIT
            if item.compress_type != zipfile.ZIP_STORED or not 0 < item.file_size <= max_size:
                raise ValueError("Invalid observation bundle member")
            # Names are matched exactly against MEMBERS, and every member is
            # copied into a file created by us. ZIP paths and modes are unused.
            with archive.open(item) as source, (directory / item.filename).open("xb") as dest:
                shutil.copyfileobj(source, dest)
    alignment = json.loads((directory / "alignment.json").read_text())
    camera = json.loads((directory / "camera.json").read_text())
    validate_camera(camera)
    if any(camera[k] != alignment.get(k) for k in CAMERA):
        raise ValueError("Alignment record and camera disagree")
    for name, key in MAPS.items():
        if digest(directory / name) != alignment.get(key):
            raise ValueError(f"Alignment receipt does not match {name}")
    validate_geometry(directory / "geometry.npz")
    validate_images(directory)


def validate_geometry(path):
    import numpy as np

    arrays = {"verts.npy": "f", "faces.npy": "i"}
    with zipfile.ZipFile(path) as archive:
        if set(archive.namelist()) != set(arrays) or len(archive.infolist()) != len(arrays):
            raise ValueError("Geometry NPZ must hold only vertices and faces")
        if sum(member.file_size for member in archive.infolist()) > 192 * 1024 * 1024:
            raise ValueError("Geometry arrays exceed the decoded limit")
        for name, kind in arrays.items():
            with archive.open(name) as file:
                version = np.lib.format.read_magic(file)
                if version == (1, 0):
                    shape, _, dtype = np.lib.format.read_array_header_1_0(file)
                elif version == (2, 0):
                    shape, _, dtype = np.lib.format.read_array_header_2_0(file)
                else:
                    raise ValueError("Unsupported NPY header")
                size = archive.getinfo(name).file_size - file.tell()
                if len(shape) != 2 or shape[1] != 3 or not 0 < shape[0] <= 4_000_000:
                    raise ValueError("Geometry arrays must contain rows of three numbers")
                if dtype.kind != kind or dtype.itemsize not in (4, 8) or size != math.prod(shape) * dtype.itemsize:
                    raise ValueError("Geometry array type or size is invalid")
    with np.load(path, allow_pickle=False) as mesh:
        verts, faces = mesh["verts"], mesh["faces"]
        if not np.isfinite(verts).all() or faces.min() < 0 or faces.max() >= len(verts):
            raise ValueError("Geometry has invalid coordinates or face indices")


def validate_images(directory):
    from PIL import Image

    for name in ("condition_rgba.png", "albedo.png", "mra.png"):
        with Image.open(directory / name, formats=["PNG"]) as image:
            if name == "condition_rgba.png":
                if image.mode != "RGBA" or image.width != image.height or image.width > 4096:
                    raise ValueError("Conditioning image must be a square RGBA PNG")
            elif image.mode != "RGB" or image.size != (1024, 1024):
                raise ValueError("Albedo and MRA must be 1024 by 1024 RGB PNGs")
            image.verify()


def stop_process(process):
    if process.poll() is None:
        with suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            with suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)
            process.wait()


def complete(args, client, directory):
    output = directory / "output.glb"
    paths = ["--input-dir", str(directory), "--output", str(output)]
    if args.launcher is not None:
        command = [str(args.launcher), *paths]
        return run_glb(command, args.launcher.parent, args.timeout, client, output)
    command = [
        sys.executable, str(args.root / "texturing.py"), "--pipeline", args.pipeline,
        *paths,
    ]
    if args.pipeline_revision:
        command += ["--pipeline-revision", args.pipeline_revision]
    if args.trellis_root:
        command += ["--trellis-root", str(args.trellis_root)]
    if args.local_files_only:
        command += ["--local-files-only"]
    return run_glb(command, args.root, args.timeout, client, output)


def run_process(command, root, timeout, client, *, env=None):
    with subprocess.Popen(
        command, cwd=root, stdin=subprocess.DEVNULL, start_new_session=True, env=env
    ) as process:
        deadline = time.monotonic() + timeout
        try:
            while process.poll() is None:
                if time.monotonic() >= deadline:
                    raise TimeoutError("Model time limit exceeded")
                readable, _, _ = select.select([client], [], [], 0.3)
                if readable:
                    raise ConnectionAbortedError("Plex closed the job request")
            if process.returncode != 0:
                raise RuntimeError("Model process failed")
        finally:
            stop_process(process)


def run_glb(command, root, timeout, client, output):
    run_process(command, root, timeout, client)
    total = output.stat().st_size
    if not 20 <= total <= GLB_LIMIT:
        raise RuntimeError("Invalid GLB output size")
    with output.open("rb") as file:
        if file.read(12) != struct.pack("<4sII", b"glTF", 2, total):
            raise RuntimeError("Model returned an invalid GLB")
    return output, total


def handler(args, *, route=ROUTE, field="bundle", unpack=read_bundle, run=complete,
            result_mime="model/gltf-binary"):
    class Worker(BaseHTTPRequestHandler):
        def send_json(self, status, value):
            data = json.dumps(value).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path == "/health":
                self.send_json(200, {"status": "ok"})
            else:
                self.send_json(404, {"error": "Unknown worker route"})

        def do_POST(self):
            if self.path != route:
                self.send_json(404, {"error": "Unknown worker route"})
                return
            with tempfile.TemporaryDirectory(prefix="qt-model-") as tmp:
                stage = Path(tmp)
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                    if not 0 < length <= ((LIMIT + 2) // 3) * 4 + 8192:
                        raise ValueError("Invalid request size")
                    self.connection.settimeout(30)
                    raw = self.rfile.read(length)
                    if len(raw) != length:
                        raise ValueError("Incomplete request")
                    request = json.loads(raw)
                    if not isinstance(request, dict) or set(request) != {"model", field} or request["model"] != args.model:
                        raise ValueError("Expected the configured model and one asset")
                    unpack(request[field], stage)
                    del request, raw
                except (ValueError, KeyError, TypeError, OverflowError, OSError, zipfile.BadZipFile) as exc:
                    print(f"Rejected model input: {exc}", file=sys.stderr, flush=True)
                    self.send_json(400, {"error": f"Invalid {field} input"})
                    return
                try:
                    output, total = run(args, self.connection, stage)
                except ConnectionAbortedError:
                    return
                except (RuntimeError, OSError) as exc:
                    print(f"Job failed: {exc}", file=sys.stderr, flush=True)
                    self.send_json(502, {"error": "Model worker failed"})
                    return
                self.send_response(200)
                self.send_header("Content-Type", result_mime)
                self.send_header("Content-Length", str(total))
                self.end_headers()
                with output.open("rb") as file:
                    shutil.copyfileobj(file, self.wfile)

    return Worker


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    backend = parser.add_mutually_exclusive_group(required=True)
    backend.add_argument("--root", type=lambda path: Path(path).resolve())
    backend.add_argument(
        "--launcher", type=lambda path: Path(path).resolve(),
        help="Installed executable that accepts --input-dir and --output",
    )
    parser.add_argument("--port", type=int, default=18197)
    parser.add_argument("--model", default="supra-tex")
    parser.add_argument("--pipeline")
    parser.add_argument("--pipeline-revision")
    parser.add_argument("--trellis-root", type=lambda path: Path(path).resolve())
    parser.add_argument("--local-files-only", action="store_true")
    parser.add_argument("--timeout", type=int, default=5400)
    args = parser.parse_args()
    if args.root is not None and not (args.root / "texturing.py").is_file():
        parser.error("--root must point to an installed SUPRA-Tex checkout")
    if args.launcher is not None:
        if not args.launcher.is_file() or not os.access(args.launcher, os.X_OK):
            parser.error("--launcher must point to an executable file")
        if args.pipeline or args.pipeline_revision or args.trellis_root or args.local_files_only:
            parser.error("Configure pipeline and weights in the launcher when using --launcher")
    args.pipeline = args.pipeline or "supra3d/supra-tex"
    if not 0 < args.timeout <= 5400:
        parser.error("--timeout must be between 1 and 5400 seconds")
    serve(args.port, "SUPRA-Tex", handler(args))


def serve(port, name, request_handler):
    def shutdown(_signum, _frame):
        raise SystemExit(0)

    signal.signal(signal.SIGTERM, shutdown)
    with HTTPServer(("127.0.0.1", port), request_handler) as server:
        print(f"{name} worker listening on {server.server_port}", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    if sys.argv[1:2] == ["alignment-record"]:
        try:
            write_alignment(sys.argv[2:])
        except (OSError, ValueError, KeyError, TypeError) as error:
            sys.exit(f"Cannot write alignment record: {error}")
    else:
        main()
