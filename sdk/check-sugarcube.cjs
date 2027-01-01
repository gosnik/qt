// Local compatibility fixture only. Use the verified Twine web distribution
// and Lantern Gate test sources, never an untrusted story or a personal profile.
const {chromium} = require('playwright-core');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const {createHash} = require('node:crypto');

const [source, out, thresholdArg, mode] = process.argv.slice(2);
assert([undefined, '--init', '--qt-init', '--inventory', '--qt-inventory', '--count', '--qt-count', '--packed', '--qt-packed', '--replace', '--qt-replace', '--reset', '--qt-reset', '--qt-includes', '--includes', '--qt-html', '--qt-theme'].includes(mode));
const replace = mode === '--replace' || mode === '--qt-replace';
const reset = mode === '--reset' || mode === '--qt-reset';
const packed = replace || reset || mode === '--packed' || mode === '--qt-packed';
const count = mode === '--count' || mode === '--qt-count' || packed;
const inventory = mode === '--inventory' || mode === '--qt-inventory' || count;
const threshold = Number(thresholdArg);
assert([2, 3].includes(threshold));
fs.mkdirSync(out);
const target = name => path.resolve(out, name);
const title = 'The Lantern Gate';

async function play(page) {
  const trace = [];
  async function visit(action, passage, key, coins) {
    await page.waitForFunction(([passage, coins]) =>
      window.SugarCube?.State.passage === passage &&
      SugarCube.State.variables.coins === coins &&
      document.querySelector('.passage')?.dataset.passage === passage,
      [passage, coins], {timeout: 5000});
    const state = await page.evaluate(() => {
      const node = document.querySelector('.passage');
      const links = Array.from(node.querySelectorAll('a'), el => el.innerText.trim());
      const copy = node.cloneNode(true);
      copy.querySelectorAll('a').forEach(el => el.remove());
      copy.querySelectorAll('br').forEach(el => el.replaceWith('\n'));
      return {
        passage: SugarCube.State.passage, ...SugarCube.State.variables,
        prose: copy.textContent.trim().replace(/\s+/g, ' '),
        choices: links, ending: links.length === 0
      };
    });
    const choices = passage === 'Quay' ? ['Search the wreck', 'Walk past'] :
      passage === 'Gate' ? [...(key && coins >= threshold ? ['Unlock'] : []), 'Circle the harbour', 'Leave'] : [];
    assert.deepEqual(state.choices, choices, action);
    if (inventory) assert.deepEqual(state.bag, replace && passage === 'Open' ? ['token', 'Map_7'] : reset && passage === 'Open' ? [] : [...(packed ? ['rope', 'Compass_2'] : []), ...(key ? ['key'] : [])], action);
    else assert.equal(state.key, key, action);
    assert.equal(state.passage, passage);
    assert.equal(state.coins, coins);
    if (passage === 'Gate') {
      assert(state.prose.includes(key ? 'brass key' : 'scrap of rope'));
      assert(state.prose.includes('Coins: ' + coins));
    }
    if (count && (passage === 'Gate' || passage === 'Open')) {
      assert(state.prose.includes('Bag count: ' + state.bag.length), action);
    }
    trace.push({action, ...state});
  }
  const go = async (action, ...expected) => {
    await page.locator('.passage').getByText(action,{exact:true}).click();
    await visit(action, ...expected);
  };
  await visit('Start', 'Quay', false, 0);
  assert.equal(await page.evaluate(() => SugarCube.version.toString()), '2.37.3+10338');
  await go('Search the wreck', 'Gate', true, 1);
  for (let i=2; i<=threshold; i++) await go('Circle the harbour', 'Gate', true, i);
  await page.evaluate(() => SugarCube.Save.browser.slot.save(0));
  await go('Unlock', 'Open', false, threshold);
  await page.locator('#history-backward').click();
  await visit('Back', 'Gate', true, threshold);
  await go('Leave', 'Closed', true, threshold);
  await page.evaluate(async () => {
    await SugarCube.Save.browser.slot.load(0);
    SugarCube.Engine.show();
  });
  await visit('Resume', 'Gate', true, threshold);
  for (const action of ['Back', 'Resume']) {
    const {action: _, ...state} = trace.find(t => t.action === action);
    const {action: __, ...saved} = trace[threshold];
    assert.deepEqual(state, saved);
  }
  await Promise.all([page.waitForEvent('load'),page.evaluate(() => SugarCube.Engine.restart())]);
  await visit('Restart','Quay',false,0);
  await go('Walk past','Gate',false,0);
  for (let i=1; i<=threshold; i++) await go('Circle the harbour','Gate',false,i);
  await go('Leave','Closed',false,threshold);
  return trace;
}

(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.QT_NOVEL_BROWSER || '/usr/bin/google-chrome', chromiumSandbox: true
  });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(8000);
    if (mode === '--qt-replace' || mode === '--qt-reset' || mode === '--qt-init' || mode === '--qt-inventory' || mode === '--qt-count' || mode === '--qt-packed' || mode === '--qt-includes' || mode === '--qt-html' || mode === '--qt-theme') {
      const expected = JSON.parse(fs.readFileSync(path.join(__dirname,
        '../crates/qt-novel/tests/fixtures/sugarcube-' + (mode === '--qt-init' ? 'init' : replace ? 'replace' : reset ? 'reset' : packed ? 'packed' : count ? 'count' : inventory ? 'inventory' : mode === '--qt-includes' ? 'branches' : threshold === 2 ? 'original' : 'edited') + '.json'), 'utf8'));
      const url = pathToFileURL(path.resolve(source)).href;
      await page.route('**/*', route => route.request().url() === url ? route.continue() : route.abort());
      await page.goto(url);
      const attr = key => page.locator('tw-storydata').getAttribute(key);
      assert.equal(await attr('creator'), 'QT');
      assert.equal(await attr('ifid'), 'FCC145A7-F132-4D4D-B10E-8876CC2CD3F0');
      if (mode === '--qt-theme') {
        await page.waitForSelector('.passage');
        const theme = await page.evaluate(async () => {
          const style = getComputedStyle(document.querySelector('.passage'));
          const url = style.backgroundImage.match(/^url\("(data:image\/png;base64,[^"]+)"\)$/);
          if (!url) throw new Error('Expected an embedded PNG background');
          const image = new Image();
          image.src = url[1];
          await image.decode();
          return [style.color, style.backgroundSize, style.backgroundRepeat, image.width, image.height];
        });
        assert.deepEqual(theme, ['rgb(238, 204, 136)', 'cover', 'no-repeat', 640, 320]);
        await page.screenshot({path: target('theme.png')});
      }
      const trace = await play(page);
      assert.deepEqual(trace, expected.trace);
      fs.writeFileSync(target('trace.json'), JSON.stringify({threshold, trace}, null, 2)+'\n');
      console.log('QT HTML matches stock Twine across', trace.length, 'visits');
      return;
    }
    const click = name => page.getByText(name, {exact:true}).first().click();
    await page.goto('http://127.0.0.1:18779/');
    await click('Skip');
    await click('Library');
    await click('Import');
    await page.locator('input[type=file]').setInputFiles(source);
    await page.getByText(title,{exact:true}).first().dblclick();
    await click('Build');
    await page.screenshot({path:target('map.png')});
    for (const [label,file] of [['Publish to File','published.html'],['Export As Twee','returned.twee']]) {
      const download = page.waitForEvent('download');
      await click(label);
      await (await download).saveAs(target(file));
    }
    const html = fs.readFileSync(target('published.html'),'utf8');
    const story = html.match(/<tw-storydata [^>]*>/)[0];
    for (const attr of ['creator-version="2.12.1"', 'format="SugarCube"', 'format-version="2.37.3"',
      'ifid="FCC145A7-F132-4D4D-B10E-8876CC2CD3F0"', 'zoom="0.8"']) assert(story.includes(attr),attr);
    const [popup] = await Promise.all([page.waitForEvent('popup'), click('Play')]);
    const trace = await play(popup);
    const published = await browser.newPage();
    await published.goto(pathToFileURL(target('published.html')).href);
    const map = await published.evaluate(() => {
      const story = document.querySelector('tw-storydata');
      const nodes = Array.from(story.querySelectorAll('tw-passagedata'));
      return {
        start: nodes.find(n => n.getAttribute('pid') === story.getAttribute('startnode')).getAttribute('name'),
        merge: story.querySelector('tw-tag[name="merge"]').getAttribute('color'),
        passages: Object.fromEntries(nodes.map(n => [n.getAttribute('name'),
          ['tags', 'position', 'size'].map(key => n.getAttribute(key))]))
      };
    });
    assert.deepEqual(map, {
      start:'Quay', merge:'blue', passages: {
        StoryInit:['','0,0','100,100'], Closed:['ending','500,300','100,100'],
        Quay:['opening','100,200','100,100'], Gate:['merge','300,200','100,100'],
        Open:['ending','500,100','100,100'],
        ...(mode === '--init' ? { Keys:['init','100,400','100,100'] } : {}),
        ...(mode === '--includes' ? {
          'Gate detail':['','300,400','100,100'], 'Gate choices':['','300,600','100,100']
        } : {})
      }
    });
    assert.deepEqual(await play(published),trace);
    const report = {
      twine:'2.12.1', sugarcube:'2.37.3+10338', threshold,
      sha256:createHash('sha256').update(fs.readFileSync(source)).digest('hex'),trace
    };
    fs.writeFileSync(target('trace.json'), JSON.stringify(report,null,2)+'\n');
    console.log('Twine Play and published HTML agree across',trace.length,'visits');
  } finally { await browser.close(); }
})();
