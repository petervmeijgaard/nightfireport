// Pure decisions for the browser shell. Node tests import this file; it must not
// touch the DOM. The service worker imports `isolationHeaders` so the header
// values live in one place.

export function isolationHeaders() {
  return {
    'Cross-Origin-Opener-Policy': 'same-origin',
    'Cross-Origin-Embedder-Policy': 'require-corp',
    'Cross-Origin-Resource-Policy': 'same-origin',
  };
}

// One reload after the service worker is registered, so a static host (which
// cannot set COOP/COEP itself) fetches the page again with those headers.
// Claiming the current document does not isolate it; the next navigation does.
// A second reload is not requested: if isolation still failed, the canvas boots.
export function isolationAction({ isolated, hasServiceWorker, alreadyReloaded }) {
  if (isolated || !hasServiceWorker || alreadyReloaded) return 'boot';
  return 'reload';
}

// `?present=readback` copies pixels onto a 2D canvas. Otherwise the clear is
// presented on an OffscreenCanvas in a worker, or on the element itself when
// the browser cannot transfer the canvas.
export function presentMode(search) {
  const value = new URLSearchParams(search).get('present');
  if (value === 'readback' || value === 'direct') return value;
  return 'worker';
}

export function presenter({ mode, canTransfer }) {
  if (mode === 'readback') return 'readback';
  if (mode === 'direct' || !canTransfer) return 'direct';
  return 'worker';
}

// `gpu` is `navigator.gpu` (or a test double). Probing here does not create a
// context on the canvas, so a WebGL2 fallback can still have it.
// `?backend=webgl` or `?backend=webgpu` skips the probe.
export async function chooseBackend(gpu, search = '') {
  const forced = new URLSearchParams(search).get('backend');
  if (forced === 'webgl' || forced === 'webgpu') return forced;
  if (gpu && typeof gpu.requestAdapter === 'function') {
    try {
      const adapter = await gpu.requestAdapter();
      if (adapter) return 'webgpu';
    } catch {
      // WebGL2 below.
    }
  }
  return 'webgl';
}
