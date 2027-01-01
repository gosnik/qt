"""Exercise persisted graph context on a disposable Legacy Coast copy under Xvfb."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, cli, out, source):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='qt-graph-context-') as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        project = root / 'project-first'
        shutil.copytree(source, project)
        home = root / 'agent'
        home.mkdir()
        env = dict(HOME=tmp, PATH=os.environ['PATH'], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND='vulkan', PI_OFFLINE='1')
        def workbench(*args):
            return sp.check_output([cli, 'workbench', *map(str, args)], cwd=project, env=env, text=True).strip()
        package = Path('examples/workbenches/novelist').resolve()
        pin = workbench('pack', package, root / 'novelist.wspkg')
        workbench('install', root / 'novelist.wspkg', pin)
        workbench('enable', pin)
        workbench('activate', pin, 'graph.story.read', 'layout.compose', 'manuscript.ui')
        def run():
            return child([binary, '--cwd', project, '--no-extensions'], cwd=project, env=env)
        def shot(ui, name):
            time.sleep(1)
            path = out / (name + '.png')
            sp.run(['import', '-display', display, '-window', hex(ui.win), str(path)], check=True)
            text = sp.check_output(['tesseract', str(path), 'stdout', '--psm', '11', 'tsv'], stderr=sp.DEVNULL, text=True)
            rows = [r for r in csv.DictReader(io.StringIO(text), delimiter='\t') if r['text'].strip()]
            (out / (name + '.txt')).write_text(' '.join(r['text'] for r in rows))
            return rows
        def click(ui, rows, label, left=0, right=10000):
            matches = [r for r in rows if r['text'].lower().strip('.,:…/') == label.lower() and left <= int(r['left']) <= right and int(r['top']) >= 50]
            assert matches, (label, ' '.join(r['text'] for r in rows))
            r = matches[0]
            ui.click(int(r['left']) + int(r['width']) // 2, int(r['top']) + int(r['height']) // 2)
        def palette(ui, label):
            ui.key('k', 'Control_L'); time.sleep(.4)
            for c in label.lower():
                ui.key(c); time.sleep(.04)
            rows = shot(ui, 'palette-' + label.lower())
            click(ui, rows, label, 250, 1050)
        with run() as app:
            ui = Desktop(d, window(display, app)); time.sleep(2)
            palette(ui, 'Explore')
            rows = shot(ui, 'explore')
            click(ui, rows, 'Ada')
            rows = shot(ui, 'ada')
            click(ui, rows, 'Pin')
            rows = shot(ui, 'pinned-ada')
            click(ui, rows, 'Kit', 700, 1000)
            rows = shot(ui, 'pinned-after-kit')
            text = ' '.join(r['text'] for r in rows).lower()
            assert 'ada' in text and 'trusts' in text, text
        with run() as app:
            ui = Desktop(d, window(display, app)); time.sleep(2)
            rows = shot(ui, 'restored-pin')
            text = ' '.join(r['text'] for r in rows).lower()
            assert 'ada' in text and 'trusts' in text, text
            click(ui, rows, 'Unpin')
            rows = shot(ui, 'unpinned')
            assert any(r['text'].lower().strip('.,:…/') == 'kit' and int(r['left']) >= 1040 and int(r['top']) < 205 for r in rows), 'Companion did not follow Kit'
            click(ui, rows, 'Return', 0, 280)
            shot(ui, 'opened-scene')
            palette(ui, 'Plan')
            rows = shot(ui, 'plan')
            click(ui, rows, 'Return', 280, 470)
            rows = shot(ui, 'plan-return')
            def has(rows, word, left, right, top, bottom):
                return any(r['text'].lower().strip('.,:…/') == word.lower()
                           and left <= int(r['left']) <= right
                           and top <= int(r['top']) <= bottom for r in rows)
            assert has(rows, 'Return', 1040, 1320, 120, 300), 'Return missing from Companion'
            click(ui, rows, 'Pin', 1040, 1320)
            rows = shot(ui, 'plan-pinned-return')
            click(ui, rows, 'Opening', 470, 680)
            rows = shot(ui, 'plan-pinned-opening')
            assert has(rows, 'Return', 1040, 1320, 120, 300), 'Pinned Return lost'
            assert has(rows, 'Return', 220, 500, 0, 45), 'Editor left Return after selection'
            click(ui, rows, 'Unpin', 1040, 1320)
            rows = shot(ui, 'plan-unpinned-opening')
            assert has(rows, 'Opening', 1040, 1320, 120, 300), 'Companion did not follow Opening'
            assert has(rows, 'Return', 220, 500, 0, 45), 'Editor left Return on unpin'
            click(ui, rows, 'Opening', 470, 680)
            click(ui, rows, 'Opening', 470, 680)
            rows = shot(ui, 'plan-opened-opening')
            assert has(rows, 'Opening', 220, 500, 0, 45), 'Double-click did not open Opening'
            for preset in ('Timeline', 'Review'):
                palette(ui, preset)
                shot(ui, preset.lower())
        (out / 'result.json').write_text(json.dumps({'binary_sha256': fingerprint(binary), 'fixture': str(source), 'result': 'passed'}, indent=2))

if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('binary', type=Path); p.add_argument('cli', type=Path); p.add_argument('output', type=Path)
    p.add_argument('--source', type=Path, default=Path('target/spatial/legacy-coast'))
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.cli.resolve(strict=True), a.output.resolve(), a.source.resolve(strict=True))
