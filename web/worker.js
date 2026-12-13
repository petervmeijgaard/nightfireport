// Canvas worker, and the only place a FileSystemSyncAccessHandle can be opened.
// The page transfers an OffscreenCanvas here. Until a level is loaded the
// canvas clears. A level keeps the handle open and reads one FILES.BIN entry.

import {
  CHUNK_BYTES,
  DISC_FILE,
  INCOMING_FILE,
  META_FILE,
  metaBytes,
  requireSync,
  writeBlobAt,
} from './disc.js';
import { WEBGPU_REQUIRED } from './levels.js';
import init, { create_session, inspect_iso } from './pkg/nf_web.js';

let session;
let discOpen = false;
let footFrames = 0;
let keys = 0;
let dx = 0;
let dy = 0;
let stopped = false;

let ready;
function wasm() {
  if (!ready) ready = init();
  return ready;
}

function failMessage(error) {
  return error && error.message ? error.message : String(error);
}

function stopPump(error) {
  if (stopped) return;
  stopped = true;
  const message = failMessage(error);
  self.postMessage({ op: 'fatal', ok: false, error: message, status: `error: ${message}` });
}

self.onmessage = async (event) => {
  const data = event.data || {};
  try {
    if (data.op === 'input') {
      keys = data.keys >>> 0;
      dx += data.dx || 0;
      dy += data.dy || 0;
      return;
    }
    if (data.op === 'resize') {
      if (session) session.resize(data.width | 0, data.height | 0);
      return;
    }
    if (data.op === 'close-disc') {
      closeDisc();
      return;
    }
    if (data.canvas) {
      await openCanvas(data);
      return;
    }
    if (data.op === 'load-level') {
      await loadLevel(data.level);
      return;
    }
    if (data.op === 'inspect') {
      await postInspect();
      return;
    }
    if (data.op === 'import-sync') {
      await importSync(data.file, data.meta);
      return;
    }
  } catch (error) {
    const message = failMessage(error);
    stopped = true;
    if (data.canvas) {
      self.postMessage({ ready: false, status: `worker error: ${message}` });
      return;
    }
    self.postMessage({ op: data.op || 'inspect', ok: false, error: message });
  }
};

function closeDisc() {
  if (session && discOpen) session.close_disc();
  discOpen = false;
}

async function openCanvas(data) {
  const canvas = data.canvas;
  canvas.width = data.width;
  canvas.height = data.height;
  await wasm();
  session = await create_session(canvas, data.backend);
  const backend = session.backend();
  self.postMessage({ ready: true, backend, status: `worker ${backend}` });
  function pump(t) {
    if (stopped) return;
    if (session) {
      try {
        session.set_input(keys, dx, dy);
        dx = 0;
        dy = 0;
        session.frame(t);
        footFrames += 1;
        if (footFrames % 30 === 0) {
          const line = session.readout();
          if (line) self.postMessage({ op: 'foot', line });
        }
      } catch (error) {
        stopPump(error);
        return;
      }
    }
    requestAnimationFrame(pump);
  }
  requestAnimationFrame(pump);
}

async function loadLevel(level) {
  if (!session) {
    throw new Error('The level draws on the worker canvas. Open the page without ?present=.');
  }
  if (session.backend() !== 'webgpu') throw new Error(WEBGPU_REQUIRED);
  self.postMessage({ op: 'load-level', loading: true, status: `Loading ${level}…` });
  await new Promise((resolve) => setTimeout(resolve, 0));
  if (!discOpen) {
    const root = await directory();
    const fileHandle = await root.getFileHandle(DISC_FILE);
    const access = await fileHandle.createSyncAccessHandle();
    session.attach_disc(access);
    discOpen = true;
  }
  let report = session.load_level(level);
  const mem = self.performance && self.performance.memory;
  if (mem && mem.usedJSHeapSize) report += `\njs heap ${mem.usedJSHeapSize} bytes`;
  self.postMessage({ op: 'load-level', ok: true, report });
  footFrames = 0;
  const line = session.readout();
  if (line) self.postMessage({ op: 'foot', line });
}

async function directory() {
  if (!navigator.storage || typeof navigator.storage.getDirectory !== 'function') {
    throw new Error('This browser has no origin private file system.');
  }
  return navigator.storage.getDirectory();
}

async function postInspect() {
  await wasm();
  if (discOpen) {
    throw new Error('The level has the disc open. Replace it before listing the root.');
  }
  const root = await directory();
  const fileHandle = await root.getFileHandle(DISC_FILE);
  const access = await fileHandle.createSyncAccessHandle();
  try {
    const report = inspect_iso(access);
    self.postMessage({ op: 'inspect', ok: true, report });
  } finally {
    try {
      requireSync(access.close(), 'close');
    } catch {
      // Already closed, or this browser's close is not the sync method we need.
    }
  }
}

async function writeMeta(root, meta) {
  const fileHandle = await root.getFileHandle(META_FILE, { create: true });
  const access = await fileHandle.createSyncAccessHandle();
  try {
    const bytes = metaBytes(meta);
    requireSync(access.truncate(0), 'truncate');
    const n = requireSync(access.write(bytes, { at: 0 }), 'write');
    if (n !== bytes.byteLength) throw new Error('could not store the disc name');
    requireSync(access.flush(), 'flush');
  } finally {
    requireSync(access.close(), 'close');
  }
}

// Safari before 26 has no createWritable. Write an incoming file, then move it
// over the saved disc so a failed copy does not destroy a previous import.
async function importSync(file, meta) {
  if (!file || !file.size) throw new Error('That file is empty.');
  const root = await directory();
  try {
    await root.removeEntry(INCOMING_FILE);
  } catch {
    // No leftover incoming file.
  }
  const incoming = await root.getFileHandle(INCOMING_FILE, { create: true });
  const access = await incoming.createSyncAccessHandle();
  try {
    requireSync(access.truncate(0), 'truncate');
    const written = await writeBlobAt(access, file, CHUNK_BYTES, (n, total) => {
      self.postMessage({ op: 'progress', written: n, total });
    });
    if (written !== file.size) throw new Error(`copied ${written} of ${file.size} bytes`);
    requireSync(access.flush(), 'flush');
  } catch (error) {
    try { requireSync(access.close(), 'close'); } catch { /* closing a failed write */ }
    try { await root.removeEntry(INCOMING_FILE); } catch { /* already gone */ }
    throw error;
  }
  requireSync(access.close(), 'close');
  if (typeof incoming.move !== 'function') {
    throw new Error('This browser cannot move the imported disc into place.');
  }
  try {
    await root.removeEntry(DISC_FILE);
  } catch {
    // First import: nothing to replace.
  }
  await incoming.move(DISC_FILE);
  await writeMeta(root, meta);
  await postInspect();
}
