#!/usr/bin/env python3
"""Verify manuscript publications from a disposable Legacy Coast copy."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import time
import xml.etree.ElementTree as ET
import zipfile

from qt_novelist import install

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("book", type=Path)
p.add_argument("--calibrate", action="store_true")
args = p.parse_args()
assert not any(path.is_symlink() for path in args.book.rglob("*"))
args.output.mkdir(parents=True, exist_ok=True)

def tree_hash(root):
    return {str(f.relative_to(root)): hashlib.sha256(f.read_bytes()).hexdigest()
            for f in root.rglob("*") if f.is_file()}

original = tree_hash(args.book)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(args.book, project, dirs_exist_ok=True)
    meta = project / "novel.json"
    data = json.loads(meta.read_text())
    data.update(author="Ada Publication", front_matter="For the amber harbour.")
    meta.write_text(json.dumps(data))
    notes = project / "story/notes.json"
    if not notes.exists():
        notes = project / "notes.json"
    bible = json.loads(notes.read_text())
    bible["private_test_marker"] = "NEVER-PUBLISH-PRIVATE"
    notes.write_text(json.dumps(bible))
    published = project / "published"
    if published.exists():
        shutil.rmtree(published)
    return home


scope["fixture"] = prepare


def xml_text(data):
    return " ".join(ET.fromstring(data).itertext())


with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    published = project / "published"

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.4)

    editor["palette"](ui, "compose")
    click(1211, 66)
    shot("tools")
    click(1070, 613)
    shot("publish")
    if args.calibrate:
        raise SystemExit(0)

    outputs = {}
    for fmt, x in [("md", 1067), ("docx", 1117), ("epub", 1176), ("pdf", 1228)]:
        click(x, 645 if fmt == "md" else 673)
        deadline = time.monotonic() + 40
        matches = []
        while time.monotonic() < deadline:
            matches = list(published.glob("*." + fmt))
            if matches:
                break
            time.sleep(.2)
        assert len(matches) == 1, (fmt, matches)
        output = matches[0]
        # Atomic publication guarantees the final filename is complete.
        shutil.copy2(output, args.output / output.name)
        outputs[fmt] = output
        shot("published-" + fmt)

    texts = {"md": outputs["md"].read_text()}
    with zipfile.ZipFile(outputs["docx"]) as archive:
        texts["docx"] = xml_text(archive.read("word/document.xml"))
        assert "Ada Publication" in xml_text(archive.read("docProps/core.xml"))
    with zipfile.ZipFile(outputs["epub"]) as archive:
        opf = ET.fromstring(archive.read("OEBPS/content.opf"))
        manifest = {e.attrib["id"]: e.attrib["href"] for e in opf.iter()
                    if e.tag.endswith("}item")}
        spine = [manifest[e.attrib["idref"]] for e in opf.iter() if e.tag.endswith("}itemref")]
        texts["epub"] = " ".join(xml_text(archive.read("OEBPS/" + href)) for href in spine)
        assert "Ada Publication" in xml_text(archive.read("OEBPS/content.opf"))
    texts["pdf"] = sp.check_output(["pdftotext", "-layout", outputs["pdf"], "-"], text=True)
    for fmt, text in texts.items():
        assert "Ada Publication" in text and "For the amber harbour." in text, (fmt, text)
        assert text.index("An existing scene — Return") < text.index("An existing scene — Opening"), fmt
        assert "NEVER-PUBLISH-PRIVATE" not in text, fmt
    assert tree_hash(args.book) == original, "Original book changed"
    assert not server.streams
    print("PASS MD/DOCX/EPUB/PDF metadata, order and private data exclusion")
