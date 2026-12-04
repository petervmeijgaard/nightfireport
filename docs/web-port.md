# Web port

A browser build of the clear-color shell. No disc, no simulation, no game bytes.
`nf-web` is not a default workspace member, so a normal `cargo build` still produces
the native app and not the browser crate. The one edit outside that crate is the
launcher's `ControlFlow::WaitUntil` clock, which winit types as `web_time::Instant`
on wasm.

Measured on rustc 1.100 with `cargo check --target wasm32-unknown-unknown` unless a
row says otherwise. Halo-Mobile (`https://github.com/OMG-Guest/Halo-Mobile`,
`port/web`) is the architecture reference. It is C and Emscripten; the notes below
say what we copied and what we should not.

## Build and serve

The browser crate is `crates/nf-web`. The site is `web/`. wasm-bindgen (not trunk)
is the glue: the site is a static folder with its own service worker, worker, and
node tests, and trunk would want to own `index.html`. wasm-pack is the same
wasm-bindgen CLI if its version matches the `wasm-bindgen` crate in `Cargo.lock`.

```sh
rustup target add wasm32-unknown-unknown
cargo build -p nf-web --target wasm32-unknown-unknown
# wasm-bindgen <version from Cargo.lock>, on PATH:
wasm-bindgen target/wasm32-unknown-unknown/debug/nf_web.wasm \
  --out-dir web/pkg --target web
python3 web/serve.py 8080
```

`web/build.sh` runs those two build steps. `web/pkg/` is generated and gitignored.
Open `http://127.0.0.1:8080/`. The server sends the COOP/COEP headers itself.
`web/sw.js` sends the same headers, so a static host that cannot set them still
becomes cross-origin isolated after one reload.

What you should see is a full-window clear, RGB 32, 64, 96.

| URL | What it does |
|---|---|
| `/` | Worker + `OffscreenCanvas`. WebGPU if an 8×8 probe canvas actually shows the clear, otherwise WebGL2. |
| `/?backend=webgl` | Force the WebGL2 backend. |
| `/?backend=webgpu` | Force WebGPU and skip the probe. |
| `/?present=readback` | Main thread. The clear goes to a texture, the bytes are copied out, and `putImageData` paints the page canvas. |
| `/?present=direct` | Main thread, swapchain present on the `<canvas>` (no worker). |

`node --test web/tests/shell.test.js` checks the header values, the one reload, and
the present-mode choice. `cargo test -p nf-web` checks the clear bytes and the
readback row stride. Neither needs a GPU.

Headless Chrome on this machine (157, SwiftShader, WebGPU enabled): the default
page and `?backend=webgl` composite the clear on the worker canvas (pixel 32, 64, 96).
`?present=readback` does too, including with WebGPU. A forced WebGPU *swapchain*
(`?backend=webgpu`, worker or `?present=direct`) creates a device and reports no
validation error, and the canvas bitmap stays transparent. Texture readback on that
same WebGPU device is the right color, so the device works and this headless
capture does not show a WebGPU canvas front buffer. The 8×8 probe sends that case
to WebGL2 instead of leaving a blank page.

## Why this shape

wgpu 30 already speaks WebGPU and, with the `webgl` feature, WebGL2. The page asks
for WebGPU only when a throwaway canvas shows the clear; otherwise it asks for
WebGL2 before any context is created on the real canvas (a canvas cannot switch
from `webgpu` to `webgl2`). Halo's baseline is WebGL2 because the engine is GLES.
Ours should prefer WebGPU: it is the same API as the native wgpu renderer, and
WebGL2 is the fallback for browsers and for this headless capture.

The frame loop runs in a worker on an `OffscreenCanvas` (`SurfaceTarget::OffscreenCanvas`).
That matches Halo's worker presenter and keeps the page thread free for the future
ISO import. `?present=readback` matches Halo's pixel presenter (`?present=readback`
there copies a bottom-up WebGL buffer). Ours copies an `Rgba8Unorm` texture,
256-byte row padding stripped by `unpad_rows`, and draws top-down `ImageData`.

Rendering from the worker does not need threads or SharedArrayBuffer. The service
worker still sets the isolation headers now, so turning threads on later does not
require a hosting change.

## What compiles

| Crate | wasm32-unknown-unknown | Notes |
|---|---|---|
| `nf-web` | builds | The canvas shell. Not a default member. |
| `nf-formats` | checks | Pure readers. `IsoImage::new` takes `Read + Seek`. `IsoImage::open` uses `std::fs`. |
| `nf-game` | checks | The sim. No `thread::spawn`. Save/load helpers call `std::fs` (`profile.rs`, `progress.rs`). |
| `nf-audio` | checks | cpal 0.18's wasm host is WebAudio. `std::thread::spawn` in the null mixer and in `sfx.rs` predecode compiles and panics when called on this target. |
| `nf-net` | checks | `std::net::UdpSocket` compiles. The calls fail at runtime; there is no UDP in the browser. |
| `nf-view` | checks | winit's wasm backend typechecks. Two `WaitUntil` calls in the launcher use `web_time::Instant` on wasm only. The page does not run this loop. |
| `nf-extract` | checks | The disc CLI. It still expects a filesystem path. |
| `nf-android` | not a default member | JNI. Unrelated to the browser. |

`std::fs` and `std::net` exist on this target and return errors. `std::thread::spawn`
exists and panics until the binary is built for wasm threads (atomics, bulk memory,
shared memory) and the page is cross-origin isolated.

## Blockers

Effort is how much of the port has to change, not a schedule. Small: a seam in one
crate. Medium: a new browser I/O path around code that already exists. Large: the
native shell or a protocol that has no browser equivalent.

| Area | Why it is not in this build | Browser approach | Effort |
|---|---|---|---|
| Window and frame loop (`nf-view`, winit) | The crate typechecks, including winit's wasm backend. The playable loop is still that winit app (input, surface, sim tick, present). The page runs `nf-web` instead. | Keep the worker + `requestAnimationFrame` loop. Move `nf-view`'s renderer onto the device `nf-web` already creates. Input is `KeyboardEvent` / `MouseEvent` / `Gamepad`, posted into the worker. | Large |
| Disc image | `IsoImage::open` and the CLI read a filesystem path. The file is about 2.4 GB and must not be committed. | Same shape as Halo's ISO import, with our reader instead of extract-xiso (that tool is Xbox). `<input type="file">` or the File System Access API, copy into OPFS (private origin storage), then `IsoImage::new` over a `Read + Seek` wrapper on the OPFS file. Optional later: HTTP range reads of a file the user hosts, the way Halo streams maps. | Medium |
| Saves and settings | `Profile::save_to_dir` / `load_file` and `Progress::save_to_file` use `std::fs`. | OPFS files next to the disc. The bytes (`encode` / `encode_save`) stay as they are. | Small |
| Audio | The mixer is software and already sits behind cpal. cpal's wasm backend is WebAudio, and it typechecks. The null-mixer thread and the predecode thread panic if reached. | Construct the cpal host from the page (a user gesture is required to start audio). Replace the two `thread::spawn`s with a one-shot task or, if the predecode must stay parallel, wasm threads. Halo's separate `audio-worklet.js` is the model if cpal's host is not enough. | Medium |
| Threads | Not enabled. `nf-game` does not spawn any. `nf-view` and `nf-audio` do (`async_load`, the launcher, the mixer). | `wasm32-unknown-unknown` with `+atomics,+bulk-memory` and a shared-memory wasm-bindgen build. The page must be cross-origin isolated; `web/sw.js` already sends `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp`, and `Cross-Origin-Resource-Policy: same-origin`. wgpu is built here with `fragile-send-sync-non-atomic-wasm`, which must be dropped once real threads exist. | Medium, and only for the call sites that spawn |
| Timers | The native loop is winit's redraw. `nf-game` uses `Instant` in `prof.rs` for optional timing, not for the sim. | `requestAnimationFrame` for draws (in place). Keep the sim at a fixed 60 Hz inside that callback; do not tie the tick rate to the display rate. | Small, once a level is on the worker |
| Gamepad | `gilrs`, optional, native backends. | The Gamepad API. The mapping tables in `nf-game` stay. | Small |
| Net (`nf-net`) | UDP, UPnP, NAT-PMP, and the lobby socket compile and do nothing useful in a browser. Not needed for one local level. | Out of scope for the first level. Later: WebRTC data channels or a websocket relay, with the lockstep session (`session.rs`) kept and `net.rs` replaced. | Large |
| Movies | PCM is played through cpal from `nf-view`. | The same WebAudio output as gameplay audio. The decoder stays in `nf-formats`. | Medium, after audio |
| Launcher UI | Native window (`nf-view::launcher`), Windows-only pieces behind `cfg(windows)`. | `web/` is that shell: pick a disc, show status. It is not a PWA cache yet (no offline shell, no icons). | Medium for the file picker; small for the cache |
| `nf-extract` | Dev CLI. It typechecks and still reads a filesystem path. | Stays a native tool. | None |

`cargo check --target wasm32-unknown-unknown` (the default members) succeeds.
That is typechecking, not a playable browser build: filesystem, UDP, and
`thread::spawn` still fail when called, and the winit loop is not the page.

## Next step toward one on-foot level

1. A `Read + Seek` over an OPFS file, and `IsoImage::new` on a file the user picks.
   No extract-xiso, no committed ISO.
2. Call the existing level load (`nf-game` / the `nf-view` scene builder) on the
   worker and draw with the wgpu device this crate already has. WebGL2 first if the
   WebGPU canvas probe still fails; the readback path is the check that a WebGPU
   device can clear.
3. Fixed 60 Hz tick inside `requestAnimationFrame`. Keyboard into the sim's existing
   actions. Leave audio, threads, and net until the level is on screen.
