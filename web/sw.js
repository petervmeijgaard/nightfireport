// Injects the cross-origin isolation headers SharedArrayBuffer (and therefore
// wasm threads) need. Static hosts such as GitHub Pages cannot send them.
// The page reloads once after this worker starts controlling the origin.
//
// This worker does not cache the shell. Offline install is a later step
// (docs/web-port.md).

import { isolationHeaders } from './boot.js';

self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(self.clients.claim());
});

function withIsolation(response) {
  if (!response || response.status === 0 || response.type === 'opaque') return response;
  const headers = new Headers(response.headers);
  for (const [name, value] of Object.entries(isolationHeaders())) headers.set(name, value);
  return new Response(response.body, {
    status: response.status,
    statusText: response.statusText,
    headers,
  });
}

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  if (new URL(request.url).origin !== self.location.origin) return;
  event.respondWith((async () => withIsolation(await fetch(request)))());
});
