// Stock Twine reference for the original Novelist Harlowe fixture.
const {chromium} = require('playwright-core');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const {createHash} = require('node:crypto');

const [source, output, twineUrl, thresholdArg = '2', qtHtml] = process.argv.slice(2);
const threshold = Number(thresholdArg);
assert([2, 3].includes(threshold));
assert(['127.0.0.1', 'localhost'].includes(new URL(twineUrl).hostname));
fs.mkdirSync(output);
const target = name => path.resolve(output, name);
const title = 'The Signal at Bracken Pier';

async function play(page) {
  const trace = [];
  const passage = page.locator('tw-passage').last();
  const firstLine = {
    quay: 'The harbour is quiet.',
    lantern: threshold === 2 ? 'The lantern glows by the café.' : 'The lantern shines above the café.',
    empty: 'The lantern hook is empty.',
    open: 'The ferry answers with one short bell.',
    closed: 'The fog takes the pier.'
  };
  const click = label => passage.getByText(label, {exact: true}).click();
  async function visit(action, where, signals, unlock, sign = false) {
    await page.waitForFunction(({line, signals, unlock, sign}) => {
      const passage = Array.from(document.querySelectorAll('tw-passage')).at(-1);
      if (!passage) return false;
      const links = Array.from(passage.querySelectorAll('tw-link'), link => link.textContent);
      const text = passage.innerText.replace(/\s+/g, ' ');
      return text.includes(line) && (signals === null || text.includes('Signals: ' + signals)) &&
        links.includes('Unlock') === unlock && text.includes('The last ferry is called Bracken.') === sign;
    }, {line: firstLine[where], signals, unlock, sign}, {timeout: 5000});
    assert.equal(await page.locator('tw-error').count(), 0, action);
    const links = await passage.locator('tw-link').allTextContents();
    assert.equal(links.includes('Unlock'), unlock, action);
    const prose = (await passage.innerText()).trim().replace(/\s+/g, ' ');
    if (signals !== null) assert(prose.includes('Signals: ' + signals), action);
    assert.equal(prose.includes('The last ferry is called Bracken.'), sign, action);
    trace.push({action, passage: where, signals, links, prose});
  }

  await visit('Start', 'quay', null, false);
  await click('Take the lantern');
  await visit('Take the lantern', 'lantern', 0, false);
  await click('Read the sign');
  await visit('Read the sign', 'lantern', 0, false, true);
  for (let signals = 1; signals <= threshold; signals++) {
    await click('Signal again');
    await visit('Signal again', 'lantern', signals, signals === threshold);
  }
  await click('Save test slot');
  await passage.getByText('Saved.', {exact: false}).first().waitFor();
  await visit('Save test slot', 'lantern', threshold, true);
  await click('Unlock');
  await visit('Unlock', 'open', null, false);
  await click('Undo crossing');
  await visit('Undo crossing', 'lantern', threshold, true);
  await click('Leave');
  await visit('Leave with lantern', 'closed', threshold, false);
  await click('Load test slot');
  await visit('Load test slot', 'lantern', threshold, true);
  await page.reload();
  await visit('Reload session', 'lantern', threshold, true);
  await click('Restart story');
  await visit('Restart', 'quay', null, false);
  await click('Walk past');
  await visit('Walk past', 'empty', 0, false);
  for (let signals = 1; signals <= threshold; signals++) {
    await click('Signal again');
    await visit('Signal again without lantern', 'empty', signals, false);
  }
  await click('Leave');
  await visit('Leave without lantern', 'closed', threshold, false);
  return trace;
}

(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.QT_NOVEL_BROWSER || '/usr/bin/google-chrome',
    chromiumSandbox: true
  });
  try {
    const editor = await browser.newPage({serviceWorkers: 'block'});
    const origin = new URL(twineUrl).origin;
    await editor.context().route('**/*', route => {
      const local = new URL(route.request().url()).origin === origin;
      return local ? route.continue() : route.abort();
    });
    const click = name => editor.getByText(name, {exact: true}).first().click();
    await editor.goto(twineUrl);
    await click('Skip');
    await click('Library');
    await click('Import');
    await editor.locator('input[type=file]').setInputFiles(source);
    await editor.getByText(title, {exact: true}).first().dblclick();
    await click('Build');
    for (const [label, name] of [['Publish to File', 'published.html'], ['Export As Twee', 'returned.twee']]) {
      const download = editor.waitForEvent('download');
      await click(label);
      await (await download).saveAs(target(name));
    }
    const [popup] = await Promise.all([editor.waitForEvent('popup'), click('Play')]);
    const trace = await play(popup);
    const published = await browser.newPage({serviceWorkers: 'block'});
    const url = pathToFileURL(target('published.html')).href;
    await published.route('**/*', route => route.request().url() === url ? route.continue() : route.abort());
    await published.goto(url);
    const metadata = await published.evaluate(() => {
      const story = document.querySelector('tw-storydata');
      const attr = name => story.getAttribute(name);
      const passages = Array.from(story.querySelectorAll('tw-passagedata'));
      const start = passages.find(passage => passage.getAttribute('pid') === attr('startnode'));
      return {
        twine: attr('creator-version'), format: attr('format'), version: attr('format-version'),
        ifid: attr('ifid'), start: start.getAttribute('name'),
        mergeColor: story.querySelector('tw-tag[name="merge"]').getAttribute('color'),
        tags: Object.fromEntries(passages.map(passage => [passage.getAttribute('name'), passage.getAttribute('tags')])),
        position: passages.find(passage => passage.getAttribute('name') === 'Signal Gate').getAttribute('position')
      };
    });
    assert.deepEqual(metadata, {
      twine: '2.12.1', format: 'Harlowe', version: '3.3.9',
      ifid: '148D2DE5-9FDB-4E20-BD30-302443AD9195', start: 'Quay', mergeColor: 'blue',
      tags: {Closed: 'ending', Quay: 'opening', 'Signal Gate': 'merge', Open: 'ending', Initialize: 'startup', 'Load slot': 'footer'},
      position: '300,200'
    });
    assert.deepEqual(await play(published), trace);
    if (qtHtml) {
      const qt = await browser.newPage({serviceWorkers: 'block'});
      const qtUrl = pathToFileURL(path.resolve(qtHtml)).href;
      await qt.route('**/*', route => route.request().url() === qtUrl ? route.continue() : route.abort());
      await qt.goto(qtUrl);
      const story = qt.locator('tw-storydata');
      assert.equal(await story.getAttribute('creator'), 'QT');
      for (const [name, expected] of [['ifid', metadata.ifid], ['format', metadata.format], ['format-version', metadata.version]]) {
        assert.equal(await story.getAttribute(name), expected);
      }
      assert.deepEqual(await play(qt), trace);
    }
    const sha256 = createHash('sha256').update(fs.readFileSync(source)).digest('hex');
    fs.writeFileSync(target('trace.json'), JSON.stringify({metadata, threshold, sha256, trace}, null, 2) + '\n');
    console.log('Twine Play and offline Harlowe HTML agree across', trace.length, 'observations' + (qtHtml ? ', including QT HTML' : ''));
  } finally {
    await browser.close();
  }
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
