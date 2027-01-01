"""Check package resource tabs and toggles on a private Xvfb desktop."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='qt-resource-') as tmp, private_display(60) as (display, d):
        root = Path(tmp); home = root / 'agent'; project = root / 'project-first'; pkg = root / 'pkg'
        home.mkdir(); project.mkdir(); (pkg / 'skills' / 'unique-review').mkdir(parents=True); (pkg / 'prompts').mkdir()
        (pkg / 'skills' / 'unique-review' / 'SKILL.md').write_text('---\nname: unique-review\ndescription: Review fixture\n---\nReview.\n')
        (pkg / 'prompts' / 'unique-fix.md').write_text('---\ndescription: Fix fixture\n---\nFix $1\n')
        (pkg / 'package.json').write_text(json.dumps({'name': 'fixture', 'pi': {'skills': ['skills'], 'prompts': ['prompts']}}))
        settings = home / 'settings.json'; settings.write_text(json.dumps({'packages': [str(pkg)]}))
        env = dict(HOME=tmp, PATH=os.environ['PATH'], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND='vulkan', PI_OFFLINE='1')
        with child([binary, '--cwd', project, '--no-extensions'], cwd=project, env=env) as app:
            ui = Desktop(d, window(display, app)); time.sleep(2)
            def shot(name):
                time.sleep(1)
                path = out / (name + '.png')
                sp.run(['import', '-display', display, '-window', hex(ui.win), str(path)], check=True)
                data = sp.check_output(['tesseract', str(path), 'stdout', '--psm', '11', 'tsv'], stderr=sp.DEVNULL, text=True)
                rows = [r for r in csv.DictReader(io.StringIO(data), delimiter='\t') if r['text'].strip()]
                (out / (name + '.txt')).write_text(' '.join(r['text'] for r in rows))
                return rows
            def click(rows, text):
                found = [r for r in rows if r['text'].lower().strip('.,:…').replace('unique-ix', 'unique-fix').replace('uniquefix', 'unique-fix') == text.lower()]
                assert found, (text, ' '.join(r['text'] for r in rows))
                r = found[0]; ui.click(int(r['left']) + int(r['width']) // 2, int(r['top']) + int(r['height']) // 2)
            ui.key('k', 'Control_L'); time.sleep(.5)
            for c in 'skills': ui.key(c); time.sleep(.05)
            shot('palette'); ui.key('Return'); time.sleep(.5); ui.key('Return')
            rows = shot('skills'); assert 'unique-review' in ' '.join(r['text'] for r in rows).lower()
            click(rows, 'Prompts'); rows = shot('prompts')
            text = ' '.join(r['text'] for r in rows).lower().replace('unique-ix', 'unique-fix'); assert 'unique-fix' in text and 'unique-review' not in text, text
            click(rows, 'unique-fix'); rows = shot('prompt-off')
            off = json.loads(settings.read_text()); (out / 'settings-off.json').write_text(json.dumps(off, indent=2))
            click(rows, 'unique-fix'); rows = shot('prompt-on')
            on = json.loads(settings.read_text()); (out / 'settings-on.json').write_text(json.dumps(on, indent=2))
            click(rows, 'Skills'); rows = shot('skills-after')
            assert 'unique-review' in ' '.join(r['text'] for r in rows).lower()
            assert off != on, (off, on)
            (out / 'result.json').write_text(json.dumps({'binary_sha256': fingerprint(binary), 'result': 'passed'}, indent=2))

if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__); p.add_argument('binary', type=Path); p.add_argument('output', type=Path)
    a = p.parse_args(); check(a.binary.resolve(strict=True), a.output.resolve())
