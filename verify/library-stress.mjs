// Local, read-only desktop stress test. Logs aggregate measurements only.
import assert from 'node:assert/strict';
import { spawn, execFile } from 'node:child_process';
import { once } from 'node:events';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { promisify } from 'node:util';
import puppeteer from 'puppeteer-core';

if (!process.env.AEROFRAME_BINARY || !process.env.LIB || !process.env.CHROME_PATH) {
  throw new Error('Set AEROFRAME_BINARY, LIB and CHROME_PATH');
}
const library = await fs.realpath(process.env.LIB);
async function inventory() {
  const files = new Map();
  for (const entry of await fs.readdir(library, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const file = path.join(entry.parentPath, entry.name);
    const stat = await fs.stat(file, { bigint: true });
    files.set(path.relative(library, file).split(path.sep).join('/'), `${stat.size}-${stat.mtimeNs}`);
  }
  return files;
}
function summary(values) {
  const ms = [...values].sort((a, b) => a - b);
  const at = (fraction) => +(ms[Math.ceil(ms.length * fraction) - 1] || 0).toFixed(2);
  return { n: ms.length, medianMs: at(.5), p95Ms: at(.95), maxMs: at(1) };
}
const before = await inventory();
const tmp = await fs.mkdtemp(path.join(os.tmpdir(), 'af-readonly-'));
const empty = path.join(tmp, 'empty');
await fs.mkdir(empty);
const server = spawn(process.env.AEROFRAME_BINARY, ['--no-browser', '--shutdown-on-stdin'], {
  env: { ...process.env, PORT: '0', HOST: '127.0.0.1', PHOTOS_DIR: empty, CULLING_PHOTOS_DIR: library,
    READ_ONLY: 'true', AEROFRAME_DATA_DIR: path.join(tmp, 'cfg'), PHOTO_VIEWER_CACHE_DIR: path.join(tmp, 'cache') },
  stdio: ['pipe', 'pipe', 'ignore'],
});
let base, browser, timer;
let startup = '';
server.stdout.on('data', (data) => {
  if (!base) {
    startup += data;
    base = startup.match(/AeroFrame: (http:\/\/127\.0\.0\.1:\d+)/)?.[1];
  }
});
const rss = [];
const failures = [];
try {
  for (let i = 0; i < 300 && !base && server.exitCode === null; i++) await sleep(100);
  assert.ok(base, 'Server startup failed');
  const url = base + '/culling';
  const config = await (await fetch(url + '/api/config')).json();
  assert.ok(config.readOnly && config.photosDir === library);
  if (process.platform !== 'win32') {
    timer = setInterval(async () => {
      try {
        const result = await promisify(execFile)('ps', ['-p', String(server.pid), '-o', 'rss=']);
        if (Number(result.stdout)) rss.push(Math.round(Number(result.stdout) / 1024));
      } catch { /* Process already exited. */ }
    }, 1000);
  }
  const scan = async () => {
    const start = performance.now();
    const response = await fetch(url + '/api/photos?sort=name-asc');
    const photos = await response.json();
    assert.equal(response.headers.get('x-scan-truncated'), '0');
    assert.equal(response.headers.get('x-scan-errors'), '0');
    console.log('scan', photos.length, Math.round(performance.now() - start), 'ms, metadata pending', response.headers.get('x-metadata-pending'));
    return photos.map((p) => [p.folder, p.filename].filter(Boolean).join('/'));
  };
  const all = await scan();
  const listed = new Set(all);
  const raw = [...before.keys()].filter((name) => /\.cr3$/i.test(name));
  assert.ok(raw.length && raw.every((name) => listed.has(name)), 'CR3 scan incomplete');
  const encode = (name) => name.split('/').map(encodeURIComponent).join('/');
  console.log('CR3 count', raw.length);
  async function run(label, names, route, query, concurrency) {
    const start = performance.now();
    const durations = [];
    let cursor = 0, misses = 0;
    await Promise.all(Array.from({ length: concurrency }, async () => {
      while (cursor < names.length) {
        const i = cursor++;
        const name = names[i];
        const t = performance.now();
        try {
          const response = await fetch(url + '/' + route + '/' + encode(name) + query, { signal: AbortSignal.timeout(100000) });
          if (response.status === 204 && query.includes('camera=true')) {
            misses++;
            continue;
          }
          const data = new Uint8Array(await response.arrayBuffer());
          const jpeg = data[0] === 255 && data[1] === 216 && data.at(-2) === 255 && data.at(-1) === 217;
          if (response.status !== 200 || !data.length || ((route !== 'preview' || /\.cr3$/i.test(name)) && !jpeg)) {
            failures.push([label, i, response.status]);
          } else durations.push(performance.now() - t);
        } catch (error) { failures.push([label, i, error.name]); }
        if ((i + 1) % 500 === 0) console.log(label, i + 1, 'rss MiB', rss.at(-1), 'failures', failures.length);
      }
    }));
    console.log(label, JSON.stringify({ ...summary(durations), misses, seconds: +((performance.now() - start) / 1000).toFixed(2), rssMiB: rss.at(-1) }));
  }
  await run('thumb', all, 'thumb', '', 4);
  await run('screen', all, 'preview', '?side=1440', 4);
  const subset = (n) => Array.from({ length: Math.min(n, raw.length) }, (_, i) => raw[Math.floor(i * raw.length / Math.min(n, raw.length))]);
  await run('highDPI', subset(100), 'preview', '?side=2400', 2);
  await run('camera', raw, 'full', '?camera=true', 1);
  await run('sensor', subset(10), 'full', '', 1);
  assert.equal((await scan()).length, all.length);
  console.log('HTTP failures', failures.length, failures.slice(0, 10));

  const folders = Map.groupBy(raw, (name) => path.posix.dirname(name));
  const largest = [...folders.values()].sort((a, b) => b.length - a.length)[0];
  browser = await puppeteer.launch({ executablePath: process.env.CHROME_PATH, headless: true,
    defaultViewport: { width: 1366, height: 850 } });
  const page = await browser.newPage();
  let errors = 0;
  page.on('pageerror', () => errors++);
  await page.evaluateOnNewDocument(() => {
    function measure() {
      const img = document.querySelector('#v-img');
      if (img?.complete && img.naturalWidth && document.querySelector('#loading:not(.show)') &&
          !document.querySelector('#vspin.show')) {
        window.viewerReady = Math.round(performance.now());
      } else requestAnimationFrame(measure);
    }
    requestAnimationFrame(measure);
  });
  await page.goto(url + '/cull/' + encode(largest[0]), { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.viewerReady, { timeout: 90000 });
  const { ready, count, mounted } = await page.evaluate(() => ({
    ready: window.viewerReady, count: Number(document.querySelector('#vfilmstrip').dataset.count),
    mounted: document.querySelectorAll('.v-film-item').length,
  }));
  assert.ok(count >= largest.length && mounted <= 64);
  console.log('viewer ready ms', ready, 'filmstrip', count, 'mounted', mounted);
  const durations = [];
  const move = async (forward) => page.evaluate((forward) => {
    const button = document.querySelector(forward ? '#v-next' : '#v-prev');
    const previous = location.pathname;
    button.click();
    return previous;
  }, forward);
  const forward = await page.evaluate(() => {
    const [position, total] = document.querySelector('#v-counter').textContent.split('/').map(Number);
    return position <= total / 2;
  });
  const steps = Math.min(100, Math.floor((count - 1) / 2));
  assert.ok(steps > 0, 'A burst of at least three photos is required');
  for (let i = 0; i < steps; i++) {
    const t = performance.now();
    const previous = await move(forward);
    await page.waitForFunction((previous) => {
      const img = document.querySelector('#v-img');
      return location.pathname !== previous && img?.complete && img.naturalWidth > 0 && !document.querySelector('#vspin.show');
    }, {}, previous);
    durations.push(performance.now() - t);
  }
  console.log('sequential UI', JSON.stringify(summary(durations)));
  await page.select('#v-zoom-sel', 'actual');
  const returnTo = await page.evaluate(() => location.pathname);
  const rapidStart = performance.now();
  for (let i = 0; i < steps; i++) {
    await move(!forward);
    await sleep(60);
  }
  console.log('rapid requests', steps, 'time ms', Math.round(performance.now() - rapidStart));
  const settle = performance.now();
  await page.waitForFunction(() => document.querySelector('#v-img')?.src.startsWith('blob:') &&
    document.querySelector('#v-img')?.naturalWidth > 2400 && !document.querySelector('#vspin.show'), { timeout: 100000 });
  assert.notEqual(await page.evaluate(() => location.pathname), returnTo);
  console.log('rapid switches, final settle ms', Math.round(performance.now() - settle), 'page errors', errors);
  console.log('server peak sampled RSS MiB', Math.max(...rss), 'last', rss.at(-1));
  assert.equal(errors + failures.length, 0);
} finally {
  clearInterval(timer);
  await browser?.close();
  if (server.exitCode === null) {
    const exit = once(server, 'exit');
    server.stdin.end('shutdown\n');
    const timeout = setTimeout(() => server.kill(), 20000);
    await exit;
    clearTimeout(timeout);
  }
  await fs.rm(tmp, { recursive: true, force: true });
  const after = await inventory();
  const unchanged = before.size === after.size && [...before].every(([name, stamp]) => after.get(name) === stamp);
  console.log('file list, sizes and modification times unchanged', unchanged);
  assert.ok(unchanged);
}
