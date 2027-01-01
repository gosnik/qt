#!/usr/bin/env python3
"""Check floating and redocking in a disposable Linux desktop profile."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, private_display, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('binary', type=Path)
p.add_argument('output', type=Path)
a = p.parse_args()
out = a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(prefix='qt-floating-') as tmp, private_display(60) as (display, d):
    root = Path(tmp)
    project, home = root / 'project-first', root / 'agent'
    project.mkdir(); home.mkdir()
    source = project / 'Harbor.rs'
    original = b'fn main() {\n    println!("harbor");\n}\n'
    source.write_bytes(original)
    env = dict(HOME=tmp, PATH=os.environ['PATH'], DISPLAY=display,
               QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
               WGPU_BACKEND='vulkan', PI_OFFLINE='1')
    def shot(ui, name):
        time.sleep(.8)
        sp.run(['import', '-display', display, '-window', hex(ui.win), out / (name+'.png')], check=True)
    def label_position(name, word):
        data = sp.check_output(['tesseract', out / (name+'.png'), 'stdout', '--psm', '11', 'tsv'], stderr=sp.DEVNULL, text=True)
        row = next(r for r in csv.DictReader(io.StringIO(data), delimiter='\t') if r['text'].lower() == word.lower())
        return int(row['left']), int(row['top'])
    def interior_extent(name, label):
        pixels = sp.check_output(['convert', out / (name+'.png'), '-depth', '8', 'rgb:-'])
        def pixel(x, y):
            i = (y * 1320 + x) * 3
            return pixels[i:i+3]
        x, y = label[0] + 80, label[1] + 300
        color = pixel(x, y)
        right, bottom = x, y
        while right + 1 < 1320 and pixel(right + 1, y) == color:
            right += 1
        while bottom + 1 < 880 and pixel(x, bottom + 1) == color:
            bottom += 1
        assert right > x + 40 and bottom > y + 40, (name, x, y, right, bottom)
        return right, bottom
    def drag(x, y, xx, yy):
        XT.XTestFakeMotionEvent(d, -1, x, y, 0); X.XFlush(d); time.sleep(.2)
        XT.XTestFakeButtonEvent(d, 1, 1, 0); X.XFlush(d); time.sleep(.2)
        for n in range(1, 26):
            XT.XTestFakeMotionEvent(d, -1, x+(xx-x)*n//25, y+(yy-y)*n//25, 0)
            X.XFlush(d); time.sleep(.04)
        time.sleep(.4)
        XT.XTestFakeButtonEvent(d, 1, 0, 0); X.XFlush(d); time.sleep(1)
    with child([a.binary.resolve(), '--cwd', project, '--no-extensions'], cwd=project, env=env) as app:
        ui = Desktop(d, window(display, app)); time.sleep(2)
        shot(ui, 'initial')
        ui.click(75, 216); time.sleep(1)
        shot(ui, 'opened')
        ui.click(350, 300); ui.key('Home', 'Control_L'); ui.key('x'); time.sleep(.4)
        assert source.read_bytes() == original
        shot(ui, 'dirty')
        XT.XTestFakeMotionEvent(d, -1, 990, 66, 0); X.XFlush(d)
        for down in (1, 0):
            XT.XTestFakeButtonEvent(d, 3, down, 0); X.XFlush(d); time.sleep(.1)
        shot(ui, 'menu')
        eject = label_position('menu', 'Eject')
        ui.click(eject[0] + 10, eject[1] + 6)
        shot(ui, 'floating')
        files = list((home / 'layouts/egui').glob('*.json'))
        assert len(files) == 1
        state = json.loads(files[0].read_text())
        surfaces = state['trees']['Develop']['surfaces']
        assert sum(isinstance(s, dict) and 'Window' in s for s in surfaces) == 1
        (out / 'layout.json').write_text(json.dumps(state, indent=2))
        time.sleep(2)
        assert source.read_bytes() == original
        ui.key('F4', 'Alt_L'); time.sleep(2)
        if app.poll() is None:
            shot(ui, 'close-prompt')
        print('Alt-F4 exited:', app.poll() is not None)
    assert source.read_bytes() == original
    with child([a.binary.resolve(), '--cwd', project, '--no-extensions'], cwd=project, env=env) as reopened:
        ui = Desktop(d, window(display, reopened)); time.sleep(3)
        shot(ui, 'reopened')
        assert source.read_bytes() == original
        original_position = label_position('floating', 'Companion')
        restored_position = label_position('reopened', 'Companion')
        delta = [abs(a-b) for a, b in zip(original_position, restored_position)]
        print('Floating label positions:', original_position, restored_position, 'delta:', delta)
        original_extent = interior_extent('floating', original_position)
        restored_extent = interior_extent('reopened', restored_position)
        size_delta = [abs(a-b) for a, b in zip(original_extent, restored_extent)]
        print('Floating interior extents:', original_extent, restored_extent, 'delta:', size_delta)
        drag(restored_position[0]+20, restored_position[1]+6, 550, 66)
        shot(ui, 'redocked')
        time.sleep(2)
        files = list((home / 'layouts/egui').glob('*.json'))
        state = json.loads(files[0].read_text())
        surfaces = state['trees']['Develop']['surfaces']
        assert not any(isinstance(s, dict) and 'Window' in s for s in surfaces), surfaces
        (out / 'redocked-layout.json').write_text(json.dumps(state, indent=2))
        ui.click(330, 66); shot(ui, 'redocked-editor')
        assert source.read_bytes() == original
    with child([a.binary.resolve(), '--cwd', project, '--no-extensions'], cwd=project, env=env) as again:
        ui = Desktop(d, window(display, again)); time.sleep(3)
        shot(ui, 'redocked-restarted')
        assert source.read_bytes() == original
        state = json.loads(next((home / 'layouts/egui').glob('*.json')).read_text())
        assert not any(isinstance(s, dict) and 'Window' in s for s in state['trees']['Develop']['surfaces'])
    assert max(delta) <= 2, f"Floating panel location did not restore: {original_position} -> {restored_position}"
    assert max(size_delta) <= 2, f"Floating panel dimensions did not restore: {original_extent} -> {restored_extent}"
    print('PASS floating, restart, redocking and unchanged source')
