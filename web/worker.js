// The canvas worker. The page transfers an OffscreenCanvas here; wgpu presents
// the clear on it. Game data is not loaded.

import init, { start } from './pkg/nf_web.js';

self.onmessage = async (event) => {
  const canvas = event.data.canvas;
  try {
    canvas.width = event.data.width;
    canvas.height = event.data.height;
    await init();
    const backend = await start(canvas, event.data.backend);
    self.postMessage({ ready: true, backend, status: `worker ${backend}` });
  } catch (error) {
    self.postMessage({ ready: false, status: `worker error: ${error}` });
  }
};
