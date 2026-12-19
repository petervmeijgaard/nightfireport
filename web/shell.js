// Launcher page. Registers the service worker, then starts the clear either in
// a worker (OffscreenCanvas) or, with ?present=readback, by copying pixels
// back to this canvas. A disc image is copied into OPFS and read from the worker.

import { chooseBackend, isolationAction, presentMode, presenter } from './boot.js';
import { LEVELS, WEBGPU_REQUIRED, levelFromSearch } from './levels.js';
import {
  CHUNK_BYTES,
  DISC_FILE,
  META_FILE,
  discErrorText,
  formatBytes,
  metaBytes,
  parseMeta,
  progressPercent,
  progressText,
  sliceStream,
  writeMode,
  writeStream,
} from './disc.js';

const RELOAD_KEY = 'nf-web-isolate-reload';
const canvas = document.getElementById('nf-canvas');
const status = document.getElementById('nf-status');
const disc = document.getElementById('nf-disc');
const fileInput = document.getElementById('nf-file');
const pickLabel = document.getElementById('nf-pick');
const useBtn = document.getElementById('nf-use');
const replaceBtn = document.getElementById('nf-replace');
const levelSelect = document.getElementById('nf-level');
const loadBtn = document.getElementById('nf-load');
const have = document.getElementById('nf-disc-have');
const progressEl = document.getElementById('nf-disc-progress');
const bar = document.getElementById('nf-disc-bar');
const listing = document.getElementById('nf-listing');
const footEl = document.getElementById('nf-foot');
const errEl = document.getElementById('nf-disc-error');

let worker;
let busy = false;
let backendName = '';
let flyKeys = 0;
let flyDx = 0;
let flyDy = 0;
let flyQueued = false;

const KEY_BITS = {
  KeyW: 1,
  ArrowUp: 1,
  KeyA: 2,
  ArrowLeft: 2,
  KeyS: 4,
  ArrowDown: 4,
  KeyD: 8,
  ArrowRight: 8,
  Space: 16,
  ControlLeft: 32,
  ControlRight: 32,
  ShiftLeft: 64,
  ShiftRight: 64,
  KeyN: 128,
};

function note(text) {
  status.textContent = text;
  const [backend, pixel] = text.split(';');
  if (backend) canvas.dataset.nfBackend = backend.split(' ').pop();
  if (pixel) canvas.dataset.nfPixel = pixel;
  canvas.dataset.nfReady = text.startsWith('error') ? '' : '1';
}

function discState(name) {
  document.documentElement.dataset.nfDisc = name;
}

function sizeCanvas() {
  const ratio = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.floor(canvas.clientWidth * ratio));
  canvas.height = Math.max(1, Math.floor(canvas.clientHeight * ratio));
}

function fillLevels() {
  const chosen = levelFromSearch(location.search);
  for (const [code, label] of LEVELS) {
    const opt = document.createElement('option');
    opt.value = code;
    opt.textContent = `${code} ${label}`;
    if (code === chosen) opt.selected = true;
    levelSelect.append(opt);
  }
}

function levelReady(on) {
  loadBtn.hidden = !on;
  if (on && backendName === 'webgl') {
    loadBtn.disabled = true;
    errEl.textContent = WEBGPU_REQUIRED;
  }
}

function postFly() {
  if (!worker || flyQueued) return;
  flyQueued = true;
  requestAnimationFrame(() => {
    flyQueued = false;
    if (!worker) return;
    worker.postMessage({ op: 'input', keys: flyKeys, dx: flyDx, dy: flyDy });
    flyDx = 0;
    flyDy = 0;
  });
}

function typingTarget(event) {
  const tag = event.target && event.target.tagName;
  return tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA';
}

function bindFly() {
  window.addEventListener('keydown', (event) => {
    if (typingTarget(event)) return;
    const bit = KEY_BITS[event.code];
    if (!bit) return;
    event.preventDefault();
    flyKeys |= bit;
    postFly();
  });
  window.addEventListener('keyup', (event) => {
    const bit = KEY_BITS[event.code];
    if (!bit) return;
    flyKeys &= ~bit;
    postFly();
  });
  window.addEventListener('blur', () => {
    flyKeys = 0;
    postFly();
  });
  canvas.addEventListener('click', () => {
    if (canvas.requestPointerLock) canvas.requestPointerLock();
  });
  document.addEventListener('mousemove', (event) => {
    if (document.pointerLockElement !== canvas) return;
    flyDx += event.movementX;
    flyDy += event.movementY;
    postFly();
  });
  window.addEventListener('resize', () => {
    const ratio = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.floor(canvas.clientWidth * ratio));
    const height = Math.max(1, Math.floor(canvas.clientHeight * ratio));
    if (worker) worker.postMessage({ op: 'resize', width, height });
  });
  loadBtn.addEventListener('click', () => {
    if (busy || !worker) return;
    if (backendName === 'webgl') {
      errEl.textContent = WEBGPU_REQUIRED;
      return;
    }
    const which = presentMode(location.search);
    if (which === 'readback' || which === 'direct') {
      errEl.textContent = 'The level draws on the worker canvas. Open the page without ?present=.';
      return;
    }
    setBusy(true);
    errEl.textContent = '';
    listing.textContent = '';
    footEl.textContent = '';
    progressEl.textContent = `Loading ${levelSelect.value}…`;
    discState('loading');
    worker.postMessage({ op: 'load-level', level: levelSelect.value });
  });
}

function waitForController() {
  if (navigator.serviceWorker.controller) return Promise.resolve();
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, 2000);
    navigator.serviceWorker.addEventListener('controllerchange', () => {
      clearTimeout(timer);
      resolve();
    }, { once: true });
  });
}

async function ensureIsolation() {
  const hasServiceWorker = 'serviceWorker' in navigator;
  if (hasServiceWorker && !crossOriginIsolated) {
    try {
      await navigator.serviceWorker.register('./sw.js', { type: 'module' });
      await waitForController();
    } catch (error) {
      console.warn('service worker', error);
    }
  }
  const action = isolationAction({
    isolated: crossOriginIsolated,
    hasServiceWorker,
    alreadyReloaded: sessionStorage.getItem(RELOAD_KEY) === '1',
  });
  if (action === 'reload') {
    sessionStorage.setItem(RELOAD_KEY, '1');
    location.reload();
    return false;
  }
  if (crossOriginIsolated) sessionStorage.removeItem(RELOAD_KEY);
  return true;
}

// A WebGPU adapter can exist while its canvas swapchain stays blank (measured
// in headless Chrome: device and texture readback work, the canvas bitmap does
// not update). Probe an 8×8 canvas before touching the page canvas. A forced
// `?backend=` skips the probe.
async function backendThatPresents(requested, search) {
  if (requested !== 'webgpu') return requested;
  if (new URLSearchParams(search).get('backend') === 'webgpu') return 'webgpu';
  try {
    const gpu = navigator.gpu;
    const adapter = await gpu.requestAdapter();
    if (!adapter) return 'webgl';
    const device = await adapter.requestDevice();
    const probeCanvas = new OffscreenCanvas(8, 8);
    const ctx = probeCanvas.getContext('webgpu');
    if (!ctx) return 'webgl';
    const format = gpu.getPreferredCanvasFormat();
    ctx.configure({ device, format, alphaMode: 'opaque' });
    const view = ctx.getCurrentTexture().createView();
    const encoder = device.createCommandEncoder();
    const pass = encoder.beginRenderPass({
      colorAttachments: [{
        view,
        loadOp: 'clear',
        storeOp: 'store',
        clearValue: { r: 32 / 255, g: 64 / 255, b: 96 / 255, a: 1 },
      }],
    });
    pass.end();
    device.queue.submit([encoder.finish()]);
    if (device.queue.onSubmittedWorkDone) await device.queue.onSubmittedWorkDone();
    const bitmap = await createImageBitmap(probeCanvas);
    const sample = new OffscreenCanvas(1, 1);
    const sampleCtx = sample.getContext('2d', { willReadFrequently: true });
    sampleCtx.drawImage(bitmap, 0, 0, 1, 1);
    const px = sampleCtx.getImageData(0, 0, 1, 1).data;
    bitmap.close();
    if (px[0] === 32 && px[1] === 64 && px[2] === 96) return 'webgpu';
  } catch (error) {
    console.warn('webgpu present probe', error);
  }
  return 'webgl';
}

function explain(error) {
  return discErrorText(error && error.name, error && error.message ? error.message : String(error));
}

function setBusy(on) {
  busy = on;
  fileInput.disabled = on;
  useBtn.disabled = on;
  replaceBtn.disabled = on;
  levelSelect.disabled = on;
  loadBtn.disabled = on || backendName === 'webgl';
}

function showProgress(written, total) {
  bar.hidden = false;
  bar.max = 100;
  bar.value = progressPercent(written, total);
  progressEl.textContent = progressText(written, total);
}

function showStored(stored, keepError) {
  listing.textContent = '';
  if (!stored) {
    have.textContent = 'No disc imported. Choose an .iso, or drop one on this page.';
    useBtn.hidden = true;
    replaceBtn.hidden = true;
    pickLabel.hidden = false;
    levelReady(false);
    if (!keepError) discState('pick');
    return;
  }
  if (stored.incomplete) {
    have.textContent = 'A previous import did not finish. Choose the .iso again.';
    useBtn.hidden = true;
    replaceBtn.hidden = false;
    pickLabel.hidden = true;
    levelReady(false);
    if (!keepError) discState('incomplete');
    return;
  }
  have.textContent = `Saved disc: ${stored.name} (${formatBytes(stored.size)}). Use it, or replace it.`;
  useBtn.hidden = false;
  replaceBtn.hidden = false;
  pickLabel.hidden = true;
  levelReady(true);
  if (!keepError) discState('reuse');
}

async function refreshStored(keepError) {
  if (!navigator.storage || typeof navigator.storage.getDirectory !== 'function') {
    have.textContent = 'This browser has no origin private file system. The canvas still runs.';
    useBtn.hidden = true;
    replaceBtn.hidden = true;
    pickLabel.hidden = true;
    fileInput.disabled = true;
    if (!keepError) discState('unsupported');
    return;
  }
  const root = await navigator.storage.getDirectory();
  let fileSize = 0;
  let text = '';
  try {
    const fileHandle = await root.getFileHandle(DISC_FILE);
    fileSize = (await fileHandle.getFile()).size;
  } catch {
    showStored(null);
    return;
  }
  try {
    const metaHandle = await root.getFileHandle(META_FILE);
    text = await (await metaHandle.getFile()).text();
  } catch {
    text = '';
  }
  showStored(parseMeta(text, fileSize), keepError);
}

async function copyWritable(fileHandle, file) {
  const writable = await fileHandle.createWritable();
  let written = 0;
  try {
    const total = await writeStream(sliceStream(file, CHUNK_BYTES), async (chunk) => {
      await writable.write(chunk);
      written += chunk.byteLength;
      showProgress(written, file.size);
    });
    if (total !== file.size) throw new Error(`copied ${total} of ${file.size} bytes`);
    await writable.close();
  } catch (error) {
    try { await writable.abort(); } catch { /* a failed close leaves the previous file */ }
    throw error;
  }
}

async function writeMetaWritable(root, meta) {
  const fileHandle = await root.getFileHandle(META_FILE, { create: true });
  const writable = await fileHandle.createWritable();
  try {
    await writable.write(metaBytes(meta));
    await writable.close();
  } catch (error) {
    try { await writable.abort(); } catch { /* the name file is small; the disc copy already finished */ }
    throw error;
  }
}

function failDisc(error) {
  setBusy(false);
  bar.hidden = true;
  progressEl.textContent = '';
  errEl.textContent = explain(error);
  discState('error');
  refreshStored(true).catch((err) => {
    errEl.textContent = explain(err);
  });
}

async function importFile(file) {
  if (busy) return;
  if (!file || !file.size) {
    failDisc(new Error('That file is empty.'));
    return;
  }
  setBusy(true);
  errEl.textContent = '';
  listing.textContent = '';
  discState('copying');
  progressEl.textContent = `Copying ${file.name}…`;
  showProgress(0, file.size);
  try {
    if (navigator.storage && navigator.storage.persist) {
      try { await navigator.storage.persist(); } catch { /* the browser may still evict private storage */ }
    }
    const root = await navigator.storage.getDirectory();
    const fileHandle = await root.getFileHandle(DISC_FILE, { create: true });
    const meta = { name: file.name, size: file.size };
    const mode = writeMode(typeof fileHandle.createWritable === 'function', location.search);
    if (mode === 'writable') {
      await copyWritable(fileHandle, file);
      await writeMetaWritable(root, meta);
      progressEl.textContent = 'Reading the disc…';
      bar.hidden = true;
      worker.postMessage({ op: 'inspect' });
    } else {
      worker.postMessage({ op: 'import-sync', file, meta });
    }
  } catch (error) {
    failDisc(error);
  }
}

function onWorkerMessage(event) {
  const data = event.data || {};
  if (data.op === 'fatal') {
    setBusy(false);
    errEl.textContent = data.error || data.status || 'The level view stopped.';
    if (data.status) note(data.status);
    return;
  }
  if (data.ready && data.status) {
    backendName = (data.status.split(' ').pop() || '').trim();
    if (backendName === 'webgl') {
      loadBtn.disabled = true;
      errEl.textContent = WEBGPU_REQUIRED;
    }
  }
  if (data.status && !data.loading) note(data.status);
  if (data.op === 'foot') {
    footEl.textContent = data.line || '';
    return;
  }
  if (data.op === 'progress') {
    showProgress(data.written, data.total);
    return;
  }
  if (data.op === 'load-level') {
    if (data.loading) {
      progressEl.textContent = data.status || 'Loading…';
      return;
    }
    setBusy(false);
    bar.hidden = true;
    progressEl.textContent = '';
    if (data.ok === false) {
      errEl.textContent = data.error || 'The level did not load.';
      return;
    }
    errEl.textContent = '';
    listing.textContent = data.report || '';
    have.textContent = 'Level loaded. Click the view, then WASD to walk, mouse to look, Space to jump, Ctrl to crouch, N to toggle free-fly.';
    useBtn.hidden = true;
    loadBtn.hidden = false;
    discState('level');
    return;
  }
  if (data.ok === false) {
    failDisc(new Error(data.error || 'Could not read the disc.'));
    return;
  }
  if (data.op === 'inspect') {
    setBusy(false);
    bar.hidden = true;
    progressEl.textContent = '';
    errEl.textContent = '';
    listing.textContent = data.report || '';
    have.textContent = 'Disc open. The root directory is below.';
    useBtn.hidden = true;
    replaceBtn.hidden = false;
    pickLabel.hidden = true;
    levelReady(true);
    discState('open');
  }
}

function bindDisc() {
  fileInput.addEventListener('change', () => {
    const file = fileInput.files && fileInput.files[0];
    fileInput.value = '';
    if (file) importFile(file);
  });
  useBtn.addEventListener('click', () => {
    if (busy) return;
    setBusy(true);
    errEl.textContent = '';
    listing.textContent = '';
    footEl.textContent = '';
    progressEl.textContent = 'Reading the disc…';
    discState('reading');
    worker.postMessage({ op: 'inspect' });
  });
  replaceBtn.addEventListener('click', () => {
    if (worker) worker.postMessage({ op: 'close-disc' });
    fileInput.click();
  });

  let depth = 0;
  window.addEventListener('dragenter', (event) => {
    event.preventDefault();
    depth += 1;
    disc.classList.add('nf-drop');
  });
  window.addEventListener('dragover', (event) => {
    event.preventDefault();
  });
  window.addEventListener('dragleave', () => {
    depth -= 1;
    if (depth <= 0) {
      depth = 0;
      disc.classList.remove('nf-drop');
    }
  });
  window.addEventListener('drop', (event) => {
    event.preventDefault();
    depth = 0;
    disc.classList.remove('nf-drop');
    if (busy) return;
    const file = event.dataTransfer && event.dataTransfer.files && event.dataTransfer.files[0];
    if (file) importFile(file);
  });
}

async function boot() {
  const keepGoing = await ensureIsolation();
  if (!keepGoing) return;
  sizeCanvas();
  const mode = presentMode(location.search);
  const which = presenter({
    mode,
    canTransfer: typeof canvas.transferControlToOffscreen === 'function',
  });
  const requested = await chooseBackend(navigator.gpu, location.search);
  const backend = await backendThatPresents(requested, location.search);
  worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
  worker.onmessage = onWorkerMessage;
  worker.onerror = (event) => {
    note(`error: ${event.message}`);
    errEl.textContent = event.message || 'The disc worker failed to load. Build the wasm first (docs/web-port.md).';
    discState('error');
  };
  fillLevels();
  bindFly();
  bindDisc();
  refreshStored().catch((error) => {
    errEl.textContent = explain(error);
    discState('error');
  });
  if (which === 'worker') {
    const offscreen = canvas.transferControlToOffscreen();
    worker.postMessage({ canvas: offscreen, width: canvas.width, height: canvas.height, backend }, [offscreen]);
    return;
  }
  let wasm;
  try {
    wasm = await import('./pkg/nf_web.js');
  } catch (error) {
    note('error: wasm not built (docs/web-port.md)');
    console.error(error);
    return;
  }
  await wasm.default();
  if (which === 'readback') {
    note(await wasm.start_readback(canvas, backend));
  } else {
    note(await wasm.start(canvas, backend));
  }
}

boot().catch((error) => note(`error: ${error}`));
