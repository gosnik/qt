"""Static import is a separate conversion from editing a native Twine source."""
import json
import time


TWEE = ''':: StoryTitle
The sound

:: StoryData
{"start":"Harbor"}

:: Cliff
High water.

:: Harbor
The tide paused.
(if: true)[A light.]
[[Climb->Cliff]]
[[Missing]]

:: Private [script]
throw new Error("SCRIPT_SENTINEL");
'''
HTML = '''<!doctype html><tw-storydata startnode="2" name="The sound">
<tw-passagedata pid="1" name="Cliff">High water.</tw-passagedata>
<tw-passagedata pid="2" name="Harbor">The tide paused.
(if: true)[A light.]
[[Climb-&gt;Cliff]]
[[Missing]]</tw-passagedata>
<tw-passagedata pid="3" name="Private" tags="script">throw new Error("SCRIPT_SENTINEL");</tw-passagedata>
</tw-storydata>'''


def check(project, kind, click, field, shot, ocr, find):
    source = project / ("coast." + kind)
    raw = (HTML if kind == "html" else TWEE).encode()
    source.write_bytes(raw)
    click("Static Twine import")
    shot("import-form")
    _, y = find("Twee 3")
    field((1140, y + 39), source.name)
    shot("prepared")
    click("Import story")
    time.sleep(.6)
    shot("imported")
    dest = project / "imported-story"
    scenes = json.loads((dest / "novel.json").read_text())["scenes"]
    assert [s["title"] for s in scenes] == ["Cliff", "Harbor"]
    cliff, harbor = [s["id"] for s in scenes]
    graph = json.loads((dest / "story/structure.json").read_text())
    assert graph["entry"] == harbor
    choice, = graph["choices"][harbor]
    assert choice["to"] == cliff and choice["label"] == "Climb"
    assert (dest / f"manuscript/{cliff}.md").read_text().strip() == "High water."
    prose = (dest / f"manuscript/{harbor}.md").read_text()
    assert "The tide paused." in prose and "(if: true)" in prose
    report = (dest / "research/import-report.md").read_text()
    assert all(s in report for s in ("Missing", "macros", "Skipped", "Private")), report
    tree = {p.relative_to(dest): p.read_bytes() for p in dest.rglob("*") if p.is_file()}
    assert not any(b"SCRIPT_SENTINEL" in data for data in tree.values())
    click("Import story")
    assert "existing folder" in ocr(shot("refused"))
    assert tree == {p.relative_to(dest): p.read_bytes() for p in dest.rglob("*") if p.is_file()}
    assert source.read_bytes() == raw
