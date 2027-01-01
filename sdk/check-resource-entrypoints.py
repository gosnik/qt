"""Check package resource tabs and toggles on a private Xvfb desktop."""
import argparse
import csv
import io
import json
import os
import re
from pathlib import Path
import subprocess as sp
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='qt-resource-') as tmp, private_display(60) as (display, d):
        root = Path(tmp); home = root / 'agent'; project = root / 'project-first'; pkg = root / 'pkg'
        home.mkdir(); project.mkdir(); (pkg / 'skills' / 'unique-review').mkdir(parents=True); (pkg / 'prompts').mkdir(); (pkg / 'extensions').mkdir(); (pkg / 'themes').mkdir()
        (pkg / 'skills' / 'unique-review' / 'SKILL.md').write_text('---\nname: unique-review\ndescription: Review fixture\n---\nReview.\n')
        (pkg / 'prompts' / 'unique-fix.md').write_text('---\ndescription: Fix fixture\n---\nFix $1\n')
        (pkg / 'extensions' / 'unique-extension.rhai').write_text('fn activate() {}\n')
        tokens = re.findall(r'=> "([^"]+)"', Path('crates/qt-core/src/resources/themes.rs').read_text().split('theme_tokens! {', 1)[1].split('}', 1)[0])
        assert len(tokens) == 51
        (pkg / 'themes' / 'unique-theme.json').write_text(json.dumps({'name':'unique-theme', 'colors':{token:'#8090a0' for token in tokens}}))
        (pkg / 'package.json').write_text(json.dumps({'name': 'fixture', 'pi': {'skills': ['skills'], 'prompts': ['prompts'], 'extensions': ['extensions'], 'themes': ['themes']}}))
        settings = home / 'settings.json'; settings.write_text(json.dumps({'packages': [str(pkg)]}))
        env = dict(HOME=tmp, PATH=os.environ['PATH'], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND='vulkan', PI_OFFLINE='1')
        with child([binary, '--cwd', project, '--offline'], cwd=project, env=env) as app:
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
            from qt_xvfb import X
            X.XResizeWindow(d, ui.win, 1320, 990); X.XFlush(d); time.sleep(1)
            ui.click(1034,105); time.sleep(.5)
            def slash(command):
                ui.click(1100,850); time.sleep(.3)
                ui.key('slash')
                for c in command: ui.key(c); time.sleep(.04)
                shot(command+'-typed')
                ui.key('Return'); time.sleep(3)
                return shot(command)
            labels = {'extensions':'unique-extension', 'skills':'unique-review', 'prompts':'unique-fix', 'themes':'unique-theme'}
            for i, (command, label) in enumerate(labels.items()):
                if i:
                    ui.click(1153,66); time.sleep(.3)
                    ui.click(1036,105); time.sleep(.5)
                    shot('before-'+command)
                rows = slash(command)
                text = ' '.join(r['text'] for r in rows).lower().replace('unique-ix','unique-fix').replace('uniquefix','unique-fix')
                assert label in text, (command, text)
                click(rows, label)
                time.sleep(1)
                off = settings.read_text()
                (out / (command+'-off.json')).write_text(off)
                rows = shot(command+'-off')
                click(rows, label)
                time.sleep(1)
                on = settings.read_text()
                (out / (command+'-on.json')).write_text(on)
                assert off != on, command
                shot(command+'-on')
            ui.click(1153,66); time.sleep(.3)
            ui.click(1036,105); time.sleep(.3)
            slash('reload')
            (out / 'result.json').write_text(json.dumps({'binary_sha256': fingerprint(binary), 'result': 'passed'}, indent=2))

if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__); p.add_argument('binary', type=Path); p.add_argument('output', type=Path)
    a = p.parse_args(); check(a.binary.resolve(strict=True), a.output.resolve())
