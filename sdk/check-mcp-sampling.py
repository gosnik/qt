#!/usr/bin/env python3
"""Exercise default and explicitly disabled MCP sampling in an isolated desktop."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
from qt_xvfb import Desktop, X, child, private_display, window

PROMPT = 'synthetic sampling prompt only'
REPLY = 'synthetic provider reply'

def fixture(log):
    def emit(value):
        print(json.dumps(value), flush=True)
    for line in sys.stdin:
        q = json.loads(line)
        with open(log, 'a') as f: f.write(json.dumps(q) + '\n')
        method = q.get('method')
        if method == 'initialize':
            emit({'jsonrpc':'2.0','id':q['id'],'result':{'protocolVersion':'2025-03-26','capabilities':{'tools':{}},'serverInfo':{'name':'sampling-fixture','version':'1'}}})
        elif method == 'notifications/initialized':
            emit({'jsonrpc':'2.0','id':777,'method':'sampling/createMessage','params':{'messages':[{'role':'user','content':{'type':'text','text':PROMPT}}], 'maxTokens':12}})
        elif method == 'tools/list':
            emit({'jsonrpc':'2.0','id':q['id'],'result':{'tools':[]}})

class Provider(BaseHTTPRequestHandler):
    posts = []
    def log_message(self, *args): pass
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.posts.append({'path':self.path,'body':body})
        self.send_response(200); self.send_header('Content-Type','text/event-stream'); self.end_headers()
        self.wfile.write(('data: ' + json.dumps({'choices':[{'delta':{'content':REPLY}}]}) + '\n\n').encode())
        self.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')

def run(binary, out, disabled):
    with tempfile.TemporaryDirectory() as temp, private_display(60) as (display, d):
        root = Path(temp); home = root/'agent'; project = root/'project-first'; home.mkdir(); project.mkdir()
        log = root/'mcp.jsonl'; log.touch()
        (project/'private.md').write_text('PRIVATE_UNRELATED_SENTINEL')
        provider = ThreadingHTTPServer(('127.0.0.1',0),Provider)
        Provider.posts = []
        threading.Thread(target=provider.serve_forever,daemon=True).start()
        config = {'command':sys.executable, 'args':[str(Path(__file__).resolve()),'--server',str(log)]}
        if disabled: config['sampling'] = {'enabled':False}
        (project/'.mcp.json').write_text(json.dumps({'mcpServers':{'sampling':config}}))
        (home/'models.json').write_text(json.dumps({'providers':{'openrouter':{'apiKey':'fixture','baseUrl':f'http://127.0.0.1:{provider.server_port}'}}}))
        (home/'settings.json').write_text(json.dumps({'defaultProvider':'openrouter','defaultModel':'test/model'}))
        env = dict(HOME=temp, PATH=os.environ['PATH'], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=temp, WGPU_BACKEND='vulkan', PI_OFFLINE='1')
        try:
            with child([binary,'--cwd',project,'--no-extensions','--model','openrouter/test/model'],env=env,cwd=project) as app:
                ui = Desktop(d, window(display,app))
                X.XResizeWindow(d, ui.win, 1320, 990); X.XFlush(d); time.sleep(5)
                ui.click(990,65); time.sleep(.5); ui.click(1035,105); time.sleep(.5)
                ui.click(1080,860); ui.key('a','Control_L')
                for ch in '/mcp': ui.key('slash' if ch == '/' else ch)
                time.sleep(.5); ui.click(966,922); time.sleep(2)
                image = out / ('disabled-panel.png' if disabled else 'default-panel.png')
                subprocess.run(['import','-display',display,'-window',hex(ui.win),image],check=True)
                text = subprocess.check_output(['tesseract',image,'stdout','--psm','11'],text=True,stderr=subprocess.DEVNULL).lower()
                expected = 'model requests off' if disabled else 'model requests on'
                assert expected in ' '.join(text.split()), (expected,text)
                deadline=time.monotonic()+35
                while time.monotonic()<deadline:
                    events=[json.loads(s) for s in log.read_text().splitlines()]
                    response=next((e for e in events if e.get('id')==777 and ('result' in e or 'error' in e)),None)
                    if response: break
                    time.sleep(.2)
                else: raise AssertionError(f'No sampling response; events={events}')
                init=next(e for e in events if e.get('method')=='initialize')
                caps=init['params']['capabilities']
                if disabled:
                    assert 'sampling' not in caps and response['error']['code']==-32601, (caps,response)
                    assert not Provider.posts, Provider.posts
                else:
                    assert 'sampling' in caps and response['result']['content']['text']==REPLY, (caps,response)
                    assert len(Provider.posts)==1, Provider.posts
                    body=Provider.posts[0]['body']
                    assert body['model']=='test/model' and body['max_completion_tokens']==12, body
                    assert body['messages']==[{'role':'user','content':[{'type':'text','text':PROMPT}]}], body
                    assert 'PRIVATE_UNRELATED_SENTINEL' not in json.dumps(body), body
                    assert response['result']['model']=='test/model' and response['result']['stopReason']=='endTurn', response
                (out/('disabled' if disabled else 'default') ).write_text(json.dumps({'events':events,'posts':Provider.posts},indent=2))
        finally: provider.shutdown(); provider.server_close()

if __name__ == '__main__':
    if len(sys.argv)>1 and sys.argv[1]=='--server': fixture(sys.argv[2]); sys.exit(0)
    p=argparse.ArgumentParser(description=__doc__); p.add_argument('binary',type=Path); p.add_argument('output',type=Path); a=p.parse_args()
    a.output.mkdir(parents=True,exist_ok=True)
    for disabled in (False,True): run(a.binary.resolve(),a.output.resolve(),disabled)
    print('PASS: default sampling reaches local provider; explicit disable denies it')
