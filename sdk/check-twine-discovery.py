"""Find the Twine workspace by author vocabulary on a private Linux display."""
import argparse
import csv
from contextlib import nullcontext
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, cli, output, evidence=False, memory=False, *, prepared=None):
    evidence = evidence or memory
    output.mkdir(parents=True, exist_ok=True)
    # An enclosing isolated desktop fixture can reuse this exact project,
    # package grant and private home for a subsequent disclosure check.
    directory = tempfile.TemporaryDirectory() if prepared is None else nullcontext(prepared[0])
    with directory as tmp, private_display(60) as (display, d):
        home = Path(tmp, "home") if prepared is None else prepared[1]
        project = Path(tmp, "project-first")
        if prepared is None:
            home.mkdir()
            project.mkdir()
        else:
            assert memory and project.is_dir() and home.is_dir()
        original = Path("crates/qt-novel/tests/fixtures/harlowe-roundtrip.twee").read_bytes()
        story = project / "bracken.twee"
        with story.open("xb") as f:
            f.write(original)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", PI_OFFLINE="1")

        def workbench(*args):
            return sp.check_output([cli, "workbench", *args], cwd=project,
                                   env=env, text=True).strip()

        for active, replay in ([(True, False), (True, True)] if evidence else [(False, False), (True, False)]):
            if prepared is None and active and not replay:
                package = Path(tmp, "novelist.wspkg")
                pin = workbench("pack", Path("examples/workbenches/novelist").resolve(), package)
                workbench("install", package, pin)
                workbench("enable", pin)
                workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
            with child([binary, "--cwd", project, "--no-extensions"], cwd=project, env=env) as app:
                ui = Desktop(d, window(display, app))
                time.sleep(2)

                def read(label):
                    time.sleep(.8)
                    if replay:
                        label = "replay-" + label
                    path = output / (label + ".png")
                    sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                    text = sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                           text=True, stderr=sp.DEVNULL)
                    (output / (label + ".txt")).write_text(text)
                    return " ".join(text.lower().split())

                queries = ["harlowe", "sugarcube", "branching story", "passage map", "node editor"] if active else ["twine"]
                if evidence:
                    queries = ["harlowe"]
                for query in queries:
                    ui.key("k", "Control_L")
                    time.sleep(.4)
                    for char in query:
                        ui.key("space" if char == " " else char)
                        time.sleep(.04)
                    result = read(query.replace(" ", "-"))
                    assert "twine" in result, result
                    if query == queries[-1]:
                        ui.key("Return")
                    else:
                        ui.key("Escape")
                        time.sleep(.4)
                if active:
                    opened = read("central")
                    if replay:
                        assert "recover draft" in opened and "bracken.twee" in opened, opened
                        ui.click(318, 219)
                    else:
                        assert "open bracken.twee" in opened and "branching story" in opened, opened
                        ui.click(346, 155)
                    time.sleep(1)
                    loaded = read("loaded")
                    assert "bracken pier" in loaded and ("passage map" in loaded or (replay and "the harbour is quiet" in loaded)), loaded
                    if evidence:
                        def press(name, phrase):
                            read(name)
                            data = sp.check_output(["tesseract", output/(("replay-" if replay else "")+name+".png"), "stdout", "--psm", "11", "tsv"],
                                                   text=True, stderr=sp.DEVNULL)
                            words = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                                     if r["text"].strip() and 260 < int(r["left"]) < 920]
                            tokens = phrase.split()
                            normalize = lambda s: "".join(c for c in s.lower() if c.isalnum())
                            for i, word in enumerate(words):
                                if [normalize(r["text"]) for r in words[i:i+len(tokens)]] == tokens:
                                    ui.click(int(word["left"])+int(word["width"])//2,
                                             int(word["top"])+int(word["height"])//2)
                                    return
                            raise AssertionError(f"Missing {phrase} in {name}")

                        ui.click(509, 214)
                        press("play", "play from beginning")
                        time.sleep(3)
                        press("playing", "review route")
                        if not replay:
                            press("route", "pin reviewed route")
                            press("pinned", "review passage evidence")
                            press("evidence", "approve passage match")
                        result = read("approved")
                        assert "reviewed passage" in result and "the harbour is quiet" in result, result
                        record, = (home/"story-memory").rglob("*.route.json")
                        saved = record.read_text()
                        assert not any(term in saved for term in ("Quay","quiet","lantern","bracken"))
                        assert json.loads(saved)["evidence"]["span"] == [0,21]
                        if memory:
                            route_fingerprint = json.loads(saved)
                            route_fingerprint.pop("claim", None)
                            # Adding a claim upgrades the record from v1 to v2;
                            # the scope, pin and evidence must remain identical.
                            assert route_fingerprint["version"] in (1, 2), route_fingerprint
                            route_fingerprint["version"] = 2

                            def enter(phrase, value):
                                press("field-" + phrase.lower().replace(" ", "-"), phrase.lower())
                                ui.key("a", "Control_L")
                                for char in value:
                                    ui.key("space" if char == " " else char)
                                    time.sleep(.04)

                            def wait_claim(approved):
                                deadline = time.monotonic() + 8
                                while time.monotonic() < deadline:
                                    current = json.loads(record.read_text())
                                    claim = current.get("claim")
                                    if claim and claim.get("approved") == approved:
                                        return claim
                                    time.sleep(.15)
                                read("memory-write-timeout")
                                raise AssertionError(f"Claim not saved: {current}")

                            if not replay:
                                press("memory-open", "add to story memory")
                                enter("Property", "signalmark")
                                enter("Author interpretation", "authornote")
                                press("memory-stage", "stage memory")
                                pending = wait_claim(False)
                                assert pending == {"property": "signalmark", "value": "authornote", "approved": False}, pending
                                # The small low-contrast button is not reliably
                                # recognized by Tesseract. Check the surrounding
                                # review state before using its calibrated position.
                                review = read("memory-approve")
                                assert "for review" in review and "authornote" in review, review
                                ui.click(330, 759)
                                read("memory-approved")
                                approved = wait_claim(True)
                                assert approved == {"property": "signalmark", "value": "authornote", "approved": True}, approved
                            else:
                                assert json.loads(saved)["claim"] == {
                                    "property": "signalmark", "value": "authornote", "approved": True
                                }
                                shown = read("memory-restored")
                                assert "signalmark" in shown and "authornote" in shown, shown
                                if prepared is not None:
                                    # Leave the interpretation approved for the next
                                    # launch. Returning still closes this desktop.
                                    assert story.read_bytes() == original
                                    return record
                                ui.click(330, 786)
                                read("memory-removed")
                                deadline = time.monotonic() + 8
                                while json.loads(record.read_text()).get("claim") and time.monotonic() < deadline:
                                    time.sleep(.15)
                                assert not json.loads(record.read_text()).get("claim")
                            updated = json.loads(record.read_text())
                            updated.pop("claim", None)
                            assert updated == route_fingerprint, "Memory changed the route fingerprint"
                        if not replay:
                            continue
                        press("remove", "forget passage match")
                        read("removed")
                        assert not json.loads(record.read_text()).get("evidence")
                        assert story.read_bytes() == original
                        continue
                    ui.click(445, 207)
                    mapped = read("map")
                    assert "signal gate" in mapped and "quay" in mapped, mapped
                else:
                    review = read("inactive")
                    assert "review bundled novelist" in review, review
            assert story.read_bytes() == original
            assert not (project / "novel.json").exists()
        print("PASS", fingerprint(binary))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["binary", "cli", "output"]:
        parser.add_argument(name, type=Path)
    parser.add_argument("--evidence", action="store_true")
    parser.add_argument("--memory", action="store_true", help="Check separately approved private Story Memory")
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve(), args.evidence, args.memory)
