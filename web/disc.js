// Disc import decisions. No DOM. The page and the worker both import this, and
// node tests import it too. Bytes of a disc image never live in this file.

export const DISC_FILE = 'nightfire.iso';
export const INCOMING_FILE = 'nightfire.iso.incoming';
export const META_FILE = 'nightfire.json';

// One slice in memory at a time. A Nightfire image is about 2.4 GB.
export const CHUNK_BYTES = 8 * 1024 * 1024;

export function formatBytes(n) {
  if (!Number.isFinite(n) || n <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = n;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const text = unit === 0 ? String(Math.round(value)) : value.toFixed(value >= 10 ? 0 : 1);
  return `${text} ${units[unit]}`;
}

export function progressPercent(written, total) {
  if (!Number.isFinite(written) || !Number.isFinite(total) || total <= 0) return 0;
  return Math.min(100, Math.floor((written * 100) / total));
}

export function progressText(written, total) {
  return `${progressPercent(written, total)}% (${formatBytes(written)} / ${formatBytes(total)})`;
}

// `writable` streams on the page thread. `sync` is the worker fallback for
// browsers that have a sync access handle and no createWritable (Safari before 26).
// `?write=sync` forces the fallback so it can be tested where createWritable exists.
export function writeMode(hasCreateWritable, search) {
  if (new URLSearchParams(search).get('write') === 'sync') return 'sync';
  return hasCreateWritable ? 'writable' : 'sync';
}

// A saved import is reusable only when nightfire.json names the file and its
// size matches the bytes actually stored. Anything else is an unfinished copy.
export function classifyStored(fileSize, meta) {
  if (!fileSize) return null;
  if (!meta || typeof meta.name !== 'string' || meta.name.length === 0 || meta.size !== fileSize) {
    return { incomplete: true, size: fileSize };
  }
  return { incomplete: false, name: meta.name, size: fileSize };
}

export function parseMeta(text, fileSize) {
  let meta = null;
  if (text) {
    try {
      meta = JSON.parse(text);
    } catch {
      meta = null;
    }
  }
  return classifyStored(fileSize, meta);
}

export function metaBytes(meta) {
  return new TextEncoder().encode(JSON.stringify({ name: String(meta.name), size: meta.size }));
}

export function discErrorText(name, message) {
  if (name === 'QuotaExceededError') {
    return 'The browser ran out of private storage for this disc. Free some space and try again.';
  }
  if (name === 'NoModificationAllowedError') {
    return 'The disc file is open in another tab. Close that tab and try again.';
  }
  return message || 'The disc could not be imported.';
}

// Sync-handle methods are specified to return numbers or undefined. A Promise
// means this browser's OPFS is too old to drive a synchronous Read.
export function requireSync(value, what) {
  if (value && typeof value.then === 'function') {
    throw new Error(`${what} returned a Promise; this browser's origin-private file system is too old`);
  }
  return value;
}

// Chunks of `blob` as a stream. Each pull reads one slice, never the whole blob.
export function sliceStream(blob, chunkSize) {
  if (!chunkSize || chunkSize < 1) throw new Error('chunk size');
  let at = 0;
  return new ReadableStream({
    async pull(controller) {
      if (at >= blob.size) {
        controller.close();
        return;
      }
      const end = Math.min(at + chunkSize, blob.size);
      const buf = new Uint8Array(await blob.slice(at, end).arrayBuffer());
      at = end;
      controller.enqueue(buf);
    },
  });
}

// `write` is called once per chunk, and awaited, before the next slice is read.
export async function writeStream(source, write) {
  const reader = source.getReader();
  let written = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      await write(value);
      written += value.byteLength;
    }
  } finally {
    reader.releaseLock();
  }
  return written;
}

// Random-access writes through a FileSystemSyncAccessHandle. `onProgress` sees
// the running total. A short write throws and does not report the blob's size.
export async function writeBlobAt(access, blob, chunkSize, onProgress) {
  let at = 0;
  while (at < blob.size) {
    const end = Math.min(at + chunkSize, blob.size);
    const buf = new Uint8Array(await blob.slice(at, end).arrayBuffer());
    const n = requireSync(access.write(buf, { at }), 'write');
    if (n !== buf.byteLength) {
      throw new Error(`short write (${n} of ${buf.byteLength})`);
    }
    at += n;
    if (onProgress) onProgress(at, blob.size);
    // Let the worker deliver the progress message before the next blocking write.
    await Promise.resolve();
  }
  return at;
}
