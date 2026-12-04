import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';

const ROOT = new URL('../..', import.meta.url).pathname;

// Crates linked into the browser build, plus nf-extract (CI checks it for wasm).
const CRATES = [
  'crates/nf-web/src',
  'crates/nf-view/src',
  'crates/nf-game/src',
  'crates/nf-formats/src',
  'crates/nf-audio/src',
  'crates/nf-net/src',
  'crates/nf-extract/src',
];

const FORBIDDEN = [
  { re: /std::time::Instant/, why: 'std::time::Instant panics on wasm; use web_time::Instant' },
  { re: /std::time::SystemTime/, why: 'std::time::SystemTime::now panics on wasm; use web_time::SystemTime' },
  { re: /std::thread::sleep\b/, why: 'std::thread::sleep panics on wasm; use nf_formats::host::sleep' },
  { re: /std::thread::spawn\b/, why: 'std::thread::spawn panics on wasm; use nf_formats::host::spawn' },
  { re: /thread::Builder::new\b/, why: 'Builder::spawn panics on wasm; cfg it off wasm32' },
];

function skipKind(line) {
  if (/#\[cfg\(test\)\]/.test(line)) return 'test';
  if (/#\[cfg\(windows\)\]/.test(line)) return 'windows';
  if (/#\[cfg\(not\(target_arch = "wasm32"\)\)\]/.test(line)) return 'not-wasm';
  return null;
}

// Lines compiled into the wasm library. cfg(test), cfg(windows) and
// cfg(not(wasm32)) items are not.
export function wasmLines(source) {
  const lines = source.split('\n');
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const kind = skipKind(lines[i]);
    if (kind) {
      let j = i + 1;
      while (j < lines.length && lines[j].trim() === '') j += 1;
      if (j >= lines.length) break;
      const start = lines[j];
      if (start.includes('{') || /^\s*(mod|fn|impl|struct|enum|const|let|if|pub)\b/.test(start) || start.trim() === '{') {
        let depth = 0;
        let started = false;
        for (let k = j; k < lines.length; k += 1) {
          for (const ch of lines[k]) {
            if (ch === '{') { depth += 1; started = true; }
            else if (ch === '}') depth -= 1;
          }
          if (started && depth <= 0) { i = k + 1; break; }
          if (k === lines.length - 1) i = lines.length;
        }
        continue;
      }
      // A single statement under the attribute.
      i = j + 1;
      continue;
    }
    out.push({ line: i + 1, text: lines[i] });
    i += 1;
  }
  return out;
}

function walk(dir, acc) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) walk(path, acc);
    else if (name.endsWith('.rs')) acc.push(path);
  }
  return acc;
}

test('the skipper ignores cfg(test) and cfg(not wasm) and keeps a real call', () => {
  const sample = [
    'fn live() { let t = std::time::Instant::now(); }',
    '#[cfg(test)]',
    'mod tests {',
    '    fn t() { std::thread::sleep(std::time::Duration::ZERO); }',
    '}',
    '#[cfg(not(target_arch = "wasm32"))]',
    '{',
    '    std::thread::spawn(|| {});',
    '}',
    'let x = web_time::Instant::now();',
  ].join('\n');
  const kept = wasmLines(sample).map((row) => row.text);
  assert.equal(kept.some((line) => line.includes('std::time::Instant::now')), true);
  assert.equal(kept.some((line) => line.includes('std::thread::sleep')), false);
  assert.equal(kept.some((line) => line.includes('std::thread::spawn')), false);
  // Sister: the safe clock is still visible, so the filter did not drop the file.
  assert.equal(kept.some((line) => line.includes('web_time::Instant::now')), true);
});

test('wasm crate sources do not call the panicking clock or thread APIs', () => {
  const hits = [];
  for (const rel of CRATES) {
    const dir = join(ROOT, rel);
    for (const path of walk(dir, [])) {
      if (path.endsWith(`${join('nf-formats', 'src', 'host.rs')}`)) continue;
      const rows = wasmLines(readFileSync(path, 'utf8'));
      for (const row of rows) {
        const trimmed = row.text.trim();
        if (trimmed.startsWith('//') || trimmed.startsWith('///') || trimmed.startsWith('//!') || trimmed.startsWith('*') || trimmed.startsWith('/*')) continue;
        const code = row.text.split('//')[0];
        for (const rule of FORBIDDEN) {
          if (rule.re.test(code)) hits.push(`${path}:${row.line} ${rule.why}`);
        }
      }
    }
  }
  assert.deepEqual(hits, []);
});

test('the page has an empty favicon and the worker stops after a panic', () => {
  const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(html, /rel="icon"/);
  assert.match(html, /href="data:,"/);
  const worker = readFileSync(new URL('../worker.js', import.meta.url), 'utf8');
  assert.match(worker, /stopped/);
  assert.match(worker, /stopPump/);
  assert.match(worker, /op: 'fatal'/);
  // Sister: the loop returns instead of scheduling another frame after the catch.
  assert.match(worker, /stopPump\(error\);\s*return;/);
});
