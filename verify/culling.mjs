// Isolated local regression suite; all writes stay in a temporary synthetic library.
import assert from 'node:assert/strict';
import { promisify } from 'node:util';
import { execFile, spawn } from 'node:child_process';
import { once } from 'node:events';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import puppeteer from 'puppeteer-core';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const binary = path.resolve(process.env.AEROFRAME_BINARY || path.join(root, 'backend/target/debug/photo-viewer'));
const scratch = await fs.mkdtemp(path.join(os.tmpdir(), 'aeroframe-culling-'));
const processes = [];
let browser;
let page;
let passed = 0;
const report = (name) => { console.log(`PASS ${name}`); passed++; };
const wait = async (check, label, timeout = 15000) => {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error(`Timed out: ${label}`);
};
async function start(readOnly = false, options = {}) {
  const environment = { ...globalThis.process.env, PHOTOS_DIR: path.join(scratch, 'photos'), AEROFRAME_DATA_DIR: path.join(scratch, readOnly ? 'ro' : 'rw'), PHOTO_VIEWER_CACHE_DIR: path.join(scratch, 'cache'), PORT: '0', READ_ONLY: String(readOnly), RUST_LOG: 'photo_viewer=info' };
  if (options.noTools) {
    environment.PATH = path.join(scratch, 'no-tools');
    environment.PHOTO_VIEWER_CACHE_DIR = path.join(scratch, 'no-tools-cache');
  }
  if (options.savedCulling) delete environment.CULLING_PHOTOS_DIR;
  else environment.CULLING_PHOTOS_DIR = path.join(scratch, 'culling-photos');
  const process = spawn(binary, ['--no-browser'], {
    env: environment,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  processes.push(process);
  let log = '';
  process.stdout.on('data', (chunk) => { log += chunk; });
  process.stderr.on('data', (chunk) => { log += chunk; });
  await wait(() => {
    if (process.exitCode !== null) throw new Error(log);
    return /AeroFrame: (http:\/\/127\.0\.0\.1:\d+)/.test(log);
  }, 'server startup');
  const base = log.match(/AeroFrame: (http:\/\/127\.0\.0\.1:\d+)/)[1];
  const config = await (await fetch(`${base}/api/config`)).json();
  assert.equal(config.standalone, true, 'build with --features standalone');
  const api = (route, data, workspace = 'culling') => fetch(`${base}/${workspace}${route}`, data ? { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-AeroFrame-Token': config.desktopToken }, body: JSON.stringify(data) } : undefined);
  return { base, api, process };
}
function jpegDimensions(bytes) {
  assert.equal(bytes.readUInt16BE(0), 0xffd8);
  for (let i = 2; i + 8 < bytes.length;) {
    assert.equal(bytes[i++], 255);
    while (bytes[i] === 255) i++;
    const marker = bytes[i++];
    const length = bytes.readUInt16BE(i);
    if ([0xc0, 0xc1, 0xc2].includes(marker)) return [bytes.readUInt16BE(i + 5), bytes.readUInt16BE(i + 3)];
    i += length;
  }
  throw new Error('JPEG dimensions missing');
}
try {
  browser = await puppeteer.launch({ executablePath: process.env.CHROME_PATH || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: true, args: ['--no-sandbox'], defaultViewport: { width: 1500, height: 1000 } });
  page = await browser.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  const png = await page.evaluate(() => {
    const canvas = document.createElement('canvas'); canvas.width = 128; canvas.height = 96;
    const ctx = canvas.getContext('2d'); ctx.fillStyle = '#639ad1'; ctx.fillRect(0, 0, 128, 96);
    ctx.fillStyle = '#ed9c39'; ctx.fillRect(20, 20, 64, 48);
    return canvas.toDataURL().split(',')[1];
  });
  for (const name of ['Burst A/a.png', 'Burst A/b.png', 'Burst A/c.png', 'Burst B/d.png', 'Fallback/bad.CR3']) {
    const file = path.join(scratch, 'culling-photos', name); await fs.mkdir(path.dirname(file), { recursive: true }); await fs.writeFile(file, Buffer.from(png, 'base64'));
  }
  let samples = [];
  if (process.env.RAW_SAMPLES_DIR) {
    samples = JSON.parse(await fs.readFile(path.join(process.env.RAW_SAMPLES_DIR, 'manifest.json'), 'utf8'));
    await fs.mkdir(path.join(scratch, 'culling-photos/RAW'), { recursive: true });
    for (const sample of samples) await fs.copyFile(path.join(process.env.RAW_SAMPLES_DIR, sample.file), path.join(scratch, 'culling-photos/RAW', sample.file));
  }
  await fs.mkdir(path.join(scratch, 'photos/Finished'), { recursive: true });
  await fs.writeFile(path.join(scratch, 'photos/Finished/final.png'), Buffer.from(png, 'base64'));
  const app = await start();
  const cullBase = `${app.base}/culling`;
  const finishedBase = `${app.base}/finished`;
  await page.goto(`${finishedBase}/`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.card[data-sp="Finished/final.png"]');
  await page.waitForSelector('#loading:not(.show)');
  await page.click('.card .card-name');
  await page.waitForSelector('#viewer.show #v-rename-btn');
  assert.match(new URL(page.url()).pathname, /^\/finished\/view\//);
  assert.equal(await page.$('#vfilmstrip'), null);
  report('finished mode preserves the photo viewer and original tools');
  await page.keyboard.press('Backspace');
  await page.waitForSelector('#v-delete-btn.staged');
  await page.keyboard.press('Backspace');
  await page.waitForSelector('#v-delete-btn:not(.staged)');
  assert.equal((await (await app.api('/api/stage/list', null, 'finished')).json()).length, 0);
  report('Backspace toggles pending deletion in the finished viewer');
  await Promise.all([
    page.waitForNavigation({ waitUntil: 'domcontentloaded' }),
    page.$eval('.workspace-switch', (switcher) => [...switcher.querySelectorAll('.ant-segmented-item')].find((item) => item.textContent === '筛图模式').click()),
  ]);
  await page.waitForSelector('.card[data-sp="Burst A/a.png"]');
  assert.ok(new URL(page.url()).pathname.startsWith('/culling/'));
  const finishedPage = await browser.newPage();
  finishedPage.on('pageerror', (error) => errors.push(error.message));
  await finishedPage.goto(`${finishedBase}/`, { waitUntil: 'domcontentloaded' });
  await finishedPage.waitForSelector('.card[data-sp="Finished/final.png"]');
  assert.equal((await (await app.api('/api/photos', null, 'finished')).json()).length, 1);
  assert.equal((await app.api('/api/stage', { kind: 'delete', src: 'Finished/final.png' }, 'finished')).status, 201);
  assert.equal((await (await app.api('/api/stage/list')).json()).length, 0);
  report('top-left switch opens an independent library and pending queue');
  await page.bringToFront();
  const photos = async () => (await app.api('/api/photos?sort=name-asc')).json();
  const tag = async (name) => (await photos()).find((p) => `${p.folder}/${p.filename}` === name);
  await page.goto(`${cullBase}/?view=folder&q=a.png`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.card[data-sp="Burst A/a.png"]');
  await page.waitForSelector('#loading:not(.show)');
  await page.click('.card[data-sp="Burst A/a.png"] .card-name');
  await page.waitForSelector('#viewer.cull');
  assert.match(new URL(page.url()).pathname, /^\/culling\/cull\//);
  report('culling mode opens the folder workflow directly from a card');
  await page.waitForSelector('#viewer.cull #vfilmstrip');
  assert.equal(await page.$$eval('.v-film-item', (nodes) => nodes.length), 3);
  assert.ok(await page.$('#v-rename-btn'));
  assert.ok(await page.$('#v-equalize'));
  report('culling uses the complete folder and reuses the original viewing tools');
  await page.click('#v-delete-btn');
  await page.waitForSelector('.v-film-item.active.pending-delete .v-film-delete');
  await page.click('#v-next');
  await page.waitForSelector('.v-film-item:not(.active).pending-delete');
  await page.click('#v-prev');
  await page.waitForSelector('.v-film-item.active.pending-delete');
  await page.click('#v-delete-btn');
  await page.waitForSelector('.v-film-delete', { hidden: true });
  report('filmstrip shows and clears pending deletion across navigation');
  assert.equal(await page.$('#vcull-keep, #vcull-cleanup'), null);
  const grip = await page.$eval('#vfilm-resize', el => {
    const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2];
  });
  const filmHeight = () => page.$eval('.v-film-item', el => el.offsetHeight);
  assert.equal(await filmHeight(), 84);
  await page.mouse.move(...grip);
  await page.mouse.down();
  await page.mouse.move(grip[0], grip[1] - 35, {steps: 6});
  await page.mouse.up();
  await page.waitForFunction(() => document.querySelector('.v-film-item').offsetHeight === 119);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#vfilm-resize');
  assert.equal(await filmHeight(), 119);
  await page.click('#vfilm-resize', { clickCount: 2 });
  await page.waitForFunction(() => document.querySelector('.v-film-item').offsetHeight === 84);
  report('filmstrip height adjusts, persists and resets');
  const cursor = () => page.$eval('#v-img', el => getComputedStyle(el).cursor);
  const zoom = () => page.$eval('#v-zoom-sel', el => el.value);
  await page.waitForFunction(() => document.querySelector('#v-img').naturalWidth > 0);
  assert.equal(await cursor(), 'zoom-in');
  await page.click('#v-img');
  assert.equal(await zoom(), 'actual');
  assert.equal(await cursor(), 'zoom-out');
  await page.click('#v-img');
  assert.equal(await zoom(), 'fit');
  report('single click toggles the magnifier and fits the image again');
  const originalUrl = page.url();
  await page.keyboard.down('Backspace');
  await page.waitForSelector('.v-film-item:not(.active).pending-delete .v-film-delete');
  await page.waitForFunction(() => document.querySelector('.v-film-item.active').title === 'b.png');
  await page.keyboard.down('Backspace');
  await page.keyboard.up('Backspace');
  await page.evaluate(() => {
    const field = document.createElement('input');
    field.id = 'backspace-test';
    field.value = 'abc';
    document.body.append(field);
    field.focus();
    field.setSelectionRange(3, 3);
  });
  await page.keyboard.press('Backspace');
  assert.equal(await page.$eval('#backspace-test', field => {
    field.remove();
    return field.value;
  }), 'ab');
  assert.equal((await (await app.api('/api/stage/list')).json()).length, 1);
  await page.click('#v-prev');
  await page.waitForSelector('.v-film-item.active.pending-delete');
  await page.keyboard.press('Backspace');
  await page.waitForSelector('.v-film-delete', { hidden: true });
  assert.equal(page.url(), originalUrl);
  assert.equal((await (await app.api('/api/stage/list')).json()).length, 0);
  report('Backspace marks and unmarks the active thumbnail, ignoring key repeats and text edits');
  await page.keyboard.press('5');
  await wait(async () => { const photo = await tag('Burst A/a.png'); return photo.rating === 5; }, 'rating persisted');
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.v-star.active');
  assert.equal(await page.$$eval('.v-star.active', (nodes) => nodes.length), 5);
  report('rating survives page reload');
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => document.querySelector('#v-name')?.textContent?.includes('b.png'));
  await page.keyboard.press('1'); await page.keyboard.press('4'); await page.keyboard.press('2');
  await wait(async () => (await tag('Burst A/b.png')).rating === 2, 'ordered rating writes');
  report('rapid rating writes preserve the final value');
  await page.goto(`${cullBase}/cull/Burst%20A/a.png?view=folder&cull=stars5`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#viewer.cull');
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => location.pathname === '/culling/');
  assert.equal(new URL(page.url()).searchParams.get('cull'), 'stars5');
  await wait(async () => await page.$$eval('.card', (nodes) => nodes.length) === 1, 'gallery rating filter');
  report('return to gallery restores the rating filter');
  await page.goto(`${cullBase}/cull/Burst%20A/b.png?sort=name-asc`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#v-delete-btn');
  await page.keyboard.press('Backspace');
  await page.waitForFunction(() => document.querySelector('.v-film-item.active')?.title === 'c.png');
  await page.keyboard.press('Backspace');
  await page.waitForSelector('.v-film-item.active.pending-delete');
  assert.equal(await page.$eval('.v-film-item.active', el => el.title), 'c.png');
  const queue = async () => (await app.api('/api/stage/list')).json();
  assert.deepEqual((await queue()).map(op => op.src), ['Burst A/b.png', 'Burst A/c.png']);
  await page.click('#vcull-staged');
  await page.waitForSelector('.staged-item');
  assert.equal((await app.api('/api/stage/apply', {})).status, 200);
  const folder = path.join(scratch, 'culling-photos/Burst A');
  assert.deepEqual(await fs.readdir(folder), ['a.png']);
  assert.deepEqual(await fs.readFile(path.join(folder, 'a.png')), Buffer.from(png, 'base64'));
  report('only explicitly marked photos move to trash, stopping at the last image');
  await page.goto(`${cullBase}/?view=folder`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#loading:not(.show)');
  await page.click('.toolbar-more');
  await page.waitForSelector('.ant-dropdown-menu-item');
  await page.evaluate(() => [...document.querySelectorAll('.ant-dropdown-menu-item')].find(el => el.textContent.includes('回收站')).click());
  await page.waitForSelector('.trash-item input');
  await page.$eval('.trash-item input', el => el.click());
  await page.waitForFunction(() => document.querySelector('#trash-all')?.indeterminate);
  await page.click('#trash-all');
  assert.equal(await page.$$eval('.trash-item input:checked', els => els.length), 2);
  await page.click('#trash-restore');
  await page.waitForFunction(() => document.querySelectorAll('.trash-item input:disabled').length === 2 && !document.querySelector('#trash-restore.ant-btn-loading'));
  assert.deepEqual((await queue()).map(op => op.dst).sort(), ['Burst A/b.png', 'Burst A/c.png']);
  await fs.writeFile(path.join(folder, 'b.png'), 'existing');
  assert.equal((await app.api('/api/stage/apply', {})).status, 409);
  assert.equal(await fs.readFile(path.join(folder, 'b.png'), 'utf8'), 'existing');
  assert.equal((await queue()).length, 2);
  await fs.unlink(path.join(folder, 'b.png'));
  await page.evaluate(() => [...document.querySelectorAll('.ant-modal-footer button')].find(el => el.textContent.includes('查看分批')).click());
  await page.waitForSelector('.staged-item');
  await page.$eval('.staged-list', el => el.closest('.ant-modal').querySelector('.ant-modal-footer button:last-child').click());
  await wait(async () => (await fs.readdir(folder)).length === 3, 'batch restored');
  for (const name of ['a.png', 'b.png', 'c.png']) {
    assert.deepEqual(await fs.readFile(path.join(folder, name)), Buffer.from(png, 'base64'));
  }
  report('trash multi-select and select-all restore original paths and protect existing files');
  await page.goto(`${cullBase}/?view=folder`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.card[data-sp="Burst A/a.png"]');
  await page.waitForSelector('#loading:not(.show)');
  await page.click('.card[data-sp="Burst A/a.png"] .card-name');
  await page.waitForSelector('#viewer.cull'); await page.goBack();
  await page.waitForFunction(() => location.pathname === '/culling/');
  await page.goForward(); await page.waitForFunction(() => location.pathname.startsWith('/culling/cull/'));
  report('browser back and forward restore the culling gallery and viewer');
  const ro = await start(true, { noTools: true });
  await page.goto(`${ro.base}/culling/cull/Burst%20A/a.png`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.v-star:disabled');
  assert.equal((await ro.api('/api/cull', { src: 'Burst A/a.png', rating: 1 })).status, 403);
  assert.equal((await ro.api('/api/admin/workspace', { workspace: 'finished' })).status, 403);
  report('readonly culling disables controls and rejects writes');
  const r6 = samples.find(sample => sample.id === 4662);
  if (r6) {
    const read = async () => (await (await ro.api('/api/photos')).json()).find(p => p.filename === r6.file);
    await wait(async () => (await read())?.metadata_pending === false, 'camera metadata loaded');
    const { exif, date_sort_key } = await read();
    assert.deepEqual([exif.model, date_sort_key, exif.iso, exif.f_number, exif.exposure_time, exif.focal_length],
      ['Canon EOS R6', 20210512121633, '100', 'f/25.0', '1/4s', '200.0 mm']);
    report('CR3 camera, date and exposure are available without external tools');
  }
  if (samples.length) {
    await wait(async () => {
      const response = await ro.api('/api/photos');
      return Number(response.headers.get('x-metadata-pending')) === 0;
    }, 'public RAW metadata');
    const photos = await (await ro.api('/api/photos')).json();
    for (const sample of samples) {
      const e = photos.find(p => p.filename === sample.file).exif;
      assert.ok(e.model && e.date_taken && e.iso && e.f_number && e.exposure_time && e.focal_length, sample.file);
      assert.ok(e.image_width > 1000 && e.image_height > 1000, sample.file);
    }
    report('public RAW metadata and dimensions load without ExifTool');
  }
  await page.goto(`${cullBase}/cull/Fallback/bad.CR3`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#v-zoom-sel');
  await page.select('#v-zoom-sel', 'actual');
  await page.waitForSelector('#v-raw-status.raw-error', { timeout: 100000 });
  assert.match(await page.$eval('#v-img', (image) => image.src), /\/preview\//);
  report('failed RAW decoding retains the preview and offers retry');
  if (samples.length && process.platform !== 'win32') {
    const sample = samples[0];
    const cancellationFile = `cancelled.${sample.file.split('.').pop()}`;
    await fs.copyFile(path.join(process.env.RAW_SAMPLES_DIR, sample.file), path.join(scratch, 'culling-photos/RAW', cancellationFile));
    const workers = async () => (await promisify(execFile)('ps', ['-Ao', 'args='])).stdout.split('\n').filter((line) => line.includes('--decode-raw-worker') && line.includes(cancellationFile));
    const id = crypto.randomUUID();
    const controller = new AbortController();
    const request = fetch(`${cullBase}/full/RAW/${cancellationFile}?request_id=${id}`, { signal: controller.signal }).then((r) => r.arrayBuffer()).catch(() => null);
    await wait(async () => (await workers()).length > 0, 'RAW worker started');
    controller.abort(); await request;
    assert.equal((await app.api('/api/raw/cancel', { id })).status, 200);
    await wait(async () => (await workers()).length === 0, 'disconnected RAW worker exits', 10000);
    report('cancelling a full-resolution request terminates its worker');
  }
  for (const sample of samples) {
    const file = encodeURIComponent(sample.file);
    for (const route of ['thumb', 'preview']) {
      const result = await app.api(`/${route}/RAW/${file}`);
      assert.equal(result.status, 200, sample.file);
      const size = jpegDimensions(Buffer.from(await result.arrayBuffer()));
      assert.ok(Math.max(...size) <= (route === 'thumb' ? 400 : 2400));
      if (route === 'preview' && [1479, 1480].includes(sample.id)) {
        assert.equal(Math.max(...size), 2400, 'prefer the larger embedded Pentax image');
      }
      if (route === 'preview' && sample.id === 4662) {
        const small = await app.api(`/preview/RAW/${file}?side=1440`);
        assert.equal(jpegDimensions(Buffer.from(await small.arrayBuffer()))[0], 1620);
        const large = await app.api(`/preview/RAW/${file}?side=2400`);
        assert.equal(jpegDimensions(Buffer.from(await large.arrayBuffer()))[0], 2400);
      }
    }
    const camera = await app.api(`/full/RAW/${file}?camera=true`);
    if ([2415, 2418, 2783, 2348, 1084].includes(sample.id)) assert.equal(camera.status, 204, sample.file);
    if ([771, 4659, 4662, 898, 1479, 1480].includes(sample.id)) assert.equal(camera.status, 200, sample.file);
    if (camera.status === 200) {
      assert.deepEqual(jpegDimensions(Buffer.from(await camera.arrayBuffer())), sample.dimensions);
    }
    const response = await app.api(`/full/RAW/${encodeURIComponent(sample.file)}`);
    assert.equal(response.status, 200);
    const bytes = Buffer.from(await response.arrayBuffer());
    const dimensions = jpegDimensions(bytes);
    if (sample.dimensions) assert.deepEqual(dimensions, sample.dimensions);
    assert.ok(Math.max(...dimensions) > 2400, `${sample.file}: ${dimensions}`);
    const repeated = Buffer.from(await (await app.api(`/full/RAW/${encodeURIComponent(sample.file)}`)).arrayBuffer());
    assert.deepEqual(repeated, bytes);
    report(`full-size ${sample.file}: ${dimensions.join('×')}, cached result stable`);
  }
  if (samples.length) {
    const large = samples.find((s) => s.id === 4662);
    if (large) {
      await page.setViewport({ width: 1280, height: 800, deviceScaleFactor: 2 });
      await page.goto(`${cullBase}/cull/RAW/${encodeURIComponent(large.file)}`, { waitUntil: 'domcontentloaded' });
      await page.waitForSelector('#v-zoom-sel');
      await page.select('#v-zoom-sel', 'fit');
      await page.waitForFunction(() => document.querySelector('#v-img')?.naturalWidth === 1620);
      await page.waitForFunction(() => document.querySelector('#v-img')?.naturalWidth === 2400);
      const pt = await page.$eval('#v-img', img => {
        const r = img.getBoundingClientRect();
        return [r.x + 0.67 * r.width, r.y + 0.42 * r.height];
      });
      await page.mouse.click(...pt);
      await page.waitForFunction(() => document.querySelector('#v-img').naturalWidth === 5472);
      const point = await page.$eval('#vstage', el => [(el.scrollLeft + el.clientWidth / 2) / 5472, (el.scrollTop + el.clientHeight / 2) / 3648]);
      assert.ok(Math.abs(point[0] - 0.67) < 0.01 && Math.abs(point[1] - 0.42) < 0.01, JSON.stringify(point));
      await page.mouse.move(...pt); await page.mouse.down();
      await page.mouse.move(pt[0] - 80, pt[1] + 20, { steps: 6 }); await page.mouse.up();
      assert.equal(await zoom(), 'actual');
      await page.mouse.click(...pt);
      assert.equal(await zoom(), 'fit');
      report('RAW magnifier centers the clicked point and drag does not toggle zoom');
      await page.setViewport({ width: 1500, height: 1000, deviceScaleFactor: 1 });
      report('high-DPI viewing shows a fast preview before upgrading the image');
    }
    const sample = samples.find((s) => s.id === 2415) || samples[0];
    const streamedName = `viewer-stream.${sample.file.split('.').pop()}`;
    await fs.copyFile(path.join(process.env.RAW_SAMPLES_DIR, sample.file), path.join(scratch, 'culling-photos/RAW', streamedName));
    await page.goto(`${cullBase}/cull/RAW/${encodeURIComponent(streamedName)}`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#loading:not(.show)');
    await page.waitForSelector('#v-zoom-sel'); await page.select('#v-zoom-sel', 'actual');
    await page.waitForFunction(() => document.querySelector('#v-raw-status')?.textContent === '全尺寸 RAW', { timeout: 100000 });
    await page.waitForFunction(() => document.querySelector('#v-img')?.naturalWidth > 2400);
    report('100% viewer switches from embedded preview to an uncached full-resolution RAW stream');
    const withCamera = samples.find((s) => s.id === 898);
    if (withCamera) {
      await page.goto(`${cullBase}/cull/RAW/${encodeURIComponent(withCamera.file)}`, { waitUntil: 'domcontentloaded' });
      await page.waitForSelector('#loading:not(.show)');
      await page.waitForSelector('#v-zoom-sel');
      await page.select('#v-zoom-sel', 'actual');
      const waitSource = (label) => page.waitForFunction((text) =>
        document.querySelector('#v-raw-status')?.textContent === text && document.querySelector('#v-img')?.naturalWidth === 6016,
        { timeout: 30000 }, label);
      await waitSource('相机 JPEG → RAW');
      const focus = () => page.$eval('#vstage', (stage) => {
        const content = stage.querySelector('#v-content');
        return [(stage.scrollLeft + stage.clientWidth / 2) / content.offsetWidth,
          (stage.scrollTop + stage.clientHeight / 2) / content.offsetHeight];
      });
      const frame = () => page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
      await frame();
      await page.$eval('#vstage', (stage) => { stage.scrollLeft = 900; stage.scrollTop = 700; });
      await frame();
      const anchor = await focus();
      const checkFocus = async () => {
        await frame();
        const pos = await focus();
        assert.ok(pos.every((n, i) => Math.abs(n - anchor[i]) < 0.002), `expected ${anchor}, found ${pos}`);
      };
      const cameraUrl = await page.$eval('#v-img', (img) => img.src);
      await page.click('#v-raw-status');
      await waitSource('RAW → JPEG');
      await checkFocus();
      assert.notEqual(await page.$eval('#v-img', (img) => img.src), cameraUrl);
      await page.click('#v-raw-status');
      await waitSource('相机 JPEG → RAW');
      await checkFocus();
      const requests = [];
      const track = (request) => {
        const url = new URL(request.url());
        if (url.pathname.startsWith('/culling/full/')) requests.push(url);
      };
      page.on('request', track);
      await page.select('#v-zoom-sel', 'actual');
      const next = await page.$eval('.v-film-item.active', (node) =>
        Array.from(node.parentElement.querySelectorAll('.v-film-item')).find((item) => item !== node && item.getAttribute('aria-label').includes('4662-'))?.getAttribute('aria-label'));
      assert.ok(next);
      await page.$eval('.v-film-item[aria-label*="4662-"]', (node) => node.click());
      await page.waitForFunction(() => document.querySelector('#v-img')?.naturalWidth === 5472);
      await checkFocus();
      await new Promise((resolve) => setTimeout(resolve, 1000));
      page.off('request', track);
      assert.ok(requests.every((url) => url.searchParams.get('camera') === 'true'), 'prefetch must never develop a neighboring RAW');
      report('burst navigation preserves the relative focus and prefetches camera JPEGs only');
      report('camera JPEG and sensor RAW can be switched in both directions');
    }
    if (process.platform !== 'win32') {
      const source = sample;
      const name = `mode-switch.${source.file.split('.').pop()}`;
      await fs.copyFile(path.join(process.env.RAW_SAMPLES_DIR, source.file), path.join(scratch, 'culling-photos/RAW', name));
      const workers = async () => (await promisify(execFile)('ps', ['-Ao', 'args='])).stdout.split('\n').filter((line) => line.includes('--decode-raw-worker') && line.includes(name));
      await page.goto(`${cullBase}/cull/RAW/${name}`, { waitUntil: 'domcontentloaded' });
      await page.waitForSelector('#loading:not(.show)');
      await page.waitForSelector('#v-zoom-sel'); await page.select('#v-zoom-sel', 'actual');
      await wait(async () => (await workers()).length > 0, 'RAW worker before mode switch');
      await Promise.all([
        page.waitForNavigation({ waitUntil: 'domcontentloaded' }),
        page.$eval('.workspace-switch', (switcher) => [...switcher.querySelectorAll('.ant-segmented-item')].find((item) => item.textContent === '成片模式').click()),
      ]);
      await wait(async () => (await workers()).length === 0, 'workspace switch cancels RAW worker', 10000);
      report('switching workspaces cancels the active RAW worker');
    }

  }
  assert.equal((await app.api('/full/Burst%20A/a.png')).status, 415);
  assert.equal((await app.api('/full/missing.CR3')).status, 404);
  assert.equal((await app.api('/full/.photo_viewer/cull_tags.json')).status, 400);
  const other = path.join(scratch, 'new-culling');
  await fs.mkdir(other); await fs.writeFile(path.join(other, 'new.png'), Buffer.from(png, 'base64'));
  await page.goto(`${cullBase}/?view=folder`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.card'); await page.waitForSelector('#loading:not(.show)');
  await fs.mkdir(path.join(root, 'verify/out'), { recursive: true });
  await page.screenshot({ path: path.join(root, 'verify/out/culling-modes-desktop.png') });
  await page.setViewport({ width: 390, height: 844 });
  await page.screenshot({ path: path.join(root, 'verify/out/culling-modes-mobile.png') });
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await page.setViewport({ width: 1500, height: 1000 });
  await page.$eval('button[title="设置筛图目录"]', (button) => button.click());
  await page.waitForSelector('.ant-modal input');
  await page.waitForFunction((old) => document.querySelector('.ant-modal input')?.value === old, {}, path.join(scratch, 'culling-photos'));
  await page.$eval('.ant-modal input', (input) => input.select()); await page.keyboard.type(other);
  await page.$eval('.ant-modal .ant-btn-primary', (button) => button.click());
  await page.waitForSelector('.card[data-sp="new.png"]');
  report('directory dialog configures the active workspace and the mobile header fits');
  assert.deepEqual((await photos()).map((p) => p.filename), ['new.png']);
  assert.equal((await (await app.api('/api/stage/list', null, 'finished')).json()).length, 1);
  assert.equal((await app.api('/api/admin/set_photos_dir', { path: other }, 'finished')).status, 409);
  await finishedPage.bringToFront();
  await finishedPage.reload({ waitUntil: 'domcontentloaded' });
  await finishedPage.waitForSelector('.card[data-sp="Finished/final.png"]');
  assert.ok(new URL(finishedPage.url()).pathname.startsWith('/finished/'));
  await app.api('/api/stage/clear', {}, 'finished');
  assert.equal((await app.api('/api/admin/set_photos_dir', { path: path.join(scratch, 'photos') }, 'finished')).status, 200);
  assert.equal(JSON.parse(await fs.readFile(path.join(scratch, 'rw/library.json'), 'utf8')), path.join(scratch, 'photos'));
  assert.equal(JSON.parse(await fs.readFile(path.join(scratch, 'rw/culling-library.json'), 'utf8')), other);
  const restarted = await start(false, { savedCulling: true });
  assert.equal((await (await restarted.api('/api/config')).json()).photosDir, other);
  report('workspace directories persist separately and another window remains unchanged');
  assert.deepEqual(errors, []);
  report('full-size path validation and no frontend runtime errors');
  console.log(`${passed} passed`);
} catch (error) {
  console.error('FAIL', error.stack || error);
  if (page && !page.isClosed()) {
    console.error('Page:', page.url(), await page.evaluate(() => document.body.innerText.slice(0, 2200)));
    await fs.mkdir(path.join(root, 'verify/out'), { recursive: true });
    await page.screenshot({ path: path.join(root, 'verify/out/culling-failure.png') });
  }
  process.exitCode = 1;
} finally {
  if (browser) await browser.close();
  for (const child of processes) {
    if (child.exitCode === null) { child.kill('SIGTERM'); await Promise.race([once(child, 'exit'), new Promise((resolve) => setTimeout(resolve, 10000))]); }
    if (child.exitCode === null) child.kill('SIGKILL');
  }
  await fs.rm(scratch, { recursive: true, force: true });
}
