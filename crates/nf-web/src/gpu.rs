//! wgpu on a canvas. WebGPU when the page asks for it, otherwise WebGL2.
//!
//! Two presenters:
//! * `start` draws the clear straight to the canvas (an `OffscreenCanvas` in the
//!   worker, or an `HTMLCanvasElement` on the main thread).
//! * `start_readback` draws the clear into a texture, copies the bytes out, and
//!   the page puts them on a 2D canvas. That is the `?present=readback` path.

use crate::{clear_channels, row_stride, unpad_rows};
use futures_channel::oneshot;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{
    CanvasRenderingContext2d, DedicatedWorkerGlobalScope, HtmlCanvasElement, ImageData,
    OffscreenCanvas, Window,
};

fn js_err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

fn log(msg: &str) {
    web_sys::console::log_1(&JsValue::from_str(msg));
}

fn clear() -> wgpu::Color {
    let (r, g, b, a) = clear_channels();
    wgpu::Color { r, g, b, a }
}

fn backend_label(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::BrowserWebGpu => "webgpu",
        wgpu::Backend::Gl => "webgl",
        _ => "other",
    }
}

fn backends_for(name: &str) -> wgpu::Backends {
    if name == "webgpu" {
        wgpu::Backends::BROWSER_WEBGPU
    } else {
        wgpu::Backends::GL
    }
}

fn raf(cb: &Closure<dyn FnMut(f64)>) {
    let global = js_sys::global();
    let f = cb.as_ref();
    // Window and DedicatedWorkerGlobalScope both have requestAnimationFrame.
    // Calling it on the global avoids a failed cast leaving the loop unscheduled.
    if let Ok(win) = global.clone().dyn_into::<Window>() {
        let _ = win.request_animation_frame(f.unchecked_ref());
        return;
    }
    if let Ok(worker) = global.dyn_into::<DedicatedWorkerGlobalScope>() {
        let _ = worker.request_animation_frame(f.unchecked_ref());
        return;
    }
    log("nf-web: requestAnimationFrame is not on this global");
}

thread_local! {
    static RAF_TX: std::cell::RefCell<Option<oneshot::Sender<()>>> = const { std::cell::RefCell::new(None) };
    static RAF_CB: std::cell::RefCell<Option<Closure<dyn FnMut(f64)>>> = const { std::cell::RefCell::new(None) };
}

fn next_frame() -> impl std::future::Future<Output = ()> {
    let (tx, rx) = oneshot::channel();
    RAF_TX.with(|slot| *slot.borrow_mut() = Some(tx));
    RAF_CB.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = Some(Closure::wrap(Box::new(|_t: f64| {
                if let Some(tx) = RAF_TX.with(|s| s.borrow_mut().take()) {
                    let _ = tx.send(());
                }
            }) as Box<dyn FnMut(f64)>));
        }
        if let Some(cb) = slot.borrow().as_ref() {
            raf(cb);
        }
    });
    async move {
        let _ = rx.await;
    }
}

pub(crate) struct Gpu {
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) config: wgpu::SurfaceConfiguration,
    pub(crate) backend: String,
}

pub(crate) enum CanvasKind {
    Html(HtmlCanvasElement),
    Offscreen(OffscreenCanvas),
}

pub(crate) fn kind_of(canvas: JsValue) -> Result<CanvasKind, JsValue> {
    if let Ok(c) = canvas.clone().dyn_into::<OffscreenCanvas>() {
        return Ok(CanvasKind::Offscreen(c));
    }
    if let Ok(c) = canvas.dyn_into::<HtmlCanvasElement>() {
        return Ok(CanvasKind::Html(c));
    }
    Err(js_err(
        "canvas is not an HTMLCanvasElement or OffscreenCanvas",
    ))
}

fn canvas_size(kind: &CanvasKind) -> (u32, u32) {
    let (w, h) = match kind {
        CanvasKind::Html(c) => (c.width(), c.height()),
        CanvasKind::Offscreen(c) => (c.width(), c.height()),
    };
    (w.max(1), h.max(1))
}

impl Gpu {
    pub(crate) async fn open(kind: CanvasKind, backend_name: &str) -> Result<Self, JsValue> {
        let (width, height) = canvas_size(&kind);
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends_for(backend_name);
        let instance = wgpu::Instance::new(desc);
        let target = match kind {
            CanvasKind::Html(c) => wgpu::SurfaceTarget::Canvas(c),
            CanvasKind::Offscreen(c) => wgpu::SurfaceTarget::OffscreenCanvas(c),
        };
        let surface = instance.create_surface(target).map_err(js_err)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .map_err(js_err)?;
        let backend = backend_label(adapter.get_info().backend).to_string();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: wgpu::Features::empty(),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(js_err)?;
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or_else(|| js_err("no surface format"))?;
        if let Some(linear) = caps.formats.iter().copied().find(|f| !f.is_srgb()) {
            config.format = linear;
        }
        surface.configure(&device, &config);
        log(&format!("nf-web: {backend} {width}x{height}"));
        Ok(Self {
            surface,
            device,
            queue,
            config,
            backend,
        })
    }

    pub(crate) fn frame(&self) -> bool {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            other => {
                log(&format!("nf-web: no swapchain image ({other:?})"));
                return false;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nf-web-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
        true
    }
}

fn pump(gpu: Rc<Gpu>) {
    let slot = Rc::new(std::cell::RefCell::new(None::<Closure<dyn FnMut(f64)>>));
    let slot_cb = slot.clone();
    *slot.borrow_mut() = Some(Closure::wrap(Box::new(move |_t: f64| {
        let _ = gpu.frame();
        let guard = slot_cb.borrow();
        if let Some(cb) = guard.as_ref() {
            raf(cb);
        }
    }) as Box<dyn FnMut(f64)>));
    {
        let guard = slot.borrow();
        if let Some(cb) = guard.as_ref() {
            raf(cb);
        }
    }
    // The closure and this `Rc` own each other. The loop runs until the page goes away.
    std::mem::forget(slot);
}

/// Present the clear onto `canvas` (element or offscreen) with `requestAnimationFrame`.
/// `backend` is `"webgpu"` or `"webgl"`, chosen by the page before any context is created.
#[wasm_bindgen]
pub async fn start(canvas: JsValue, backend: &str) -> Result<String, JsValue> {
    console_error_panic_hook::set_once();
    let gpu = Rc::new(Gpu::open(kind_of(canvas)?, backend).await?);
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let drew = gpu.frame();
    if let Some(err) = scope.pop().await {
        return Err(js_err(err));
    }
    if !drew {
        return Err(js_err("the first frame did not get a swapchain image"));
    }
    let name = gpu.backend.clone();
    pump(gpu);
    Ok(name)
}

struct Readback {
    gpu: Gpu,
    texture: wgpu::Texture,
    buf: wgpu::Buffer,
    ctx: CanvasRenderingContext2d,
    width: u32,
    height: u32,
    stride: usize,
}

impl Readback {
    async fn open(canvas: HtmlCanvasElement, backend: &str) -> Result<Self, JsValue> {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let offscreen = OffscreenCanvas::new(width, height)?;
        let gpu = Gpu::open(CanvasKind::Offscreen(offscreen), backend).await?;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nf-web-readback"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = row_stride(width);
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nf-web-readback"),
            size: (stride * height as usize) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let ctx = canvas
            .get_context("2d")?
            .ok_or_else(|| js_err("2d context unavailable"))?
            .dyn_into::<CanvasRenderingContext2d>()
            .map_err(|_| js_err("2d context"))?;
        Ok(Self {
            gpu,
            texture,
            buf,
            ctx,
            width,
            height,
            stride,
        })
    }

    async fn frame(&self) -> Result<String, JsValue> {
        let view = self.texture.create_view(&Default::default());
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        {
            let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nf-web-readback-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.stride as u32),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit([enc.finish()]);
        // WebGPU fires map callbacks from the event loop. WebGL (wgpu-core) needs a poll.
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        let (tx, rx) = oneshot::channel();
        self.buf.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        rx.await
            .map_err(|_| js_err("readback map dropped"))?
            .map_err(js_err)?;
        let packed = {
            let mapped = self.buf.get_mapped_range(..).map_err(js_err)?;
            unpad_rows(&mapped, self.width, self.height, self.stride)
        };
        self.buf.unmap();
        let pixel = format!(
            "{},{},{}",
            packed.first().copied().unwrap_or(0),
            packed.get(1).copied().unwrap_or(0),
            packed.get(2).copied().unwrap_or(0)
        );
        let data = ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(&packed),
            self.width,
            self.height,
        )?;
        self.ctx.put_image_data(&data, 0.0, 0.0)?;
        Ok(pixel)
    }
}

/// Draw the clear into a texture and blit the bytes onto `canvas` with `putImageData`.
/// Returns `"webgl;32,64,96"` (backend, then the first pixel). The loop keeps running.
#[wasm_bindgen]
pub async fn start_readback(canvas: HtmlCanvasElement, backend: &str) -> Result<String, JsValue> {
    console_error_panic_hook::set_once();
    let rb = Rc::new(Readback::open(canvas, backend).await?);
    let pixel = rb.frame().await?;
    let summary = format!("{};{}", rb.gpu.backend, pixel);
    let loop_rb = rb.clone();
    wasm_bindgen_futures::spawn_local(async move {
        loop {
            next_frame().await;
            if loop_rb.frame().await.is_err() {
                break;
            }
        }
    });
    Ok(summary)
}
