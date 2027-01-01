#!/usr/bin/env python3
"""Export Qt workflow inputs from one provisioned SUPRA-Tex Pixal3D frontend run."""

import argparse
import base64
import io
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile

from worker import (
    CAMERA, GLB_LIMIT, LIMIT, alignment_record, handler, run_process, serve,
    validate_geometry, validate_images,
)

PREP_ROUTE = "/v1/3d/observation-generations"
PREP_MIME = "application/vnd.qt.supra-preparation+zip"
IMAGE_MIMES = {"image/png": "PNG", "image/jpeg": "JPEG", "image/webp": "WEBP"}


def geometry_arrays(path):
    import numpy as np
    import torch

    # This file is produced by the configured frontend in our temporary
    # directory. Load the tensor state on the CPU without pickle globals.
    mesh = torch.load(path, map_location="cpu", weights_only=True)
    verts = mesh["verts"].detach().float().numpy()
    faces = mesh["faces"].detach().numpy()
    if any(array.ndim != 2 or array.shape[1] != 3 or not 0 < len(array) <= 4_000_000
           for array in (verts, faces)):
        raise ValueError("Expected nonempty vertex and triangle arrays with three columns")
    if not np.isfinite(verts).all() or faces.dtype.kind not in "iu":
        raise ValueError("Geometry contains invalid coordinates or triangle indices")
    if faces.min() < 0 or faces.max() >= len(verts):
        raise ValueError("Geometry has a triangle index outside the vertex array")
    return verts.astype("<f4", copy=False), faces.astype("<i4", copy=False)


def write_mesh(path, verts, faces):
    import numpy as np

    # Canonical geometry is Z-up. Rotate its display copy into glTF's Y-up
    # frame, with the canonical front camera now on the positive Z axis.
    display = verts[:, [0, 2, 1]].copy()
    display[:, 2] *= -1
    indices = faces.astype("<u4", copy=False)
    buffer_size = display.nbytes + indices.nbytes
    mesh = {
        "asset": {"version": "2.0", "generator": "Qt SUPRA-Tex observation preparation"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": buffer_size}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": display.nbytes, "target": 34962},
            {"buffer": 0, "byteOffset": display.nbytes, "byteLength": indices.nbytes, "target": 34963},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": len(display), "type": "VEC3",
             "min": display.min(axis=0).tolist(), "max": display.max(axis=0).tolist()},
            {"bufferView": 1, "componentType": 5125, "count": indices.size, "type": "SCALAR"},
        ],
    }
    header = json.dumps(mesh, separators=(",", ":"), allow_nan=False).encode()
    header += b" " * (-len(header) % 4)
    with path.open("xb") as file:
        file.write(struct.pack("<4sII", b"glTF", 2, 28 + len(header) + buffer_size))
        file.write(struct.pack("<I4s", len(header), b"JSON"))
        file.write(header)
        file.write(struct.pack("<I4s", buffer_size, b"BIN\0"))
        np.ascontiguousarray(display, dtype="<f4").tofile(file)
        np.ascontiguousarray(indices).tofile(file)


def frontend(args, ready, reference, output, client=None):
    command = [
        sys.executable, "-m", "supratex.frontend.pipeline",
        "--input", str(reference), "--output", str(output),
        "--moge-model", str(ready / "external/moge2"),
        "--geometry-package", str(args.root / "deployment/runtime/geometry"),
        "--geometry-model", str(ready / "geometry"),
        "--material-base", str(ready / "external/qwen-base"),
        "--material-model", str(ready / "project/material"),
        "--local-files-only", "--no-filter",
    ]
    if args.use_input_alpha:
        command.append("--use-input-alpha")
    else:
        command += ["--rmbg-model", str(ready / "external/rmbg2")]
    if args.low_vram:
        command.append("--low-vram")
    if args.scale_search:
        command.append("--geometry-scale-search")
    env = dict(os.environ, TORCH_HOME=str(ready / "torch"))
    if client is None:
        subprocess.run(command, cwd=args.root, env=env, check=True)
    else:
        run_process(command, args.root, args.timeout, client, env=env)


def prepared_root(args):
    ready = args.prepared or args.root / "ckpts/ready"
    runtime = args.root / "deployment/runtime/geometry"
    files = (
        runtime / "pixal3d/pipelines/pixal3d_image_to_3d.py",
        ready / "geometry/pipeline.json",
    )
    models = [ready / name for name in ("external/moge2", "external/qwen-base", "project/material")]
    if not args.use_input_alpha:
        models.append(ready / "external/rmbg2")
    missing = [str(path) for path in files if not path.is_file()]
    missing.extend(str(path) for path in models if not path.is_dir())
    if missing:
        raise ValueError("Missing SUPRA-Tex preparation files or model directories:\n  " + "\n  ".join(missing))
    return ready


def prepare(args, client=None):
    import numpy as np
    from PIL import Image

    # Check for an existing destination before loading any model.
    if os.path.lexists(args.output):
        raise FileExistsError(f"Output already exists: {args.output}")
    ready = prepared_root(args)
    with tempfile.TemporaryDirectory(prefix=".qt-observation-", dir=args.output.parent) as tmp:
        work = Path(tmp)
        exported = work / "exported"
        exported.mkdir()
        snapshot = work / "reference"
        shutil.copyfile(args.input, snapshot)
        formats = {"PNG": ".png", "JPEG": ".jpg", "WEBP": ".webp"}
        with Image.open(snapshot, formats=list(formats)) as image:
            reference = exported / ("reference" + formats[image.format])
            image.verify()
        snapshot.rename(reference)

        output = work / "frontend"
        frontend(args, ready, reference, output, client)
        geometry = exported / "geometry.npz"
        verts, faces = geometry_arrays(output / "geometry.pt")
        np.savez_compressed(geometry, verts=verts, faces=faces)
        validate_geometry(geometry)
        mesh = exported / "reconstruction.glb"
        write_mesh(mesh, verts, faces)
        validate_images(output)
        for name in ("condition_rgba.png", "albedo.png", "mra.png"):
            shutil.copyfile(output / name, exported / name)
        camera = json.loads((output / "camera.json").read_text())
        record = alignment_record(camera, {
            "reference": reference, "mesh": mesh, "geometry": geometry,
            "condition": exported / "condition_rgba.png",
            "albedo": exported / "albedo.png", "mra": exported / "mra.png",
        })
        alignment = json.dumps(record, indent=2, allow_nan=False) + "\n"
        packaged = ("geometry.npz", "condition_rgba.png", "albedo.png", "mra.png")
        if sum((exported / name).stat().st_size for name in packaged) + len(alignment) > LIMIT - 4096:
            raise ValueError("Aligned observations exceed the workflow upload limit")
        (exported / "observation.alignment.json").write_text(alignment, encoding="utf-8")

        # Reserve the destination with mkdir so concurrent invocations cannot
        # replace a completed export. Publish the validated directory together.
        args.output.mkdir()
        try:
            exported.replace(args.output)
        except OSError:
            args.output.rmdir()
            raise


def unpack_reference(encoded, stage):
    from PIL import Image

    prefix, separator, payload = encoded.partition(";base64,") if isinstance(encoded, str) else ("", "", "")
    mime = prefix.removeprefix("data:")
    if not separator or not prefix.startswith("data:") or mime not in IMAGE_MIMES:
        raise ValueError("Expected a PNG, JPEG or WebP data URL")
    data = base64.b64decode(payload, validate=True)
    if not 0 < len(data) <= LIMIT:
        raise ValueError("Reference image exceeds 64 MiB")
    try:
        with Image.open(io.BytesIO(data), formats=[IMAGE_MIMES[mime]]) as image:
            if image.width * image.height > 64_000_000:
                raise ValueError("Reference exceeds the pixel limit")
            image.verify()
    except Image.DecompressionBombError as exc:
        raise ValueError("Reference exceeds the pixel limit") from exc
    (stage / "reference").write_bytes(data)


def prepare_result(args, client, stage):
    output = stage / "prepared"
    options = argparse.Namespace(**{**vars(args), "input": stage / "reference", "output": output})
    try:
        prepare(options, client)
        alignment = (output / "observation.alignment.json").read_bytes()
        record = json.loads(alignment)
        inner = stage / "observations.zip"
        with zipfile.ZipFile(inner, "w", compression=zipfile.ZIP_STORED) as archive:
            for name in ("geometry.npz", "condition_rgba.png", "albedo.png", "mra.png"):
                archive.write(output / name, name)
            archive.writestr("alignment.json", alignment)
            archive.writestr("camera.json", json.dumps({key: record[key] for key in CAMERA}))
        if inner.stat().st_size > LIMIT:
            raise ValueError("Aligned observations exceed 64 MiB")
        result = stage / "result.zip"
        with zipfile.ZipFile(result, "w", compression=zipfile.ZIP_STORED) as archive:
            archive.write(output / "reconstruction.glb", "reconstruction.glb")
            archive.write(inner, "observations.zip")
        size = result.stat().st_size
        if size > GLB_LIMIT:
            raise ValueError("Preparation result exceeds 512 MiB")
    except (ValueError, KeyError, TypeError, zipfile.BadZipFile) as error:
        raise RuntimeError(f"Invalid preparation output: {error}") from error
    return result, size


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=lambda path: Path(path).resolve(), required=True)
    parser.add_argument("--prepared", type=lambda path: Path(path).resolve())
    parser.add_argument("--input", type=lambda path: Path(path).absolute())
    parser.add_argument("--output", type=lambda path: Path(path).absolute())
    parser.add_argument("--use-input-alpha", action="store_true")
    parser.add_argument("--low-vram", action="store_true")
    parser.add_argument("--scale-search", action="store_true")
    parser.add_argument("--serve", action="store_true")
    parser.add_argument("--port", type=int, default=18199)
    parser.add_argument("--model", default="supra-prepare")
    parser.add_argument("--timeout", type=int, default=5400)
    args = parser.parse_args()
    try:
        if not args.serve and (args.input is None or args.output is None):
            parser.error("--input and --output are required unless --serve is used")
        if args.serve:
            if not 0 < args.timeout <= 5400:
                parser.error("--timeout must be between 1 and 5400 seconds")
            prepared_root(args)
            serve(args.port, "SUPRA preparation", handler(
                args, route=PREP_ROUTE, field="image", unpack=unpack_reference,
                run=prepare_result, result_mime=PREP_MIME,
            ))
            return
        prepare(args)
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.CalledProcessError) as error:
        sys.exit(f"Cannot prepare observations: {error}")
    print(args.output)


if __name__ == "__main__":
    main()
