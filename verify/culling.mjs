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
async function start(readOnly = false) {
  const process = spawn(binary, ['--no-browser'], {
    env: { ...globalThis.process.env, PHOTOS_DIR: path.join(scratch, 'photos'), AEROFRAME_DATA_DIR: path.join(scratch, readOnly ? 'ro' : 'rw'), PHOTO_VIEWER_CACHE_DIR: path.join(scratch, 'cache'), PORT: '0', READ_ONLY: String(readOnly), RUST_LOG: 'photo_viewer=info' },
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
  const api = (route, data) => fetch(`${base}${route}`, data ? { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-AeroFrame-Token': config.desktopToken }, body: JSON.stringify(data) } : undefined);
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
    const file = path.join(scratch, 'photos', name); await fs.mkdir(path.dirname(file), { recursive: true }); await fs.writeFile(file, Buffer.from(png, 'base64'));
  }
  let samples = [];
  if (process.env.RAW_SAMPLES_DIR) {
    samples = JSON.parse(await fs.readFile(path.join(process.env.RAW_SAMPLES_DIR, 'manifest.json'), 'utf8'));
    await fs.mkdir(path.join(scratch, 'photos/RAW'), { recursive: true });
    for (const sample of samples) await fs.copyFile(path.join(process.env.RAW_SAMPLES_DIR, sample.file), path.join(scratch, 'photos/RAW', sample.file));
  }
  const app = await start();
  const photos = async () => (await app.api('/api/photos?sort=name-asc')).json();
  const tag = async (name) => (await photos()).find((p) => `${p.folder}/${p.filename}` === name);
  await page.goto(`${app.base}/?view=folder&q=a.png`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.card[data-sp="Burst A/a.png"]');
  await page.waitForSelector('#loading:not(.show)');
  await page.click('.card[data-sp="Burst A/a.png"] .card-name');
  await page.waitForSelector('#viewer.show #v-cull-btn');
  assert.match(new URL(page.url()).pathname, /^\/view\//);
  report('gallery card opens independent photo page');
  await page.click('#v-cull-btn');
  await page.waitForSelector('#viewer.cull #vfilmstrip');
  assert.equal(await page.$$eval('.v-film-item', (nodes) => nodes.length), 3);
  assert.equal(await page.$('#v-rename-btn'), null);
  report('culling uses the complete current folder and hides management tools');
  await page.keyboard.press('5'); await page.keyboard.press('q');
  await wait(async () => { const photo = await tag('Burst A/a.png'); return photo.rating === 5 && photo.keep; }, 'rating persisted');
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#vcull-keep.active');
  assert.equal(await page.$$eval('.v-star.active', (nodes) => nodes.length), 5);
  report('rating and keep survive page reload');
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => document.querySelector('#v-name')?.textContent?.includes('b.png'));
  await page.keyboard.press('1'); await page.keyboard.press('4'); await page.keyboard.press('2');
  await wait(async () => (await tag('Burst A/b.png')).rating === 2, 'ordered rating writes');
  report('rapid rating writes preserve the final value');
  await page.$eval('#vcull-cleanup', (button) => button.click());
  await page.waitForSelector('.ant-modal-confirm');
  assert.equal((await (await app.api('/api/stage/list')).json()).length, 0);
  await page.$eval('.ant-modal-confirm .ant-btn-primary', (button) => button.click());
  await wait(async () => (await (await app.api('/api/stage/list')).json()).length === 2, 'unkept staged');
  assert.equal((await photos()).filter((p) => p.folder === 'Burst A').length, 3);
  report('cleanup requires confirmation and stages only unkept photos');
  await app.api('/api/stage/clear', {});
  await page.goto(`${app.base}/cull/Burst%20A/a.png?view=folder&cull=keep`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#viewer.cull');
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => location.pathname === '/');
  assert.equal(new URL(page.url()).searchParams.get('cull'), 'keep');
  await wait(async () => await page.$$eval('.card', (nodes) => nodes.length) === 1, 'gallery keep filter');
  report('return to gallery restores the keep filter');
  await page.goto(`${app.base}/view/Burst%20A/a.png`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#v-cull-btn'); await page.waitForSelector('#loading:not(.show)'); await page.click('#v-cull-btn');
  await page.waitForSelector('#viewer.cull'); await page.goBack();
  await page.waitForFunction(() => location.pathname.startsWith('/view/'));
  await page.goForward(); await page.waitForFunction(() => location.pathname.startsWith('/cull/'));
  report('browser back and forward restore photo and culling pages');
  const ro = await start(true);
  await page.goto(`${ro.base}/cull/Burst%20A/a.png`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#vcull-keep:disabled');
  assert.equal((await ro.api('/api/cull', { src: 'Burst A/a.png', rating: 1 })).status, 403);
  report('readonly culling disables controls and rejects writes');
  await page.goto(`${app.base}/cull/Fallback/bad.CR3`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#v-zoom-sel');
  await page.select('#v-zoom-sel', 'actual');
  await page.waitForSelector('#v-raw-status.raw-error', { timeout: 100000 });
  assert.match(await page.$eval('#v-img', (image) => image.src), /\/preview\//);
  report('failed RAW decoding retains the preview and offers retry');
  if (samples.length && process.platform !== 'win32') {
    const sample = samples[0];
    const cancellationFile = `cancelled.${sample.file.split('.').pop()}`;
    await fs.copyFile(path.join(process.env.RAW_SAMPLES_DIR, sample.file), path.join(scratch, 'photos/RAW', cancellationFile));
    const workers = async () => (await promisify(execFile)('ps', ['-Ao', 'args='])).stdout.split('\n').filter((line) => line.includes('--decode-raw-worker') && line.includes(cancellationFile));
    const id = crypto.randomUUID();
    const controller = new AbortController();
    const request = fetch(`${app.base}/full/RAW/${cancellationFile}?request_id=${id}`, { signal: controller.signal }).then((r) => r.arrayBuffer()).catch(() => null);
    await wait(async () => (await workers()).length > 0, 'RAW worker started');
    controller.abort(); await request;
    assert.equal((await app.api('/api/raw/cancel', { id })).status, 200);
    await wait(async () => (await workers()).length === 0, 'disconnected RAW worker exits', 10000);
    report('cancelling a full-resolution request terminates its worker');
  }
  for (const sample of samples) {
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
    const sample = samples.find((s) => s.id === 2415) || samples[0];
    await page.goto(`${app.base}/cull/RAW/${encodeURIComponent(sample.file)}`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#v-zoom-sel'); await page.select('#v-zoom-sel', 'actual');
    await page.waitForFunction(() => document.querySelector('#v-raw-status')?.textContent === '全尺寸 RAW', { timeout: 100000 });
    await page.waitForFunction(() => document.querySelector('#v-img')?.naturalWidth > 2400);
    report('100% viewer switches from embedded preview to full-resolution RAW');
  }
  assert.equal((await app.api('/full/Burst%20A/a.png')).status, 415);
  assert.equal((await app.api('/full/missing.CR3')).status, 404);
  assert.equal((await app.api('/full/.photo_viewer/cull_tags.json')).status, 400);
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
