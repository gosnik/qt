"""Exercise a divergent transcript on a disposable private Xvfb session."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from qt_xvfb import Desktop, X, XT, child, private_display, window


def run(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        project, home = root / 'project-first', root / 'home'
        project.mkdir()
        home.mkdir()
        session = root / 'history.jsonl'
        rows = [dict(type='session', version=3, id='history-test', timestamp='2026-12-29T00:00:00Z', cwd=str(project))]
        def add(kind, id, parent, **fields):
            rows.append(dict(type=kind, id=id, parentId=parent, timestamp='2026-12-29T00:00:00.000Z', **fields))
        add('message', 'prior', None, message=dict(role='assistant', content=[dict(type='text', text='Prior assistant evidence')], stopReason='stop'))
        add('message', 'origin', 'prior', message=dict(role='user', content='Original fork prompt'))
        add('message', 'sibling', 'origin', message=dict(role='user', content='OFFBRANCH SECRET'))
        add('custom_message', 'hidden', 'origin', customType='fixture', display=False, content='HIDDEN SECRET')
        add('compaction', 'compact', 'hidden', tokensBefore=1000, firstKeptEntryId='origin', summary='Compacted harbour summary')
        parent = 'compact'
        for i in range(85):
            ident = f'row{i}'
            add('message', ident, parent, message=dict(role='user', content=f'History marker {i:03}'))
            parent = ident
        session.write_text(''.join(json.dumps(row)+'\n' for row in rows))
        env = dict(HOME=tmp, PATH=os.environ['PATH'], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND='vulkan', WINIT_X11_SCALE_FACTOR='1')
        def capture(ui, label):
            time.sleep(1)
            path = output / (label + '.png')
            subprocess.run(['import', '-display', display, '-window', hex(ui.win), str(path)], check=True)
            return subprocess.check_output(['tesseract', str(path), 'stdout'], stderr=subprocess.DEVNULL, text=True)
        def locate(label):
            data = subprocess.check_output(['tesseract', str(output/'locator.png'), 'stdout', 'tsv'], stderr=subprocess.DEVNULL, text=True)
            words = list(csv.DictReader(io.StringIO(data), delimiter='\t'))
            wanted = label.lower().split()
            for i in range(len(words)-len(wanted)+1):
                if [w['text'].lower().strip('.,') for w in words[i:i+len(wanted)]] == wanted:
                    w = words[i]; return int(w['left']) + int(w['width'])//2, int(w['top']) + int(w['height'])//2
            raise AssertionError(f'{label} missing; see locator.png')
        def top(ui):
            XT.XTestFakeMotionEvent(d, -1, 1150, 350, 0)
            # The page switch creates a new scroll area. Wait for its first
            # paint before scrolling, and verify the top of the actual page.
            time.sleep(.5)
            for _ in range(4):
                for _ in range(80):
                    XT.XTestFakeButtonEvent(d, 4, 1, 0)
                    XT.XTestFakeButtonEvent(d, 4, 0, 0)
                X.XFlush(d)
                text = capture(ui, 'locator')
                if 'History marker 037' in text or 'original fork prompt' in text.lower():
                    return
            raise AssertionError('History did not reach a page boundary')
        with child([binary, '--cwd', str(project), '--no-extensions', '--session', str(session)], env=env, cwd=root) as app:
            ui = Desktop(d, window(display, app)); X.XResizeWindow(d, ui.win, 1320, 990); X.XFlush(d)
            time.sleep(1); ui.click(1036, 105)
            latest = capture(ui, 'latest-initial')
            assert 'History marker 084' in latest
            assert 'OFFBRANCH SECRET' not in latest and 'HIDDEN SECRET' not in latest
            top(ui); ui.click(*locate('Older')); top(ui)
            older = capture(ui, 'older')
            assert 'OFFBRANCH SECRET' not in older and 'HIDDEN SECRET' not in older
            capture(ui, 'locator'); ui.click(*locate('Newer')); top(ui)
            newer = capture(ui, 'newer'); assert 'History marker 037' in newer
            capture(ui, 'locator'); ui.click(*locate('Older')); top(ui)
            capture(ui, 'locator'); ui.click(1032, 175); assert 'History marker 084' in capture(ui, 'latest-return')
            for page in range(5):
                top(ui)
                shot = capture(ui, 'locator')
                if 'original fork prompt' in shot.lower():
                    break
                ui.click(*locate('Older'))
            else:
                raise AssertionError('Original entry not found')
            x, y = locate('Original fork prompt')
            ui.click(1285, y + 32)
            result = capture(ui, 'fork')
            crop = output / 'composer.png'
            subprocess.run(['convert', str(output/'fork.png'), '-crop', '370x90+935+820', '+repage', str(crop)], check=True)
            composer = subprocess.check_output(['tesseract', str(crop), 'stdout', '--psm', '6'], stderr=subprocess.DEVNULL, text=True)
            assert 'original fork prompt' in composer.lower(), 'Fork draft not visible in composer'
            files = [f for f in root.rglob('*.jsonl') if f != session]
            children = [{'path': str(f.relative_to(root)), 'rows': [json.loads(line) for line in f.read_text().splitlines()]} for f in files]
            (output/'child-sessions.json').write_text(json.dumps(children, indent=2))
            assert len(children) == 1, f'Expected one child session, got {children}'
            child_rows = children[0]['rows']
            assert child_rows[0].get('parentSession') == str(session), child_rows[0]
            assert len(child_rows) == 2 and child_rows[1]['id'] == 'prior', child_rows
            assert child_rows[1]['message']['content'][0]['text'] == 'Prior assistant evidence'
            assert session.read_text() == ''.join(json.dumps(row)+'\n' for row in rows), 'Original history changed'
            print('Verified navigation, hidden/off-branch omission, and original fork draft on sampled pages')

if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('binary')
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    run(str(Path(args.binary).resolve()), args.output.resolve())
