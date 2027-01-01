#!/usr/bin/env python3
"""Run calibrated Pixal3D using the installed ai-stack runtime on Plex.

Launch through ai-stack/inference/pixal3d/run.sh so the environment and GPU
ownership match the configured worker.
"""

import argparse
import json
import math
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

import numpy as np
from PIL import Image

CONDITIONING_SIZES = (512, 1024)


def conditioning_views(directory):
    record = json.loads((directory / "transforms.json").read_text())
    frames = record["frames"]
    poses = np.asarray([frame["transform_matrix"] for frame in frames], dtype=np.float32)
    fov = np.asarray([frame["camera_angle_x"] for frame in frames], dtype=np.float32)
    scale = float(record["mesh_scale"])
    if (
        not 2 <= len(frames) <= 8
        or poses.shape != (len(frames), 4, 4)
        or not np.isfinite(poses).all()
        or not np.all((fov > 0) & (fov < math.pi))
        or not math.isfinite(scale)
        or scale <= 0
    ):
        raise ValueError("Invalid staged Pixal3D camera record")
    distance = np.linalg.norm(poses[:, :3, 3], axis=-1)
    if not np.all(np.isfinite(distance) & (distance > 0)):
        raise ValueError("Invalid staged camera radius")

    images = {size: [] for size in CONDITIONING_SIZES}
    for index, frame in enumerate(frames):
        if frame["file_path"] != f"view-{index:02}.png":
            raise ValueError("Invalid staged Pixal3D view filename")
        with Image.open(directory / frame["file_path"], formats=["PNG"]) as source:
            image = source.convert("RGBA")
        for size in CONDITIONING_SIZES:
            resized = image.resize((size, size), Image.Resampling.LANCZOS)
            rgba = np.asarray(resized, dtype=np.float32) / 255
            images[size].append((rgba[:, :, :3] * rgba[:, :, 3:]).transpose(2, 0, 1))
    return {
        "images": {size: np.stack(values)[None] for size, values in images.items()},
        "camera_angle_x": fov[None],
        "camera_distance": distance[None],
        "transform_matrix": poses[None],
        "mesh_scale": scale,
        "view_names": [frame["name"] for frame in frames],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--views_dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--low_vram", action="store_true")
    args = parser.parse_args()
    runtime = Path.cwd()
    if not all((runtime / name).is_file() for name in
               ("pipeline_mv.json", "projection.py", "export_glb.py")):
        parser.error("Run this launcher from the installed Plex Pixal3D runtime")

    views = conditioning_views(args.views_dir)
    sys.path.insert(0, str(runtime))
    import torch
    import trimesh
    from export_glb import export
    from pixal3d.pipelines import Pixal3DMVImageTo3DPipeline
    from projection import install

    views["images"] = {size: torch.from_numpy(array) for size, array in views["images"].items()}
    for key in ("camera_angle_x", "camera_distance", "transform_matrix"):
        views[key] = torch.from_numpy(views[key])
    pipeline = Pixal3DMVImageTo3DPipeline.from_pretrained(str(runtime), "pipeline_mv.json")
    pipeline.low_vram = args.low_vram
    install(pipeline, multi=True)
    if args.low_vram:
        pipeline._device = torch.device("cuda")
    else:
        pipeline.cuda()
        for stage in ("ss", "shape_512", "shape_1024", "tex_1024"):
            getattr(pipeline, f"image_cond_model_{stage}").cuda()
    # Match the installed Plex worker's 1024 cascade in either memory mode.
    with torch.no_grad():
        mesh = pipeline.run_mv(views, seed=42, pipeline_type="1024_cascade")[0].to("cpu")
    with TemporaryDirectory(dir=args.output.parent) as temporary:
        rotated = Path(temporary) / "rotated.glb"
        export(mesh, str(rotated), faces=80000, size=1024)
        result = trimesh.load_mesh(rotated, process=False)
        # The shared CPU exporter converts (x, y, z) to (x, z, -y).
        # Keep Pixal3D's native Y-up coordinates for its calibrated camera.
        result.apply_transform(((1, 0, 0, 0), (0, 0, -1, 0),
                                (0, 1, 0, 0), (0, 0, 0, 1)))
        result.export(args.output)


if __name__ == "__main__":
    main()
