# Web port

A browser build of the clear-color shell, a disc image the user imports into
origin-private storage, and one on-foot level drawn from that disc. Loading a
level builds the game's collision world and spawns Bond at the picked start.
The camera is first-person on foot. The frame loop steps Bond at a fixed 60 Hz
and draws the camera between those ticks. N toggles free-fly, which also
shows Bond's bind-pose body (skin `0x05000007`). No game bytes are in the repo.
`nf-web` is not a default workspace member, so a normal `cargo build` still produces
the native app and not the browser crate. The page calls `nf_view::foot` (`Bond`,
`CollisionWorld::build`, `pick_start`, `Play::frame`). The launcher's
`ControlFlow::WaitUntil` clock is still `web_time::Instant` on wasm.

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

What you should see first is a full-window clear, RGB 32, 64, 96, and a panel
that imports a disc image. After the copy, the panel lists the ISO 9660 root
and the text of `SYSTEM.CNF`.

Load level then draws one on-foot archive on that same canvas. The default is
`07000005` (The Exchange, part 1, the castle approach): it is the port's test
level (`docs/systems/levels.md`), the archive is 10,602,496 bytes, and the
static world is 160,328 vertices. Later story levels are in the same list.
Driving archives are not. Click the view to capture the mouse. WASD walks and
strafes, the mouse looks, Space jumps, Ctrl crouches. N toggles free-fly:
WASD then flies, Space and Ctrl move up and down, Shift is faster. The eye
starts at Bond's head (`Bond::head`: the stood feet plus
`(0, 0.7 − crouch drop, 0)`). The panel lists that spawn (feet, yaw, the
placed position, the start index and gate), the static triangle and plane
counts, whether skin `0x05000007` loaded, a live readout (mode, position,
yaw, pitch, grounded or airborne, crouched), and a ground probe under the
view camera. Guards, weapons, and other skinned actors are not drawn.
WebGL2 keeps the clear and the panel says the level needs WebGPU.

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
That matches Halo's worker presenter. The page thread copies the disc (the worker
does the copy only when `createWritable` is missing) and the same worker reads it
back through a sync access handle. `?present=readback` matches Halo's pixel
presenter (`?present=readback` there copies a bottom-up WebGL buffer). Ours copies
an `Rgba8Unorm` texture, 256-byte row padding stripped by `unpad_rows`, and draws
top-down `ImageData`.

Rendering from the worker does not need threads or SharedArrayBuffer. The service
worker still sets the isolation headers now, so turning threads on later does not
require a hosting change.

## Disc import

The panel takes a file (`<input type="file">`, or a drop anywhere on the page).
The bytes are copied into OPFS as `nightfire.iso` in 8 MiB chunks. The image is
never held in one array. `nightfire.json` is written only after that copy
finishes, and it records the original name and size, not the disc. A later visit
offers that file when the stored size matches. A mismatch is an unfinished copy
and is not opened.

Two write paths:

- `FileSystemFileHandle.createWritable`, on the page thread, when the browser has
  it. The writable swaps the file in on `close`, so a failed copy leaves the
  previous import. Chrome and Firefox have had it for years. Safari gained it in
  Safari 26 (*sourced:* <https://progressivewebapps.com/caching/opfs/>).
- Otherwise the `File` is posted to the worker and written with
  `FileSystemSyncAccessHandle.write`, to `nightfire.iso.incoming`, then moved
  over `nightfire.iso`. That is the path on Safari 15.2 through 18, which have
  OPFS and no `createWritable` (*sourced:* the same page). `?write=sync` forces
  it, including in Chrome, so the fallback can be checked without Safari.

Reads stay in the worker. `createSyncAccessHandle` is dedicated-worker only in
every browser (*sourced:* <https://developer.mozilla.org/en-US/docs/Web/API/FileSystemFileHandle/createSyncAccessHandle>,
<https://webkit.org/blog/12257/the-file-system-access-api-with-origin-private-file-system/>).
`nf-web` implements `Read + Seek` on that handle (`read` with `{ at }`) and passes
it to `nf_formats::iso9660::IsoImage::new`, the reader a native `IsoImage::open`
uses. The page lists the root directory and the bytes of `/SYSTEM.CNF`, and
parses the `BOOT2` line. Opening an image reads directory records plus that one
small file, not the rest of the disc. The listing closes the handle, so Replace
can take the lock. One tab at a time while a handle or a writable is open.

Load level opens the handle again and keeps it for the session. It reads
`ACTION.ELF` (the `FileList` index, about 2.3 MB on this disc) and the one
named FILES.BIN entry (`nf_formats::disc::read_files_bin_named`). The rest of
FILES.BIN, 764,086,272 bytes, is not read. The archive is parsed with
`Level::parse` and built with `Scene::build` at `cels_only`, with no skeletons
and no drone context, so skinned actors are skipped. The scene's CPU copies
are dropped after the GPU upload. Replace closes the handle before the next
copy. `?present=readback` and `?present=direct` still only clear: the level
is the worker canvas.

`read` / `write` / `getSize` have to return numbers. A Promise is refused: a
synchronous `Read` cannot wait on it. Safari 15.2's first OPFS did that
(*sourced:* <https://github.com/mdn/browser-compat-data/issues/18512>; the WebKit
post above describes the methods as synchronous, which is what current Safari,
Chrome, and Firefox do). This port was not run on Safari. *Measured* in headless
Chrome 157: the `createWritable` copy and `?write=sync` both import a synthetic
image, list its root, and parse `SYSTEM.CNF`. A reload offers the saved file, and
the clear still reports `worker webgl`.

OPFS is private to the origin. `web/serve.py` binds `127.0.0.1`, a secure context.
A page opened from a LAN address is not, and `getDirectory` fails there. Nothing
from the disc is uploaded. `*.iso` stays gitignored. `?present=readback` and
`?present=direct` still draw on the main thread; the disc read stays in the
worker, because that is the only place the sync handle exists.

## What compiles

| Crate | wasm32-unknown-unknown | Notes |
|---|---|---|
| `nf-web` | builds | The canvas shell, the OPFS disc read, the static level view, and Bond on foot at 60 Hz. Not a default member. On wasm it links `nf-view`. |
| `nf-formats` | checks | Pure readers. `IsoImage::new` takes `Read + Seek`. `IsoImage::open` uses `std::fs`. |
| `nf-game` | checks | The sim. No `thread::spawn`. Save/load helpers call `std::fs` (`profile.rs`, `progress.rs`). |
| `nf-audio` | checks | cpal 0.18's wasm host is WebAudio. `std::thread::spawn` in the null mixer and in `sfx.rs` predecode compiles and panics when called on this target. |
| `nf-net` | checks | `std::net::UdpSocket` compiles. The calls fail at runtime; there is no UDP in the browser. |
| `nf-view` | checks, and the wasm `nf-web` build links it | winit's wasm backend typechecks. The page does not run that loop. It calls `fly::scene_from_level`, `foot::OnFoot::from_level`, `foot::Play::frame`, and `Renderer`. |
| `nf-extract` | checks | The disc CLI. It still expects a filesystem path. |
| `nf-android` | not a default member | JNI. Unrelated to the browser. |

`std::fs` and `std::net` exist on this target and return errors. `std::thread::spawn`
exists and panics until the binary is built for wasm threads (atomics, bulk memory,
shared memory) and the page is cross-origin isolated.

## Blockers

Effort is how much of the port has to change, not a schedule. Small: a seam in one
crate. Medium: a new browser I/O path around code that already exists. Large: the
native shell or a protocol that has no browser equivalent.

| Area | Where it stands | Browser approach | Effort |
|---|---|---|---|
| Window and frame loop (`nf-view`, winit) | The level view does not run the winit loop. The worker's `requestAnimationFrame` calls `Play::frame` and `Renderer::render` on the device `nf-web` creates. Keyboard and mouse are posted in from the page. The load spawns Bond; the frame loop ticks him at 60 Hz and draws the camera between the last two eye poses. Free-fly shows his bind-pose body. | Keep the tick on that callback; do not tie it to the display rate. | Walking, interpolation, the live readout, and the debug body are in; the Gamepad API is next |
| Disc image | Import, `IsoImage::new`, and one archive read are in. The level path keeps the sync handle open and reads that archive only. | Optional later: HTTP range reads of a file the user hosts, the way Halo streams maps. | The static level is in; streaming a hosted image is later |
| Saves and settings | `Profile::save_to_dir` / `load_file` and `Progress::save_to_file` use `std::fs`. | OPFS files next to the disc. The bytes (`encode` / `encode_save`) stay as they are. | Small |
| Audio | The mixer is software and already sits behind cpal. cpal's wasm backend is WebAudio, and it typechecks. The null-mixer thread and the predecode thread panic if reached. | Construct the cpal host from the page (a user gesture is required to start audio). Replace the two `thread::spawn`s with a one-shot task or, if the predecode must stay parallel, wasm threads. Halo's separate `audio-worklet.js` is the model if cpal's host is not enough. | Medium |
| Threads | Not enabled. `nf-game` does not spawn any. `nf-view` and `nf-audio` do (`async_load`, the launcher, the mixer). | `wasm32-unknown-unknown` with `+atomics,+bulk-memory` and a shared-memory wasm-bindgen build. The page must be cross-origin isolated; `web/sw.js` already sends `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp`, and `Cross-Origin-Resource-Policy: same-origin`. wgpu is built here with `fragile-send-sync-non-atomic-wasm`, which must be dropped once real threads exist. | Medium, and only for the call sites that spawn |
| Timers | The walk draws from the worker's `requestAnimationFrame`. `Play::frame` takes `dt` from that timestamp (`performance.now` via the worker). `nf-game` uses `Instant` in `prof.rs` for optional timing, not for the sim. | Keep the sim at a fixed 60 Hz inside that callback; do not tie the tick rate to the display rate. | Small |
| Gamepad | `gilrs`, optional, native backends. | The Gamepad API. The mapping tables in `nf-game` stay. | Small |
| Net (`nf-net`) | UDP, UPnP, NAT-PMP, and the lobby socket compile and do nothing useful in a browser. Not needed for one local level. | Out of scope for the first level. Later: WebRTC data channels or a websocket relay, with the lockstep session (`session.rs`) kept and `net.rs` replaced. | Large |
| Movies | PCM is played through cpal from `nf-view`. | The same WebAudio output as gameplay audio. The decoder stays in `nf-formats`. | Medium, after audio |
| Launcher UI | Native window (`nf-view::launcher`), Windows-only pieces behind `cfg(windows)`. | `web/` is that shell: it picks a disc, copies it, and lists the root. It is not a PWA cache yet (no offline shell, no icons). | Small for the cache |
| `nf-extract` | Dev CLI. It typechecks and still reads a filesystem path. | Stays a native tool. | None |

`cargo check --target wasm32-unknown-unknown` (the default members) succeeds.
That is typechecking, not a playable browser build: filesystem, UDP, and
`thread::spawn` still fail when called, and the winit loop is not the page.

## Level view

`07000005` is the default because the native viewer is exercised on it and the
archive is one of the smaller story levels that still has a full static world.
`Scene::build` is the same static-cel path as the viewer without `--all`.
Skinned meshes need skeletons; this load passes none, so those actors are
skipped instead of drawing in a bind pose. After that build the fly path
appends Bond's skin `0x05000007` main meshes as one bind-pose Character
(`Scene::append_bind_pose_skin`). A missing skin, skeleton, or mesh leaves
the static scene unchanged and the load summary says the skin is absent.

After the GPU upload the archive's CPU scene is dropped and
`nf_view::foot::OnFoot::from_level` builds the collision world from the same
`Level`. That is `CollisionWorld::build` (the unscoped static set
`level.instances(true)` feeds the native actor queries when `Bond::cel` is
`None`). The cel-scope buckets the full sim builds inside `Scene::build` need
a drone context; this load passes none, the same as the static fly view.
`OnFoot::tick` is `Bond::tick` against that world. `Play::frame` calls it.

The spawn is the cold load. Channels are all off (there is no save; the
profile helpers use `std::fs`, which this page does not call). `pick_start`
takes the first kind-1 start whose gate is 0 or whose channel is on, so
07000005's gate-0 plate wins over the gate-0x1D truck reload
(`docs/levels/07000005.md`, `docs/systems/player-starts.md`). `Bond::stand_at`
sets the feet to the floor under the placement plus 1.1, then
`arm_spawn_settle` arms the four-tick hold the next tick will consume.
`Player_Init`'s p3 cases are included: p3 == 2 zeroes gravity and starts
substate 8, p3 == 3 starts crouched with the 0.45 eye drop. With no kind-1
start the native fallback stands at the Player1 placement and does not arm
the settle. The camera is seeded from `OnFoot::eye_pose` and then follows
that pose. That pose is `Bond::head` and the sim pitch times π/2 (viewer
radians; the sim stores pitch in units of π/2). At a normal spawn the pitch
is 0. `Play` keeps the previous tick's eye and the current tick's eye.
Each on-foot frame draws `lerp_eye` of those two poses by the 60 Hz
accumulator's remainder `alpha` in `[0, 1)`: position and pitch linear, yaw
on the short arc (`lerp_yaw`) so a turn across ±π does not spin. Spawn and
free-fly return set previous = current, so the first drawn frame does not
smear. Free-fly still moves the camera every rendered frame.

The worker's `requestAnimationFrame` timestamp is the frame clock. `Play`
accumulates `dt * 60` with `ticks_for_frame` (cap 4; capped ticks are
dropped) and runs that many `OnFoot::tick`s. WASD is full-deflection
forward/strafe. Mouse deltas accumulate through `mouse_look_add` and land
on the next tick. Space and Ctrl are press edges for jump and crouch
(toggle, the game's default). N is a press edge that toggles free-fly.
Free-fly keeps the previous fly speeds (8 units/s, 40 with Shift, Space
and Ctrl up and down). Returning from free-fly stands Bond at the camera,
matching the native viewer's N key. While free-fly is on, the debug body
is drawn at `Bond::pos` (`obj+0x30`, the root) with
`object_matrix([0, yaw, 0], pos)`, the same placement the native viewer
uses for Bond on the wire. First-person on foot parks that character at
the palette FAR slot so the mesh never clips the eye.

The live readout is mode (on foot or free-fly), the view camera's position,
yaw and pitch, and while on foot whether Bond is grounded or airborne and
whether he is crouched. The ground line is `CollisionWorld::floor_below`
from the view camera, depth 64. The same query, depth 10 from a point one
unit above the placement, is what `stand_at` uses. The worker posts that
block every rendered frame. The string is short; the ground probe is one
downward ray.

Two open questions stay open. U-023: the yaw is the placement's rotation[1],
and the start facing against PCSX2 is still unconfirmed. U-037: the root
height and the 0.1 hover band are the port's existing model; this page does
not re-measure them. The stood feet start at floor + 1.1; the first ticks
run the spawn settle.

Load timing and `Scene::build`'s phase clock use `web_time::Instant`.
`std::time::Instant::now` panics on `wasm32-unknown-unknown` (`time not
implemented on this platform`). `web_time` reads `globalThis.performance`,
which a worker has. The same replacement covers the other crates the wasm
build links. `std::thread::sleep` and `spawn` in that code go through
`nf_formats::host` or sit behind `cfg(not(target_arch = "wasm32"))`. A panic
in the worker stops the frame loop and the page shows the message; input is
a separate `RefCell` from the world, so a borrowed world cell does not make
the next input call trap.

The draw is `nf_view::gpu::Renderer` on the worker's `OffscreenCanvas`. WebGPU
is required. The shader keeps the frame uniforms, the skin palette, and the
morph weights in storage buffers, and WebGL2 has no storage buffers. A second
shader that packs those into uniforms was not written. Texture uploads on wasm
pad each row out to 256 bytes (`pad_rows_256`); the texels are unchanged, and
the native upload stays packed. RGBA8 and `Depth32Float` are the formats the
renderer already uses. Vertex and storage sizes are checked against the
device limits before the upload.

A debug wasm of this crate is 125,776,861 bytes and a release wasm is
7,461,028 bytes (*measured* here, rustc 1.100.1, no wasm-opt). The
interpolation slice was 125,599,183 and 7,435,325. The debug body adds
the skin append and a per-frame palette upload; the size stays in that
band. The size is the renderer and the scene builder.
`./web/build.sh --release` is the build to open. CI compiles the debug
build.

The panel prints the entry size against the FILES.BIN size, the ACTION.ELF
size, the read / scene / collision / GPU times, the retained vertex and
texture bytes, whether skin `0x05000007` loaded (vertex and triangle counts,
or absent), then the Bond block from `OnFoot::report`. Chrome also appends
`js heap` when `performance.memory` exists. A second block under the listing
is the live readout and the ground under the camera.

What this environment could check without a disc: the wasm crate builds, the
fly-camera step matches the viewer's speeds, a synthetic floor makes
`pick_start` / `stand_at` / `floor_below` agree (and an empty world does not),
one zero-input `OnFoot::tick` counts the spawn hold down, `Play::frame` runs
one tick per 1/60 s and caps a 0.2 s frame at 4, W walks, Space jumps, Ctrl
crouches, mouse look turns Bond, and N toggles free-fly (each with a sister
that fails the other way), `lerp_eye` at alpha 0, 0.5 and near 1, yaw wrap
across ±π, snap on spawn and free-fly return, the live readout text, the
debug body hidden on foot and visible in free-fly, the bind-pose matrix
from Bond's root and yaw, a missing skin `0x05000007` reported absent, a
synthetic image reads one FILES.BIN entry and does not read the other, and
a short texture row pads to 256. `web_foot_live`
is the 07000005 check (gate 0, placed near (104.95, 25.12, 108.83), yaw near
−2.15, eye 0.7 above the feet, plane count equal to the triangle count) and
it returns immediately when `NF_ISO` is unset. There is no ISO here, so the
castle pixels were not compared to the native viewer and the collision-build
time for that archive was not measured. Load, scene, and GPU times need a
disc and a GPU; this check reports the wasm file size only.
A headless WebGPU canvas on this machine has also stayed blank even when a
texture readback is the right colour (see the clear-color notes above).
`?backend=webgpu` skips the 8×8 probe if that probe sends a real Chrome to
WebGL2.

## Manual test

macOS, Chrome. wasm-bindgen-cli 0.2.129, the `wasm-bindgen` version in
`Cargo.lock`.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129
./web/build.sh --release
python3 web/serve.py 8080
```

Open `http://127.0.0.1:8080/` (not a LAN address: OPFS needs a secure
context, and `serve.py` binds `127.0.0.1`). Import the NTSC-U disc if it is
not already stored. Choose `07000005` and Load level. The panel should report
an entry of 10,602,496 bytes out of FILES.BIN's 764,086,272, then the castle
approach. The Bond block should show a gate of `0x0`, a placed position near
(104.95, 25.12, 108.83), and a yaw near −2.15. The feet y is the floor under
that point plus 1.1, and the eye is 0.7 above the feet. `collision loaded`
should name a non-zero triangle count and the same plane count. `ground under
eye` should sit about 1.1 below the feet. The view opens at that eye. Click
the canvas. WASD walks and strafes, the mouse looks, Space jumps, Ctrl
crouches. Movement and turning should look smooth at the display refresh
rate, including a turn across ±π with no 360-degree yaw spin. Walls and
floors stop him. The live readout should show `on foot`, the camera
position, yaw and pitch, `grounded` or `airborne`, and `standing` or
`crouched`, and those lines should change as you walk, jump, and crouch.
The `ground under camera` line follows the eye and reads `none` when the
ray misses. N toggles free-fly: the readout switches to `free-fly`, WASD
then flies through the world, Space and Ctrl move up and down, Shift is
faster. The first-person view stays clear while walking. Pressing N and
flying back shows Bond's bind-pose body standing where you left him,
facing your yaw. N again hides it and returns to on foot at the camera
with no warp smear. Walking to a new spot and pressing N shows the body
at the new spot. The load summary should say `bond skin 0x05000007 loaded`
with a vertex and triangle count, or `absent` if that skin is missing.
`?level=07000009` pre-selects Night Shift. `?backend=webgl` should keep
the blue clear and explain that the level needs WebGPU. Replace still has
to work after a level, because the handle is closed first.

## Next step

The Gamepad API. Still no audio, net, weapons, or skeletal animation of
the debug body. The static draw, the OPFS reader, the spawn, this walk,
the interpolated camera, the live readout, and the bind-pose body stay.
