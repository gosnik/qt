#!/usr/bin/env python3
"""Loopback bridge for calibrated multi-view Pixal3D reconstruction."""

import argparse
import base64
import io
import json
import math
import os
from pathlib import Path
import shutil
import sys
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "supra-tex"))
from worker import LIMIT, digest, handler, run_glb, serve

MIME = "application/vnd.qt.pixal3d-views+zip"
ROUTE = "/v1/3d/calibrated-generations"
FRONT = ((1, 0, 0), (0, 0, -1), (0, 1, 0))


def close(a, b):
    return abs(a - b) <= 0.0001


def validate_pose(matrix, first):
    if len(matrix) != 4 or any(len(row) != 4 for row in matrix):
        raise ValueError("Expected a 4x4 camera transform")
    if any(type(value) not in (int, float) or not math.isfinite(value)
           for row in matrix for value in row):
        raise ValueError("Expected finite camera coordinates")
    if not all(close(a, b) for a, b in zip(matrix[3], (0, 0, 0, 1))):
        raise ValueError("Invalid homogeneous transform")
    for a in range(3):
        for b in range(3):
            dot = sum(matrix[row][a] * matrix[row][b] for row in range(3))
            if not close(dot, int(a == b)):
                raise ValueError("Camera axes must be orthonormal")
    x, y, z = (row[:3] for row in matrix[:3])
    determinant = (x[0] * (y[1] * z[2] - y[2] * z[1])
                   - x[1] * (y[0] * z[2] - y[2] * z[0])
                   + x[2] * (y[0] * z[1] - y[1] * z[0]))
    if not close(determinant, 1) or not 1.17549435e-38 <= sum(
        row[3] ** 2 for row in matrix[:3]
    ) <= 3.40282346e38:
        raise ValueError("Expected a right-handed pose with a finite camera radius")
    if first and not (
        matrix[1][3] < 0 and close(matrix[0][3], 0) and close(matrix[2][3], 0)
        and all(close(matrix[row][col], FRONT[row][col]) for row in range(3) for col in range(3))
    ):
        raise ValueError("First pose must be the canonical front camera")


def unpack(encoded, directory):
    from PIL import Image

    prefix = f"data:{MIME};base64,"
    if not isinstance(encoded, str) or not encoded.startswith(prefix):
        raise ValueError("Expected a Qt calibrated views upload")
    data = base64.b64decode(encoded[len(prefix):], validate=True)
    if len(data) > LIMIT:
        raise ValueError("Calibrated bundle exceeds 64 MiB")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        entries = archive.infolist()
        if not 3 <= len(entries) <= 9 or sum(item.file_size for item in entries) > LIMIT:
            raise ValueError("Invalid number or size of calibrated bundle members")
        names = [f"view-{index:02}.png" for index in range(len(entries) - 1)]
        if set(archive.namelist()) != {"transforms.json", *names}:
            raise ValueError("Unexpected calibrated bundle members")
        for item in entries:
            max_size = 32 * 1024 if item.filename == "transforms.json" else LIMIT
            if (item.compress_type != zipfile.ZIP_STORED or item.flag_bits & 1
                    or not 0 < item.file_size <= max_size):
                raise ValueError("Invalid calibrated bundle member")
            with archive.open(item) as source, (directory / item.filename).open("xb") as dest:
                shutil.copyfileobj(source, dest)
    record = json.loads((directory / "transforms.json").read_text())
    scale = record["mesh_scale"]
    frames = record["frames"]
    if (type(scale) not in (int, float) or not 1.17549435e-38 <= scale <= 3.40282346e38
            or not isinstance(frames, list) or len(frames) != len(names)):
        raise ValueError("Invalid scale or frame count")
    fingerprints = set()
    size = None
    upstream = []
    for index, (name, frame) in enumerate(zip(names, frames)):
        path = directory / name
        fingerprint = digest(path)
        if (frame["file_path"] != name or fingerprint != frame["image_sha256"]
                or fingerprint in fingerprints):
            raise ValueError("PNG does not match its calibration")
        fingerprints.add(fingerprint)
        fov, pose = frame["camera_angle_x"], frame["transform_matrix"]
        if type(fov) not in (int, float) or not 1.17549435e-38 <= fov < math.pi:
            raise ValueError("Invalid horizontal field of view")
        validate_pose(pose, index == 0)
        try:
            with Image.open(path, formats=["PNG"]) as image:
                if (image.width != image.height or image.width > 4096
                        or (size is not None and image.size != size)):
                    raise ValueError("Expected one square image resolution up to 4096 pixels")
                size = image.size
                image.verify()
        except Image.DecompressionBombError as exc:
            raise ValueError("Calibrated image exceeds the pixel limit") from exc
        upstream.append({"file_path": name, "name": frame["name"],
                         "camera_angle_x": fov, "transform_matrix": pose})
    (directory / "transforms.json").write_text(json.dumps({"mesh_scale": scale, "frames": upstream}))


def reconstruct(args, client, directory):
    output = directory / "output.glb"
    if args.launcher is not None:
        command = [str(args.launcher)]
        working_directory = args.launcher.parent
    else:
        command = [sys.executable, str(args.root / "inference_mv.py")]
        working_directory = args.root
    command += ["--views_dir", str(directory), "--output", str(output)]
    if args.low_vram:
        command.append("--low_vram")
    return run_glb(command, working_directory, args.timeout, client, output)


def write_rig(argv):
    parser = argparse.ArgumentParser(description="Record PNGs from a calibrated Pixal3D dataset.")
    parser.add_argument("--transforms", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)
    if not args.output.name.endswith(".pixal3d-views.json"):
        parser.error("--output must end in .pixal3d-views.json")
    source = json.loads(args.transforms.read_text())
    frames = source["frames"]
    if not 2 <= len(frames) <= 8:
        raise ValueError("Expected 2 to 8 calibrated frames")
    directory = args.transforms.resolve().parent
    record = {"mesh_scale": source.get("mesh_scale", 1.0), "frames": []}
    for index, frame in enumerate(frames):
        path = (directory / frame["file_path"]).resolve()
        if not path.is_relative_to(directory) or path.suffix.lower() != ".png":
            raise ValueError("Each frame must refer to a PNG inside the dataset directory")
        pose = frame["transform_matrix"]
        validate_pose(pose, index == 0)
        record["frames"].append({
            "name": frame.get("name", path.stem),
            "image_sha256": digest(path),
            "camera_angle_x": frame.get("camera_angle_x", source.get("camera_angle_x")),
            "transform_matrix": pose,
        })
    with args.output.open("x") as file:
        json.dump(record, file, indent=2, allow_nan=False)
        file.write("\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    backend = parser.add_mutually_exclusive_group(required=True)
    backend.add_argument("--root", type=lambda path: Path(path).resolve())
    backend.add_argument(
        "--launcher", type=lambda path: Path(path).resolve(),
        help="Installed executable that accepts --views_dir, --output and optional --low_vram",
    )
    parser.add_argument("--port", type=int, default=18198)
    parser.add_argument("--model", default="pixal3d-multiview")
    parser.add_argument("--timeout", type=int, default=5400)
    parser.add_argument("--low-vram", action="store_true")
    args = parser.parse_args()
    if args.root is not None and not (args.root / "inference_mv.py").is_file():
        parser.error("--root must point to an installed Pixal3D checkout")
    if args.launcher is not None and (
        not args.launcher.is_file() or not os.access(args.launcher, os.X_OK)
    ):
        parser.error("--launcher must point to an executable file")
    if not 0 < args.timeout <= 5400:
        parser.error("--timeout must be between 1 and 5400 seconds")
    serve(args.port, "Pixal3D", handler(args, route=ROUTE, field="views", unpack=unpack, run=reconstruct))


if __name__ == "__main__":
    if sys.argv[1:2] == ["rig-record"]:
        try:
            write_rig(sys.argv[2:])
        except (OSError, ValueError, KeyError, TypeError, OverflowError) as error:
            sys.exit(f"Cannot write calibration record: {error}")
    else:
        main()
