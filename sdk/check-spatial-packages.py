#!/usr/bin/env python3
"""Isolated mixed package dock and revoke probe."""
import argparse, json, os, runpy, subprocess as sp, time
from pathlib import Path
p = argparse.ArgumentParser(description=__doc__)
p.add_argument('binary', type=Path); p.add_argument('output', type=Path); p.add_argument('cli', type=Path)
a=p.parse_args(); a.output.mkdir(parents=True, exist_ok=True)
e=runpy.run_path(str(Path(__file__).with_name('measure-editor.py')))
scope=e['desktop'].__wrapped__.__globals__; fixture=scope['fixture']; pins={}
def prepare(root, port, source):
    home=fixture(root, port, source); project=root/'project-first'
    (project/'article.md').write_text('# Draft\n\nA quiet crossing.\n')
    env=dict(HOME=str(root),QT_CODING_AGENT_DIR=str(home),PATH=os.environ['PATH'])
    def wb(*args): return sp.check_output([a.cli.resolve(),'workbench',*args],cwd=project,env=env,text=True).strip()
    for name,grants in [('development',['graph.calls.read','layout.compose']),('robotics',['simulation.ui']),('research',['reference.ui']),('timeline',['activity.ui'])]:
        pin=wb('pack',Path('examples/workbenches').resolve()/name,root/(name+'.wspkg'))
        pins[name]=pin; wb('install',root/(name+'.wspkg'),pin); wb('enable',pin); wb('activate',pin,*grants)
    return home
scope['fixture']=prepare
with e['desktop'](a.binary.resolve(),60) as (ui,display,server,root):
    def shot(name):
        time.sleep(1); path=a.output/(name+'.png')
        sp.run(['import','-display',display,'-window',hex(ui.win),path],check=True)
        return sp.check_output(['tesseract',path,'stdout','--psm','11'],stderr=sp.DEVNULL,text=True).lower()
    e['palette'](ui,'article'); e['palette'](ui,'combined'); shot('combined')
    ui.click(1260,24); shot('layout-menu')
    ui.click(1260,24)
    ui.click(1010,506)
    time.sleep(1)
    shot('simulation-playing')
    ui.click(180,300); ui.key('End'); ui.key('x')
    shot('draft')
    env=dict(HOME=str(root),QT_CODING_AGENT_DIR=str(root/'qt'),PATH=os.environ['PATH'])
    project=root/'project-first'
    sp.check_call([a.cli.resolve(),'workbench','revoke','example.robotics.workbench'],cwd=project,env=env)
    ui.click(32,24); shot('qt-menu')
    ui.click(80,237); shot('package-dialog')
    ui.click(921,225); e['palette'](ui,'develop'); ui.click(32,24); shot('develop-menu')
    ui.click(32,24); e['palette'](ui,'software'); ui.click(32,24); shot('software-menu')
    ui.click(90,220); shot('workspace-packages')
    ui.click(580,794); time.sleep(1); ui.click(921,225)
    e['palette'](ui,'combined'); shot('revoked')
    sp.check_call([a.cli.resolve(),'workbench','activate',pins['robotics'],'simulation.ui'],cwd=project,env=env)
    e['palette'](ui,'software'); ui.click(32,24); ui.click(90,220); shot('restore-dialog')
    ui.click(580,794); time.sleep(1); ui.click(921,225)
    e['palette'](ui,'combined')
    restored=shot('restored')
    print('RESTORED OCR:', restored)
    assert 'shoulder' in restored and 'elbow' in restored, 'simulation surface not restored'
    assert 'quiet crossing.x' in restored, 'edited document not retained'
