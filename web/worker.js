// Canvas worker, and the only place a FileSystemSyncAccessHandle can be opened.
// The page transfers an OffscreenCanvas here for the clear. Disc bytes are read
// through the handle into the wasm ISO 9660 reader (`inspect_iso`).

import {
  CHUNK_BYTES,
  DISC_FILE,
  INCOMING_FILE,
  META_FILE,
  metaBytes,
  requireSync,
  writeBlobAt,
} from './disc.js';
import init, { inspect_iso, start } from './pkg/nf_web.js';

let ready;
function wasm() {
  if (!ready) ready = init();
  return ready;
}

function failMessage(error) {
  return error && error.message ? error.message : String(error);
}

self.onmessage = async (event) => {
  const data = event.data || {};
  try {
    if (data.canvas) {
      await openCanvas(data);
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
    if (data.canvas) {
      self.postMessage({ ready: false, status: `worker error: ${message}` });
      return;
    }
    self.postMessage({ op: data.op || 'inspect', ok: false, error: message });
  }
};

async function openCanvas(data) {
  const canvas = data.canvas;
  canvas.width = data.width;
  canvas.height = data.height;
  await wasm();
  const backend = await start(canvas, data.backend);
  self.postMessage({ ready: true, backend, status: `worker ${backend}` });
}

async function directory() {
  if (!navigator.storage || typeof navigator.storage.getDirectory !== 'function') {
    throw new Error('This browser has no origin private file system.');
  }
  return navigator.storage.getDirectory();
}

async function postInspect() {
  await wasm();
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
