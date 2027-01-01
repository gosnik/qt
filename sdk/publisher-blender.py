"""QT Publisher review exchange. Run in Blender with --background --disable-autoexec."""
import argparse
import hashlib
import json
from pathlib import Path
import sys

import bpy


def check(condition, message):
    if not condition:
        raise ValueError(message)


def frame(ms, fps):
    return 1 + (ms * fps + 999) // 1000


def marker_name(index, marker):
    # Blender marker names have a byte limit. The index links to the full ID in the sheet.
    title = marker["title"].encode()[:48].decode(errors="ignore")
    return f"QT {index + 1:03} {title}"


def rate(movie):
    fps = round(movie.fps)
    check(1 <= fps <= 240 and abs(movie.fps - fps) < 0.0001,
          "Choose a constant whole-number frame rate from 1 to 240 fps")
    return fps


def create(video, sheet, sha, output):
    check(output.suffix == ".blend" and not output.exists(), "Choose a new .blend file")
    bpy.ops.wm.read_factory_settings(app_template="Video_Editing")
    scene = bpy.context.scene
    strips = scene.sequence_editor_create().strips
    movie = strips.new_movie("Reviewed cut", str(video), 1, 1)
    fps = rate(movie)
    scene.render.fps = fps
    scene.render.fps_base = 1.0
    scene.frame_start = 1
    scene.frame_end = movie.content_duration
    scene.frame_set(1)
    scene.render.resolution_x = movie.elements[0].orig_width
    scene.render.resolution_y = movie.elements[0].orig_height
    scene["qt_sheet"] = sha
    for i, item in enumerate(sheet["markers"]):
        start = frame(item["start_ms"], fps)
        check(start <= scene.frame_end, "Marker outside cut")
        scene.timeline_markers.new(marker_name(i, item), frame=start)
    check("FINISHED" in bpy.ops.wm.save_as_mainfile(filepath=str(output)), "Save failed")


def collect(video, sheet, sha, edit, output, author):
    check(edit.is_file() and edit.suffix == ".blend", "Select the saved .blend file")
    check(author.strip(), "Enter reviewer name")
    bpy.ops.wm.open_mainfile(filepath=str(edit), load_ui=False, use_scripts=False)
    scene = bpy.context.scene
    check(scene.get("qt_sheet") == sha, "This edit belongs to another production sheet")
    movie, = scene.sequence_editor.strips
    check(movie.type == "MOVIE" and Path(bpy.path.abspath(movie.filepath)).resolve() == video,
          "Expected the original reviewed movie")
    fps = rate(movie)
    check(scene.render.fps == fps and scene.render.fps_base == 1
          and scene.frame_start == movie.content_start == 1 and movie.content_trim_start == 0
          and scene.frame_end == movie.content_duration == movie.duration
          and not movie.use_reverse_frames and not movie.retiming_keys,
          "Timing changed. Review the new cut in Publisher.")
    markers = []
    for i, item in enumerate(sheet["markers"]):
        marker = scene.timeline_markers.get(marker_name(i, item))
        check(marker and marker.frame == frame(item["start_ms"], fps),
              "Missing or moved QT marker")
        markers.append({"beat_id": item["beat_id"], "frame": marker.frame})
    notes = []
    for marker in sorted(scene.timeline_markers, key=lambda m: m.frame):
        if marker.name.startswith("Note:"):
            check(len(marker.name.encode()) < 63, "Note may be truncated. Shorten the marker.")
            text = marker.name[5:].strip()
            check(text and 1 <= marker.frame <= scene.frame_end, "Invalid note marker")
            notes.append({"frame": marker.frame, "author": author, "text": text})
    check(1 <= len(notes) <= 100, "Add 1–100 timeline markers named Note: followed by feedback")
    with output.open("x", encoding="utf8") as stream:
        json.dump(dict(schema="qt.blender-feedback.v1", sheet_sha256=sha, fps=fps,
                       markers=markers, notes=notes), stream, indent=2)


def main():
    check(bpy.app.background, "Run the adapter in a fresh background Blender process")
    parser = argparse.ArgumentParser()
    parser.add_argument("sheet", type=Path)
    parser.add_argument("edit", type=Path)
    parser.add_argument("--feedback", type=Path)
    parser.add_argument("--author", default="")
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    sheet_path = args.sheet.resolve(strict=True)
    raw = sheet_path.read_bytes()
    sheet = json.loads(raw)
    check(sheet["schema"] == "qt.production-sheet.v1", "Expected QT production sheet")
    video = (sheet_path.parent / sheet["video"]).resolve(strict=True)
    check(video.is_relative_to(sheet_path.parent) and video.is_file(), "Invalid project video")
    with video.open("rb") as stream:
        check(hashlib.file_digest(stream, "sha256").hexdigest() == sheet["video_revision"],
              "Cut changed since approval")
    sha = hashlib.sha256(raw).hexdigest()
    if args.feedback:
        collect(video, sheet, sha, args.edit.absolute(), args.feedback, args.author)
    else:
        create(video, sheet, sha, args.edit.absolute())


if __name__ == "__main__":
    main()
