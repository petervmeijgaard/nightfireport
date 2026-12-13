//! The worker's canvas: a clear until a level is loaded, then the static world
//! with a free-fly camera. The load also builds the collision world and spawns
//! Bond; the camera starts at his eye and Bond is not stepped.
//!
//! WebGL2 stays on the clear. The level shader uses storage buffers, and this
//! build does not carry a second renderer for that backend.
//!
//! `std::time::Instant::now` panics on this target. Load timing uses
//! `web_time::Instant`, which reads `globalThis.performance` (the worker, not
//! `window`). Input lives in its own `RefCell`, so a panic while the world
//! cell is borrowed does not make the next `set_input` trap as well. The
//! worker still stops its frame loop on the first panic.

use crate::fly::{self, FlyCam};
use crate::gpu::{self, Gpu};
use crate::opfs::OpfsFile;
use nf_formats::disc::read_files_bin_named;
use nf_formats::iso9660::IsoImage;
use nf_view::gpu::HudFrame;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use web_sys::FileSystemSyncAccessHandle;

fn js_err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

struct FlyView {
    renderer: nf_view::gpu::Renderer,
    cam: nf_view::Camera,
    fly: FlyCam,
    /// Spawned player and the static collision world. The frame loop does not
    /// tick this. [`Session::readout`] probes it.
    foot: nf_view::foot::OnFoot,
    mirror: bool,
    ticks: f64,
}

struct World {
    gpu: Gpu,
    depth: wgpu::TextureView,
    disc: Option<IsoImage<OpfsFile>>,
    view: Option<FlyView>,
}

struct Input {
    keys: u32,
    dx: f32,
    dy: f32,
    last_ms: f64,
}

#[wasm_bindgen]
pub struct Session {
    world: RefCell<World>,
    input: RefCell<Input>,
}

#[wasm_bindgen]
impl Session {
    pub fn backend(&self) -> String {
        self.world.borrow().gpu.backend.clone()
    }

    /// Take the sync handle for the rest of the session. Dropping the previous
    /// disc closes its handle.
    pub fn attach_disc(&self, handle: FileSystemSyncAccessHandle) -> Result<(), JsValue> {
        let file = OpfsFile::open(handle).map_err(js_err)?;
        let iso = IsoImage::new(file).map_err(js_err)?;
        self.world.borrow_mut().disc = Some(iso);
        Ok(())
    }

    pub fn close_disc(&self) {
        let mut world = self.world.borrow_mut();
        world.disc = None;
        world.view = None;
    }

    /// Read one archive out of FILES.BIN and upload the static world.
    /// The disc is taken out of the world cell for the read, so that read
    /// (which calls into JS) does not hold the cell. The archive bytes are
    /// dropped once the scene exists, and the scene's CPU copies are dropped
    /// once the GPU buffers exist.
    pub fn load_level(&self, name: &str) -> Result<String, JsValue> {
        let name = if name.trim().is_empty() {
            fly::DEFAULT_LEVEL
        } else {
            name
        };
        {
            let world = self.world.borrow();
            if world.gpu.backend != "webgpu" {
                return Err(js_err(fly::WEBGPU_REQUIRED));
            }
        }
        let disc = {
            let mut world = self.world.borrow_mut();
            world.disc.take().ok_or_else(|| js_err("no disc open"))?
        };
        let built = (|| {
            let t0 = web_time::Instant::now();
            let loaded = read_files_bin_named(&disc, name).map_err(js_err)?;
            let read_s = t0.elapsed().as_secs_f64();
            let level = nf_view::fly::parse_level(&loaded.bytes).map_err(js_err)?;
            let level_name = loaded.name.clone();
            let entry_bytes = loaded.entry_bytes;
            let files_bin_bytes = loaded.files_bin_bytes;
            let index_bytes = loaded.index_bytes;
            drop(loaded);
            let t1 = web_time::Instant::now();
            let scene = nf_view::fly::scene_from_level(&level);
            let scene_s = t1.elapsed().as_secs_f64();
            let limits = self.world.borrow().gpu.device.limits();
            let vbytes = scene.vertices.len() * std::mem::size_of::<nf_view::scene::Vertex>();
            if vbytes as u64 > limits.max_buffer_size {
                return Err(js_err(format!(
                    "vertex buffer is {vbytes} bytes; this device allows {}",
                    limits.max_buffer_size
                )));
            }
            let ubytes = 256usize * (scene.materials.len() + 2);
            if ubytes as u64 > limits.max_storage_buffer_binding_size {
                return Err(js_err(format!(
                    "frame storage is {ubytes} bytes; this device allows {}",
                    limits.max_storage_buffer_binding_size
                )));
            }
            let max_tex = limits.max_texture_dimension_2d;
            if let Some(t) = scene
                .textures
                .iter()
                .find(|t| t.width > max_tex || t.height > max_tex)
            {
                return Err(js_err(format!(
                    "a texture is {}x{}, above this device's {max_tex}",
                    t.width, t.height
                )));
            }
            let text = nf_view::fly::summary(&scene);
            let player1 = scene.start;
            let mut cam = nf_view::fly::camera(&scene);
            let mirror = scene.mirror_x;
            self.world.borrow_mut().view = None;
            let t2 = web_time::Instant::now();
            let renderer = {
                let world = self.world.borrow();
                nf_view::gpu::Renderer::new(
                    &world.gpu.device,
                    &world.gpu.queue,
                    world.gpu.config.format,
                    &scene,
                    false,
                    false,
                )
            };
            let gpu_s = t2.elapsed().as_secs_f64();
            drop(scene);
            let t3 = web_time::Instant::now();
            let foot = nf_view::foot::OnFoot::from_level(&level, player1);
            let collision_s = t3.elapsed().as_secs_f64();
            drop(level);
            let eye = foot.eye_pose();
            let ground = eye.and_then(|e| foot.ground_below(e.pos));
            if let Some(eye) = eye {
                cam.pos.x = eye.pos[0];
                cam.pos.y = eye.pos[1];
                cam.pos.z = eye.pos[2];
                cam.yaw = eye.yaw;
                cam.pitch = eye.pitch;
            }
            let fly = FlyCam {
                pos: [cam.pos.x, cam.pos.y, cam.pos.z],
                yaw: cam.yaw,
                pitch: cam.pitch,
            };
            let bond_text = foot.report(ground);
            self.world.borrow_mut().view = Some(FlyView {
                renderer,
                cam,
                fly,
                foot,
                mirror,
                ticks: 0.0,
            });
            Ok(format!(
                "level {}\nFILES.BIN entry {} bytes of {}\nACTION.ELF {} bytes (the file index)\nread {read_s:.2}s\nscene {scene_s:.2}s\ncollision {collision_s:.2}s\ngpu upload {gpu_s:.2}s\n{text}\n{bond_text}",
                level_name, entry_bytes, files_bin_bytes, index_bytes
            ))
        })();
        self.world.borrow_mut().disc = Some(disc);
        built
    }

    pub fn resize(&self, width: u32, height: u32) {
        let mut world = self.world.borrow_mut();
        let width = width.max(1);
        let height = height.max(1);
        world.gpu.config.width = width;
        world.gpu.config.height = height;
        world.gpu.surface.configure(&world.gpu.device, &world.gpu.config);
        world.depth = nf_view::gpu::depth_view(&world.gpu.device, width, height);
    }

    /// Free-fly camera position and the ground straight under it. Empty until
    /// a level is loaded. The page polls this; it does not step Bond.
    pub fn readout(&self) -> String {
        let world = self.world.borrow();
        let Some(view) = world.view.as_ref() else {
            return String::new();
        };
        let ground = view.foot.ground_below(view.fly.pos);
        nf_view::foot::live_line(view.fly.pos, ground)
    }

    /// `keys` replaces the held set. Mouse deltas add until the next frame.
    /// This cell is not the one `load_level` borrows.
    pub fn set_input(&self, keys: u32, dx: f32, dy: f32) {
        let mut input = self.input.borrow_mut();
        input.keys = keys;
        input.dx += dx;
        input.dy += dy;
    }

    pub fn frame(&self, time_ms: f64) {
        let (dt, keys, dx, dy) = {
            let mut input = self.input.borrow_mut();
            let dt = if input.last_ms == 0.0 {
                0.0
            } else {
                ((time_ms - input.last_ms) / 1000.0).clamp(0.0, 0.1) as f32
            };
            input.last_ms = time_ms;
            let keys = input.keys;
            let dx = std::mem::take(&mut input.dx);
            let dy = std::mem::take(&mut input.dy);
            (dt, keys, dx, dy)
        };
        let mut world = self.world.borrow_mut();
        let Some(mut view) = world.view.take() else {
            let _ = world.gpu.frame();
            return;
        };
        // Bond stays at the spawn. The next step accumulates `dt` to a fixed
        // 1/60 s, calls `view.foot.tick` with the game's `Input`, and copies
        // `view.foot.eye_pose()` into `view.cam` instead of `view.fly`.
        fly::step(&mut view.fly, keys, dx, dy, dt);
        view.cam.pos.x = view.fly.pos[0];
        view.cam.pos.y = view.fly.pos[1];
        view.cam.pos.z = view.fly.pos[2];
        view.cam.yaw = view.fly.yaw;
        view.cam.pitch = view.fly.pitch;
        view.ticks += f64::from(dt) * 60.0;
        let aspect = world.gpu.config.width as f32 / world.gpu.config.height.max(1) as f32;
        let (vp, vp_rot) = view.cam.view_proj_for(aspect, view.mirror);
        let eye = [view.cam.pos.x, view.cam.pos.y, view.cam.pos.z];
        let ticks = view.ticks as u32;
        let swap = match world.gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                world
                    .gpu
                    .surface
                    .configure(&world.gpu.device, &world.gpu.config);
                world.depth = nf_view::gpu::depth_view(
                    &world.gpu.device,
                    world.gpu.config.width,
                    world.gpu.config.height,
                );
                world.view = Some(view);
                return;
            }
            other => {
                web_sys::console::log_1(&JsValue::from_str(&format!(
                    "nf-web: no swapchain image ({other:?})"
                )));
                world.view = Some(view);
                return;
            }
        };
        let target = swap.texture.create_view(&Default::default());
        let hud = HudFrame::default();
        let enc = view.renderer.render(
            &world.gpu.device,
            &world.gpu.queue,
            &target,
            &world.depth,
            vp,
            vp_rot,
            eye,
            ticks,
            &[],
            &hud,
            None,
            None,
        );
        world.gpu.queue.submit([enc.finish()]);
        world.gpu.queue.present(swap);
        world.view = Some(view);
    }
}

/// `performance.now()` from this global. Panics if the clock is missing, which
/// is the failure a headless probe should see instead of a later load.
#[wasm_bindgen]
pub fn probe_clock() -> f64 {
    let start = web_time::Instant::now();
    start.elapsed().as_secs_f64() * 1000.0
}

/// Open the canvas device. The loop is the worker's `requestAnimationFrame`,
/// which calls [`Session::frame`].
#[wasm_bindgen]
pub async fn create_session(canvas: JsValue, backend: &str) -> Result<Session, JsValue> {
    console_error_panic_hook::set_once();
    let gpu = Gpu::open(gpu::kind_of(canvas)?, backend).await?;
    gpu.device.on_uncaptured_error(std::sync::Arc::new(|err| {
        web_sys::console::error_1(&JsValue::from_str(&format!("GPU error: {err}")));
    }));
    let depth = nf_view::gpu::depth_view(&gpu.device, gpu.config.width, gpu.config.height);
    Ok(Session {
        world: RefCell::new(World {
            gpu,
            depth,
            disc: None,
            view: None,
        }),
        input: RefCell::new(Input {
            keys: 0,
            dx: 0.0,
            dy: 0.0,
            last_ms: 0.0,
        }),
    })
}
