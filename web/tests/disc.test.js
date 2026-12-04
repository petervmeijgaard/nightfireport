import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import {
  CHUNK_BYTES,
  classifyStored,
  discErrorText,
  formatBytes,
  metaBytes,
  parseMeta,
  progressPercent,
  progressText,
  requireSync,
  sliceStream,
  writeBlobAt,
  writeMode,
  writeStream,
} from '../disc.js';

test('byte counts and copy progress', () => {
  assert.equal(formatBytes(0), '0 B');
  assert.equal(formatBytes(500), '500 B');
  assert.equal(formatBytes(1536), '1.5 KB');
  assert.equal(formatBytes(2.4 * 1024 * 1024 * 1024), '2.4 GB');
  assert.notEqual(formatBytes(1536), '1536 B');
  assert.equal(progressPercent(0, 200), 0);
  assert.equal(progressPercent(200, 200), 100);
  assert.equal(progressPercent(199, 200), 99);
  assert.notEqual(progressPercent(199, 200), 100);
  assert.equal(progressText(50, 200), '25% (50 B / 200 B)');
  assert.equal(CHUNK_BYTES, 8 * 1024 * 1024);
});

test('write mode prefers createWritable unless forced or missing', () => {
  assert.equal(writeMode(true, ''), 'writable');
  assert.equal(writeMode(false, ''), 'sync');
  assert.equal(writeMode(true, '?write=sync'), 'sync');
  assert.notEqual(writeMode(true, ''), 'sync');
});

test('a saved disc is reused only when the name and size match', () => {
  const meta = { name: 'Nightfire.iso', size: 10 };
  assert.deepEqual(classifyStored(10, meta), { incomplete: false, name: 'Nightfire.iso', size: 10 });
  assert.deepEqual(classifyStored(11, meta), { incomplete: true, size: 11 });
  assert.equal(classifyStored(0, meta), null);
  assert.deepEqual(classifyStored(10, null), { incomplete: true, size: 10 });
  assert.deepEqual(classifyStored(10, { name: '', size: 10 }), { incomplete: true, size: 10 });
  const text = new TextDecoder().decode(metaBytes(meta));
  assert.deepEqual(parseMeta(text, 10), { incomplete: false, name: 'Nightfire.iso', size: 10 });
  assert.deepEqual(parseMeta(text, 9), { incomplete: true, size: 9 });
  assert.deepEqual(parseMeta('not json', 4), { incomplete: true, size: 4 });
  assert.notDeepEqual(parseMeta(text, 10), parseMeta(text, 9));
});

test('disc errors name quota and a lock, and leave other messages alone', () => {
  assert.match(discErrorText('QuotaExceededError', 'x'), /private storage/);
  assert.match(discErrorText('NoModificationAllowedError', 'x'), /another tab/);
  assert.equal(discErrorText('NotReadableError', 'rip it again'), 'rip it again');
  assert.notEqual(discErrorText('NotReadableError', 'rip it again'), discErrorText('QuotaExceededError', 'x'));
});

test('a stream copy writes one chunk at a time', async () => {
  const blob = new Blob([new Uint8Array(1000)]);
  const writes = [];
  const n = await writeStream(sliceStream(blob, 400), async (chunk) => {
    writes.push(chunk.byteLength);
  });
  assert.equal(n, 1000);
  assert.deepEqual(writes, [400, 400, 200]);
  // Sister: one write of the whole blob would be a single in-memory copy.
  assert.notEqual(writes.length, 1);
  const empty = await writeStream(sliceStream(new Blob([]), 400), async () => {
    throw new Error('empty blob has nothing to write');
  });
  assert.equal(empty, 0);
});

test('sync-handle writes stay chunked and a short write fails', async () => {
  const parts = [];
  const access = {
    write(buf, { at }) {
      parts.push({ at, n: buf.byteLength });
      return buf.byteLength;
    },
  };
  const n = await writeBlobAt(access, new Blob([new Uint8Array(1000)]), 400);
  assert.equal(n, 1000);
  assert.deepEqual(parts, [
    { at: 0, n: 400 },
    { at: 400, n: 400 },
    { at: 800, n: 200 },
  ]);
  assert.notEqual(parts.length, 1);
  await assert.rejects(
    () => writeBlobAt({ write: () => 1 }, new Blob([new Uint8Array(10)]), 8),
    /short write/,
  );
  await assert.rejects(
    () => writeBlobAt({ write: () => Promise.resolve(2) }, new Blob(['hi']), 8),
    /Promise/,
  );
});

test('a promised sync-handle result is refused', () => {
  assert.throws(() => requireSync(Promise.resolve(1), 'read'), /Promise/);
  assert.equal(requireSync(4, 'read'), 4);
  assert.notEqual(requireSync(4, 'read'), undefined);
});

test('the page picks a file and the worker reads the disc synchronously', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(html, /id="nf-file"/);
  assert.match(html, /id="nf-listing"/);
  assert.match(html, /drop/i);
  const shell = readFileSync(new URL('../shell.js', import.meta.url), 'utf8');
  assert.match(shell, /writeMode/);
  assert.match(shell, /import-sync/);
  assert.match(shell, /createWritable/);
  const worker = readFileSync(new URL('../worker.js', import.meta.url), 'utf8');
  assert.match(worker, /createSyncAccessHandle/);
  assert.match(worker, /inspect_iso/);
  const disc = readFileSync(new URL('../disc.js', import.meta.url), 'utf8');
  assert.match(disc, /slice\(/);
  // Sister: neither side reads the file with one arrayBuffer of the whole blob.
  assert.doesNotMatch(worker, /arrayBuffer\(\)/);
  assert.doesNotMatch(disc, /blob\.arrayBuffer\(\)/);
  assert.doesNotMatch(disc, /file\.arrayBuffer\(\)/);
});
