// Run the original Glass Observatory story with stock Twine and optionally a QT publication.
const {chromium} = require('playwright-core');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {pathToFileURL} = require('node:url');

const [source, output, twineUrl, qtHtml] = process.argv.slice(2);
const origin = new URL(twineUrl).origin;
assert(['127.0.0.1', 'localhost'].includes(new URL(twineUrl).hostname));
fs.mkdirSync(output);
const target = filename => path.resolve(output, filename);
const title = 'The Glass Observatory';

async function play(page, debug) {
  const passage = page.locator('tw-passage').last();
  const checkText = line => passage.getByText(line, {exact: false}).first().waitFor();
  const click = label => passage.getByText(label, {exact: true}).click();
  const trace = [];

  async function record(action) {
    assert.deepEqual(await page.locator('tw-error').allTextContents(), [], action);
    const prose = (await passage.innerText()).trim().replace(/\s+/g, ' ');
    const links = await passage.locator('tw-link').allTextContents();
    trace.push({action, prose, links});
  }

  await checkText('The caretaker waits beside a brass door.');
  assert.equal(await page.locator('tw-debugger').count(), debug ? 1 : 0);
  await checkText('Observatory log');
  await checkText('End of observatory log.');
  const appearance = await page.evaluate(() => ({
    script: document.documentElement.dataset.observatoryScript,
    color: getComputedStyle(document.querySelector('tw-story')).color
  }));
  assert.deepEqual(appearance, {script: 'loaded', color: 'rgb(193, 211, 229)'});
  await record('Entry');

  await click('Review the log');
  await checkText('Night report locked.');
  await checkText('The logbook smells of dust and oranges.');
  await checkText('Doubled reading: 14');
  await checkText('Prism accounted for.');
  await checkText('The telescope bell rings.');
  assert.equal(await passage.getByText('Follow the night report', {exact: true}).count(), 0);
  await passage.getByText('Wind rising from the west.', {exact: true}).waitFor({state: 'hidden'});
  await record('Review without clearance');
  await click('Read the margin');
  await checkText('Wind rising from the west.');
  await record('Reveal named hook');

  await click('Return to the door');
  await passage.getByRole('checkbox', {name: 'Record clearance'}).check();
  await passage.getByRole('textbox').fill('Selene');
  await passage.getByRole('combobox').selectOption({label: 'Night shift'});
  await click('Review the log');
  await passage.getByText('Follow the night report', {exact: true}).waitFor();
  await checkText('The telescope bell rings.');
  await record('Review with clearance');
  await click('Follow the night report');
  await checkText('The night report records a green comet.');
  await record('Open storylet');
  await click('Go to the assigned station');
  await checkText('The comet clears the rim of the dome.');
  const image = passage.getByRole('img', {name: 'Calibration mark'});
  await image.evaluate(element => element.decode());
  await record('Follow computed destination');
  return trace;
}

async function playFile(browser, file) {
  const page = await browser.newPage({serviceWorkers: 'block'});
  try {
    const url = pathToFileURL(path.resolve(file)).href;
    await page.route('**/*', route => route.request().url() === url ? route.continue() : route.abort());
    await page.goto(url);
    const story = page.locator('tw-storydata');
    assert.equal(await story.getAttribute('format'), 'Harlowe');
    assert.equal(await story.getAttribute('format-version'), '3.3.9');
    assert.equal(await story.getAttribute('ifid'), 'A569A79D-43A6-4E44-BC9C-FCEE8E93E872');
    return await play(page, false);
  } finally {
    await page.close();
  }
}

(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.QT_NOVEL_BROWSER || '/usr/bin/google-chrome',
    chromiumSandbox: true
  });
  try {
    const editor = await browser.newPage({serviceWorkers: 'block'});
    editor.setDefaultTimeout(8000);
    await editor.context().route('**/*', route => (
      new URL(route.request().url()).origin === origin ? route.continue() : route.abort()
    ));
    const click = name => editor.getByText(name, {exact: true}).first().click();
    await editor.goto(twineUrl);
    await click('Skip');
    await click('Library');
    await click('Import');
    await editor.locator('input[type=file]').setInputFiles(source);
    await editor.getByText(title, {exact: true}).first().dblclick();
    await click('Build');
    for (const [label, filename] of [['Publish to File', 'published.html'], ['Export As Twee', 'returned.twee']]) {
      const pending = editor.waitForEvent('download');
      await click(label);
      await (await pending).saveAs(target(filename));
    }
    const [playPage] = await Promise.all([editor.waitForEvent('popup'), click('Play')]);
    playPage.setDefaultTimeout(8000);
    const trace = await play(playPage, false);
    await playPage.close();
    const [testPage] = await Promise.all([editor.waitForEvent('popup'), click('Test')]);
    testPage.setDefaultTimeout(8000);
    assert.deepEqual(await play(testPage, true), trace);
    assert.deepEqual(await playFile(browser, target('published.html')), trace);
    if (qtHtml) assert.deepEqual(await playFile(browser, qtHtml), trace);
    fs.writeFileSync(target('trace.json'), JSON.stringify({trace}, null, 2) + '\n');
    console.log('Glass Observatory matches across', trace.length, 'observations in stock Play, Test and offline HTML' + (qtHtml ? ', including QT HTML' : ''));
  } finally {
    await browser.close();
  }
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
