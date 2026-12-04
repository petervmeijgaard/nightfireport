import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { DEFAULT_LEVEL, LEVELS, WEBGPU_REQUIRED, isStoryLevel, levelFromSearch } from '../levels.js';

test('the default level is the castle approach, not a driving archive', () => {
  assert.equal(DEFAULT_LEVEL, '07000005');
  assert.equal(levelFromSearch(''), '07000005');
  assert.equal(levelFromSearch('?level=07000009'), '07000009');
  assert.equal(levelFromSearch('?level=0700000A'), '0700000a');
  assert.equal(levelFromSearch('?level=09000023'), '07000005');
  assert.equal(isStoryLevel('07000005'), true);
  assert.equal(isStoryLevel('09000023'), false);
  assert.equal(LEVELS.some(([code]) => code.startsWith('09')), false);
  // Sister: a story code is not rejected, and the fallback is not Night Shift.
  assert.notEqual(levelFromSearch('?level=07000014'), '07000005');
  assert.notEqual(DEFAULT_LEVEL, '07000009');
});

test('the page says the level view needs WebGPU', () => {
  assert.match(WEBGPU_REQUIRED, /storage buffers/);
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(html, /id="nf-level"/);
  assert.match(html, /id="nf-load"/);
  const shell = readFileSync(new URL('../shell.js', import.meta.url), 'utf8');
  assert.match(shell, /WEBGPU_REQUIRED/);
  assert.match(shell, /pointerLock/);
  const rust = readFileSync(new URL('../../crates/nf-web/src/fly.rs', import.meta.url), 'utf8');
  assert.match(rust, /WEBGPU_REQUIRED/);
  assert.match(rust, /storage buffers/);
  // Sister: the clear-color page is still allowed to fall back to WebGL2.
  assert.match(shell, /chooseBackend/);
});
