#!/usr/bin/env python3
"""Isolated linked-profile desktop probe on a disposable Legacy Coast copy."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('binary', type=Path)
parser.add_argument('output', type=Path)
parser.add_argument('cli', type=Path)
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
original = Path('target/spatial/legacy-coast').resolve()
notebook = original / 'story/notes.json'
before = hashlib.sha256(notebook.read_bytes()).hexdigest()
editor = runpy.run_path(str(Path(__file__).with_name('measure-editor.py')))
install(editor, args.cli)
globals_ = editor['desktop'].__wrapped__.__globals__
activate = globals_['fixture']
def fixture(root, port, source):
    home = activate(root, port, source)
    shutil.copytree(original, root / 'project-first', dirs_exist_ok=True)
    return home
globals_['fixture'] = fixture
with editor['desktop'](args.binary.resolve(), 60) as (ui, display, server, root):
    def shot(name):
        time.sleep(1)
        sp.run(['import', '-display', display, '-window', hex(ui.win),
                args.output / (name + '.png')], check=True)
    editor['palette'](ui, 'compose')
    shot('write')
    ui.click(1211, 66)
    time.sleep(.6)
    ui.click(1070, 382)
    ui.click(1100, 412)
    shot('loaded')
    ui.click(1070, 570)
    shot('ada')
    ui.click(1127, 766)
    shot('kit')
    XT.XTestFakeMotionEvent(ui.d, -1, 1200, 750, 0)
    for _ in range(4):
        XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
        XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
    X.XFlush(ui.d)
    shot('scrolled')
    ui.click(1058, 446)
    shot('back-ada')
    ui.click(1200, 520)
    shot('reopened')
    saved = json.loads((root / 'project-first/story/notes.json').read_text())
    assert saved['relationships'][0]['state'] == 'proposed', saved['relationships']
    ui.click(1270, 545)
    shot('rejected')
    saved = json.loads((root / 'project-first/story/notes.json').read_text())
    assert saved['relationships'][0]['state'] == 'rejected'
    ui.click(1200, 545)
    shot('reopen-again')
    saved = json.loads((root / 'project-first/story/notes.json').read_text())
    assert saved['relationships'][0]['state'] == 'proposed'
    ui.click(1200, 545)
    shot('approved')
    saved = json.loads((root / 'project-first/story/notes.json').read_text())
    assert saved['relationships'][0]['state'] == 'approved'
    ui.click(1080, 444)
    shot('profile-form')
    ui.click(1080, 349)
    ui.key('a', 'Control_L')
    for key in 'Adeline': ui.key(key)
    ui.click(1080, 405)
    for key in 'Navigator': ui.key(key)
    ui.click(1080, 555)
    shot('profile-saved')
    saved = json.loads((root / 'project-first/story/notes.json').read_text())
    ada = next(e for e in saved['entities'] if e['id'] == 'ada')
    assert ada['name'] == 'adeline' and ada['description'] == 'navigator', ada
    ui.click(1100, 642)
    shot('new-relationship-form')
    ui.click(1100, 376)
    shot('from-menu')
    ui.click(1080, 439)
    ui.click(1090, 484)
    shot('to-menu')
    ui.click(1080, 515)
    ui.click(1080, 430)
    ui.key('a', 'Control_L')
    for key in 'guides': ui.key(key)
    ui.click(1080, 555)
    shot('relationship-saved')
    saved = json.loads((root / 'project-first/story/notes.json').read_text())
    link = saved['relationships'][0]
    assert (link['from'], link['to'], link['label'], link['state']) == ('kit', 'ada', 'guides', 'proposed'), link
    baseline = json.loads(notebook.read_text())
    assert link['sources'] == baseline['relationships'][0]['sources']
    assert saved['notes'] == baseline['notes']
    local = root / 'project-first/story/notes.json'
    external = local.read_bytes() + b'\n'
    local.write_bytes(external)
    ui.click(1200, 690)
    shot('stale-refused')
    assert local.read_bytes() == external
    shot('bible')
    text = sp.check_output(['tesseract', args.output / 'bible.png', 'stdout', '--psm', '11'],
                           text=True, stderr=sp.DEVNULL)
    (args.output / 'bible.txt').write_text(text)
    assert 'notebook changed' in text.lower(), text
    for image, expected in [('ada', ['ada', 'trusts', 'kit', 'scene-002']), ('kit', ['kit', 'skipper', 'trusts', 'ada', 'scene-002']), ('back-ada', ['ada', 'trusts', 'kit'])]:
        seen = sp.check_output(['tesseract', args.output / (image + '.png'), 'stdout', '--psm', '11'], text=True, stderr=sp.DEVNULL).lower()
        assert all(word in seen for word in expected), (image, seen)
    assert not server.streams
assert hashlib.sha256(notebook.read_bytes()).hexdigest() == before
print('PASS linked profiles, source evidence, reopen/reject/reopen/approve and original isolation; profile and relationship edits checked; stale notebook refusal checked')
