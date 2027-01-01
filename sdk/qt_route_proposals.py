"""Exercise the notebook queue from a cited finding, without approving canon."""
import json
import time


def propose(ui, click, shot, root, kind):
    project = root / "project-first"
    notes = project / "story/notes.json"
    scene = project / "manuscript/scene-002.md"
    prose = scene.read_bytes()
    original = json.loads(notes.read_text())
    relationship = kind == "relationship"
    key = "relationships" if relationship else "notes"
    fields = ({"from": "kit", "label": "helps", "to": "jo"} if relationship else
              {"subject": "kit", "attribute": "direction", "claim": "home"})
    click("Propose " + kind)
    shot("proposal-form")
    for index, value in enumerate(fields.values()):
        if index:
            ui.key("Tab")
        time.sleep(.25)
        for char in value:
            ui.key(char)
            time.sleep(.04)
    shot("proposal-filled")
    assert json.loads(notes.read_text()) == original
    click("Queue proposal")
    shot("queued")
    updated = json.loads(notes.read_text())
    item = updated[key].pop()
    if key not in original:
        assert updated.pop(key) == []
    assert updated == original
    assert item["state"] == "proposed" and all(item[k] == v for k, v in fields.items()), item
    assert item["sources"] == [{"quote": "Return", "scene": "scene-002"}], item
    assert scene.read_bytes() == prose
