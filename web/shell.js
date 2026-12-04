// Launcher page. Registers the service worker, then starts the clear either in
// a worker (OffscreenCanvas) or, with ?present=readback, by copying pixels
// back to this canvas.

import { chooseBackend, isolationAction, presentMode, presenter } from './boot.js';

const RELOAD_KEY = 'nf-web-isolate-reload';
const canvas = document.getElementById('nf-canvas');
const status = document.getElementById('nf-status');

function note(text) {
  status.textContent = text;
  const [backend, pixel] = text.split(';');
  if (backend) canvas.dataset.nfBackend = backend.split(' ').pop();
  if (pixel) canvas.dataset.nfPixel = pixel;
  canvas.dataset.nfReady = text.startsWith('error') ? '' : '1';
}

function sizeCanvas() {
  const ratio = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.floor(canvas.clientWidth * ratio));
  canvas.height = Math.max(1, Math.floor(canvas.clientHeight * ratio));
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
  if (which === 'worker') {
    const offscreen = canvas.transferControlToOffscreen();
    const worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
    worker.onmessage = (event) => note(event.data.status || '');
    worker.onerror = (event) => note(`error: ${event.message}`);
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
