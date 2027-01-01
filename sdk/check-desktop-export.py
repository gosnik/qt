#!/usr/bin/env python3
"""Check session HTML export from an isolated desktop and loopback conversation."""
import argparse
import csv
from http.server import ThreadingHTTPServer
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import threading
import time
from qt_xvfb import Desktop, X, child, fingerprint, private_display, window

p=argparse.ArgumentParser(description=__doc__); p.add_argument('binary',type=Path); p.add_argument('output',type=Path); a=p.parse_args()
out=a.output.resolve(); out.mkdir(parents=True,exist_ok=True)
spec=importlib.util.spec_from_file_location('fixture',Path(__file__).with_name('check-desktop-input.py')); module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d), ThreadingHTTPServer(('127.0.0.1',0),module.Provider) as server:
    server.turns=[]; server.ready=threading.Event(); server.ready.set();threading.Thread(target=server.serve_forever,daemon=True).start()
    root=Path(tmp); home=root/'agent';project=root/'project-first';home.mkdir();project.mkdir(); (project/'exports').mkdir(); (project/'other').mkdir(); (project/'exports'/'duplicate.jsonl').write_text('fixture'); (project/'other'/'duplicate.jsonl').write_text('other')
    (home/'models.json').write_text(json.dumps({'providers':{'openrouter':{'apiKey':'fixture','baseUrl':f'http://127.0.0.1:{server.server_port}'}}}))
    (home/'settings.json').write_text(json.dumps({'defaultProvider':'openrouter','defaultModel':'test/model','retry':{'enabled':False}}))
    env=dict(HOME=tmp,PATH=os.environ['PATH'],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND='vulkan',PI_OFFLINE='1')
    with child([a.binary.resolve(),'--cwd',project,'--no-extensions','--model','openrouter/test/model'],env=env,cwd=project) as app:
        ui=Desktop(d,window(display,app));X.XResizeWindow(d,ui.win,1320,990);X.XFlush(d);time.sleep(2)
        def shot(name):
            time.sleep(.8); image=out/(name+'.png');sp.run(['import','-display',display,'-window',hex(ui.win),image],check=True);return image
        def type_text(text):
            for c in text:
                ui.key({' ':'space','/':'slash','.':'period','-':'minus','_':'underscore'}.get(c,c));time.sleep(.015)
        def click(label,name):
            image=shot(name);rows=list(csv.DictReader(io.StringIO(sp.check_output(['tesseract',image,'stdout','--psm','11','tsv'],text=True,stderr=sp.DEVNULL)),delimiter='\t'))
            rows=[r for r in rows if r['text'].strip()]; wanted=label.lower().split()
            for i in reversed(range(len(rows)-len(wanted)+1)):
                items=rows[i:i+len(wanted)]
                if [r['text'].lower().strip('.,:') for r in items]==wanted:
                    ui.click((int(items[0]['left'])+int(items[-1]['left'])+int(items[-1]['width']))//2,int(items[0]['top'])+int(items[0]['height'])//2);time.sleep(.5);return
            raise AssertionError(f'Missing {label}: {image}')
        ui.click(1036,105);time.sleep(1);ui.click(1080,860);type_text('synthetic export question');ui.key('Return')
        deadline=time.monotonic()+15
        while not server.turns and time.monotonic()<deadline:time.sleep(.1)
        assert len(server.turns)==1,server.turns
        time.sleep(2);shot('conversation')
        ui.click(1080,860);type_text('/export');ui.key('Return');time.sleep(1);shot('export-dialog')
        dialog_text=sp.check_output(['tesseract',out/'export-dialog.png','stdout','--psm','11'],text=True,stderr=sp.DEVNULL).lower()
        assert 'export session' in dialog_text and 'session.html' in dialog_text, dialog_text
        # Type a relative name, then navigate to a folder; the typed name must remain.
        def edit_filename(value):
            image=shot('before-filename')
            rows=list(csv.DictReader(io.StringIO(sp.check_output(['tesseract',image,'stdout','--psm','11','tsv'],text=True,stderr=sp.DEVNULL)),delimiter='\t'))
            row=next(r for r in rows if r['text'].lower()=='file')
            ui.click(130,int(row['top'])+27);ui.key('a','Control_L');type_text(value)
        edit_filename('invalid.txt'); ui.key('Return')
        invalid=shot('invalid-enter')
        text=sp.check_output(['tesseract',invalid,'stdout','--psm','11'],text=True,stderr=sp.DEVNULL).lower()
        assert 'export session' in text and not (project/'invalid.txt').exists(), text
        edit_filename('custom.html')
        click('exports','choose-folder')
        selected=shot('folder-selected')
        text=sp.check_output(['tesseract',selected,'stdout','--psm','11'],text=True,stderr=sp.DEVNULL).lower()
        assert 'custom.html' in text, text
        sessions=list(home.rglob('*.jsonl'))
        assert sessions, 'No persisted session found'
        before={p:p.read_bytes() for p in sessions}
        edit_filename('custom.html'); ui.key('Return'); time.sleep(2)
        exported=project/'exports'/'custom.html'
        assert exported.is_file(), 'Exported HTML missing'
        html=exported.read_bytes(); (out/'session.html').write_bytes(html)
        assert b'synthetic export question' in html and b'Reading' in html
        assert all(p.read_bytes()==data for p,data in before.items()), 'Export altered session'
        ui.click(1080,860); type_text('/export'); ui.key('Return'); time.sleep(1)
        shot('collision-dialog'); click('exports','collision-folder'); edit_filename('custom.html'); ui.key('Return'); time.sleep(2)
        collision=shot('collision-result')
        notice=sp.check_output(['tesseract',collision,'stdout','--psm','11'],text=True,stderr=sp.DEVNULL).lower()
        assert 'could not create' in notice and 'file exists' in notice, notice
        assert exported.read_bytes()==html, 'Existing HTML overwritten'
        assert all(p.read_bytes()==data for p,data in before.items()), 'Collision altered session'
        assert len(server.turns)==1
        ui.click(1080,860); type_text('/import'); ui.key('Return'); time.sleep(1)
        click('exports','import-start'); shot('import-select'); ui.click(80,148); time.sleep(.5)
        selected=shot('import-selected')
        crop=sp.check_output(['convert',selected,'-crop','300x55+20+165','-resize','300%','png:-'])
        assert 'duplicate.jsonl' in sp.check_output(['tesseract','stdin','stdout','--psm','6'],input=crop,stderr=sp.DEVNULL).decode().lower()
        click('Parent folder','import-parent'); click('other','import-other')
        changed=shot('import-other-folder')
        # A second file with the same name is listed, but the path field is blank.
        rows=list(csv.DictReader(io.StringIO(sp.check_output(['tesseract',changed,'stdout','--psm','11','tsv'],text=True,stderr=sp.DEVNULL)),delimiter='\t'))
        label=next(r for r in rows if r['text'].lower()=='file')
        field_y=int(label['top'])+20
        assert not any(r['text'].lower().startswith('duplicate') and abs(int(r['top'])-field_y)<18 for r in rows), 'Import selection followed folder change'
        browser_script = r"""
const {chromium}=require('playwright-core');
const {pathToFileURL}=require('node:url');
(async()=>{const browser=await chromium.launch({executablePath:'/usr/bin/google-chrome',chromiumSandbox:true});
try {const page=await browser.newPage(); const url=pathToFileURL(process.argv[1]).href; let blocked=[];
await page.route('**/*',route=>{if(route.request().url()===url) return route.continue(); blocked.push(route.request().url()); return route.abort();});
await page.goto(url); const text=await page.locator('body').innerText();
if(!text.includes('synthetic export question') || !text.includes('Reading')) throw Error('Expected turns missing');
if(blocked.length) throw Error('Export attempted external requests: '+JSON.stringify(blocked));
await page.screenshot({path:process.argv[2]}); console.log('PASS offline Chrome rendered both turns with no external requests');
} finally {await browser.close()}})().catch(e=>{console.error(e);process.exit(1)});
"""
        chrome_env=dict(os.environ, NODE_PATH=str(Path('target/twine/node_modules').resolve()))
        sp.run(['node','-e',browser_script,str((out/'session.html').resolve()),str((out/'offline.png').resolve())],env=chrome_env,check=True)
        print(f'PASS dialog export and no-clobber: {fingerprint(a.binary)}')
    server.shutdown()
