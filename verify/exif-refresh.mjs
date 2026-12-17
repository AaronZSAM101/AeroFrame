import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { resolve, extname } from 'node:path';
import puppeteer from 'puppeteer-core';

const frontend = resolve('frontend/dist');
let requests = 0;
const photo = { filename: 'cold.jpg', folder: '', size: 1234, mtime: 1, date_sort_key: 0, exif: {}, regs: [] };
const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://localhost').pathname;
  if (path.startsWith('/api/')) {
    res.setHeader('Content-Type', 'application/json');
    if (path === '/api/photos') {
      requests++;
      res.setHeader('x-metadata-pending', requests === 1 ? '1' : '0');
      res.end(JSON.stringify([{ ...photo, exif: requests === 1 ? {} : { model: 'Cold Cache Camera', date_taken: '2026:11:22 12:34:56' } }]));
    } else {
      res.end(JSON.stringify(path === '/api/config' ? { readOnly: true, liveryConfigured: false } : path.includes('spots') ? {} : []));
    }
    return;
  }
  try {
    const file = path.startsWith('/assets/') ? resolve(frontend, '.' + path) : resolve(frontend, 'index.html');
    if (!file.startsWith(frontend + '/')) throw new Error('invalid path');
    res.setHeader('Content-Type', ({ '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html' })[extname(file)] || 'application/octet-stream');
    res.end(await readFile(file));
  } catch { res.writeHead(404).end(); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
let browser;
try {
  browser = await puppeteer.launch({ executablePath: process.env.CHROME_PATH || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: true, args: ['--no-sandbox'] });
  const page = await browser.newPage();
  await page.setViewport({ width: 1440, height: 1000 });
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  await page.waitForSelector('.card .no-exif');
  await page.waitForFunction(() => !document.querySelector('#loading.show'));
  await page.click('.selchk');
  await page.waitForFunction(() => document.querySelector('.card') && !document.querySelector('.card .no-exif'));
  assert.equal(await page.$eval('.selchk', el => el.checked), true);
  await page.click('.thumb');
  await page.keyboard.press('i');
  await page.waitForFunction(() => document.body.textContent.includes('Cold Cache Camera'));
  await new Promise(resolve => setTimeout(resolve, 2500));
  assert.equal(requests, 2, 'polling must stop when metadata is ready');
  console.log('PASS: cold-cache EXIF refreshes automatically, preserves selection, updates viewer and stops polling');
} finally {
  await browser?.close();
  await new Promise(resolve => server.close(resolve));
}
