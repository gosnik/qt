"""Check a later character discovery from a note with an earlier source."""
import json


def check(project, click, shot, find, ocr):
    notes = project / "story/notes.json"
    baseline = json.loads(notes.read_text())
    click("Story bible")
    click("Load story bible")
    shot("loaded")
    click("Author notes")
    shot("notes")
    click("Reveal to character")
    shot("reveal")
    click("Ada")
    shot("saved")
    local = json.loads(notes.read_text())
    expected = baseline["notes"][0]
    assert expected["sources"][0]["scene"] == "scene-002"
    expected["known_by"].append({"character": "@ada", "character_id": "ada", "scene": "scene-001"})
    assert local == baseline, local["notes"]
    click("Reveal to character")
    shot("existing")
    click("Ada")
    assert json.loads(notes.read_text()) == baseline
    # A second writer updates the note before the next action.
    expected["claim"] = "replacement"
    notes.write_text(json.dumps(baseline))
    before = notes.read_bytes()
    click("Reveal to reader here")
    shot("stale")
    assert notes.read_bytes() == before
    assert "notebook changed" in ocr(shot("refusal"))
    click("Reload story bible")
    click("Reveal to reader here")
    shot("reader")
    expected["reader_at"] = ["scene-001"]
    assert json.loads(notes.read_text()) == baseline


def claim(project, kind, click, field, shot, find, ocr):
    notes = project / "story/notes.json"
    baseline = json.loads(notes.read_text())
    click("Story bible")
    click("Load story bible")
    click("Ada")
    shot("profile")
    click("Add note")
    shot("form")
    if kind != "fact":
        click("fact")
        click(kind)
    field((1150, find("Attribute")[1] + 24), "weather")
    field((1150, find("Claim")[1] + 24), "opening")
    shot("draft")
    click("Save entry")
    shot("proposed")
    proposed = json.loads(notes.read_text())
    assert len(proposed["notes"]) == len(baseline["notes"]) + 1
    entry = proposed["notes"][-1]
    assert entry["subject_id"] == "ada" and entry["kind"] == kind, entry
    assert entry["state"] == "proposed" and entry["sources"][0]["scene"] == "scene-001"
    click("Author notes")
    click("Approve note")
    shot("approved")
    entry["state"] = "approved"
    assert json.loads(notes.read_text()) == proposed
    click("Story bible")
    click("Research")
    click("timeline")
    click("search")
    field(find("Search terms"), "opening")
    click("Run report")
    report = ocr(shot("report"))
    label = "truth" if kind == "fact" else kind
    assert f"note {label}" in report and "approved" in report, report
    assert "manuscript/scene-001.md:1" in report and report.count("existing scene") >= 2, report
    assert json.loads(notes.read_text()) == proposed


def entity(project, kind, click, field, shot, find):
    notes = project / "story/notes.json"
    baseline = json.loads(notes.read_text())
    baseline["custom"] = {"revision": "blue"}
    notes.write_text(json.dumps(baseline))
    click("Story bible")
    click("Load story bible")
    click("New entry")
    shot("new")
    field((1140, find("Stable ID")[1] + 24), "beacon")
    if kind != "character":
        click("character")
        click(kind)
    field((1140, find("Name")[1] + 27), "lighthouse")
    shot("filled")
    click("Save entry")
    shot("created")
    current = json.loads(notes.read_text())
    created = current["entities"][-1]
    assert created["id"] == "beacon" and created["name"] == "lighthouse", created
    assert created["kind"] == kind and created["sources"][0]["scene"] == "scene-001"
    baseline["entities"].append(created.copy())
    assert current == baseline
    click("Edit profile")
    field((1140, find("Name")[1] + 27), "lantern")
    click("Save entry")
    shot("renamed")
    updated = json.loads(notes.read_text())
    baseline["entities"][-1]["name"] = "lantern"
    if updated["entities"][-1].get("confirmed_aliases") == []:
        baseline["entities"][-1]["confirmed_aliases"] = []
    assert updated == baseline, updated["entities"][-1]
