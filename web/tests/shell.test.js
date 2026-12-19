import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { chooseBackend, isolationAction, isolationHeaders, presentMode, presenter } from '../boot.js';

test('isolation headers are the COOP/COEP pair plus CORP', () => {
  assert.deepEqual(isolationHeaders(), {
    'Cross-Origin-Opener-Policy': 'same-origin',
    'Cross-Origin-Embedder-Policy': 'require-corp',
    'Cross-Origin-Resource-Policy': 'same-origin',
  });
});

test('the service worker applies those headers', () => {
  const source = readFileSync(new URL('../sw.js', import.meta.url), 'utf8');
  assert.match(source, /isolationHeaders/);
  assert.match(source, /withIsolation/);
});

test('isolation reloads once, then boots', () => {
  const blocked = { isolated: false, hasServiceWorker: true, alreadyReloaded: false };
  assert.equal(isolationAction(blocked), 'reload');
  assert.equal(isolationAction({ ...blocked, alreadyReloaded: true }), 'boot');
  assert.equal(isolationAction({ ...blocked, isolated: true }), 'boot');
  assert.equal(isolationAction({ ...blocked, hasServiceWorker: false }), 'boot');
});

test('present mode and where the canvas goes', () => {
  assert.equal(presentMode(''), 'worker');
  assert.equal(presentMode('?present=readback'), 'readback');
  assert.equal(presentMode('?present=direct'), 'direct');
  assert.equal(presentMode('?present=worker'), 'worker');
  assert.equal(presenter({ mode: 'readback', canTransfer: true }), 'readback');
  assert.equal(presenter({ mode: 'worker', canTransfer: true }), 'worker');
  assert.equal(presenter({ mode: 'worker', canTransfer: false }), 'direct');
  assert.equal(presenter({ mode: 'direct', canTransfer: true }), 'direct');
});

test('backend probe prefers WebGPU and falls back to WebGL2', async () => {
  assert.equal(await chooseBackend({ requestAdapter: async () => ({ name: 'gpu' }) }), 'webgpu');
  assert.equal(await chooseBackend({ requestAdapter: async () => ({}) }, '?backend=webgl'), 'webgl');
  assert.equal(await chooseBackend(undefined), 'webgl');
  assert.equal(await chooseBackend({ requestAdapter: async () => null }), 'webgl');
  assert.equal(await chooseBackend({ requestAdapter: async () => { throw new Error('denied'); } }), 'webgl');
});

test('the level page walks Bond and N toggles free-fly', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(html, /id="nf-foot"/);
  assert.match(html, /id="nf-fly-help"/);
  assert.match(html, /spawns Bond/);
  assert.match(html, /WASD to walk/);
  assert.match(html, /Space to jump/);
  assert.match(html, /Ctrl to crouch/);
  assert.match(html, /N toggles free-fly/);
  assert.match(html, /live readout/);
  assert.match(html, /drawn between the 60 Hz ticks/);
  const worker = readFileSync(new URL('../worker.js', import.meta.url), 'utf8');
  assert.match(worker, /session\.readout\(\)/);
  assert.match(worker, /op: 'foot'/);
  assert.doesNotMatch(worker, /footFrames % 30/);
  const shell = readFileSync(new URL('../shell.js', import.meta.url), 'utf8');
  assert.match(shell, /data\.op === 'foot'/);
  assert.match(shell, /KeyN: 128/);
  assert.match(shell, /ControlLeft: 32/);
  // Sister: this page is not the old fly-only view, and the probe message is not the disc copy.
  assert.doesNotMatch(html, /camera stays free-fly/);
  assert.doesNotMatch(html, /Bond stays at the spawn/);
  assert.doesNotMatch(html, /There is no interpolation/);
  assert.doesNotMatch(worker, /op: 'foot', written/);
});

test('the page has a canvas and loads the shell', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(html, /id="nf-canvas"/);
  assert.match(html, /shell\.js/);
  const shell = readFileSync(new URL('../shell.js', import.meta.url), 'utf8');
  assert.match(shell, /transferControlToOffscreen/);
  assert.match(shell, /start_readback/);
});
