//! Optional read-only draft experiment. Retain egui's layout and interaction.
//! Only replace its own text shape once Bevy has prepared the GPU target.
mod emoji;
mod glyphs;
use bevy::{
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        render_asset::RenderAssets,
        render_resource::{TextureFormat, TextureUsages},
        renderer::{RenderDevice, RenderQueue},
        texture::GpuImage,
    },
};
use bevy_egui::{EguiContexts, EguiTextureHandle};
use egui::{Color32, Pos2, Rect, Shape};
#[cfg(feature = "vello-timings")]
use std::sync::atomic::AtomicBool;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicU8, Ordering},
};
use std::time::Instant;

const PENDING: u8 = 0;
const READY: u8 = 1;
const FAILED: u8 = 2;
const MISSING: u8 = 3;

#[derive(Clone)]
struct Request {
    galley: Arc<egui::Galley>,
    layer: egui::LayerId,
    bounds: Rect,
    origin: Pos2,
    color: Color32,
    background: Color32,
    selection: Option<egui::text::CCursorRange>,
}

fn key() -> egui::Id {
    egui::Id::new("qt-draft-vello")
}

fn enabled(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| {
        *data.get_temp_mut_or_insert_with(key(), || {
            std::env::var("QT_PREVIEW_BACKEND").as_deref() == Ok("vello")
        })
    })
}

pub fn picker(ui: &mut egui::Ui) {
    let current = enabled(ui.ctx());
    let reason = ui.data(|data| data.get_temp::<&'static str>(key()));
    let content_reason = ui.data(|data| data.get_temp::<ContentFallback>(key()));
    let button = ui.small_button(if reason.is_some() {
        "Retry Vello"
    } else if content_reason.is_some() {
        "egui"
    } else if current {
        "Vello"
    } else {
        "egui"
    });
    if button
        .on_hover_text(
            reason
                .or(content_reason.map(|r| r.0))
                .unwrap_or(if current {
                    "Use egui for this preview"
                } else {
                    "Try Vello in this preview"
                }),
        )
        .clicked()
    {
        #[cfg(feature = "vello-timings")]
        if reason.is_some() && std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
            eprintln!("qt-vello-retry");
        }
        ui.data_mut(|data| {
            data.insert_temp(key(), !current);
            data.remove::<&'static str>(key());
            data.remove::<ContentFallback>(key());
        });
    }
}

pub fn request(ui: &egui::Ui, edit: &egui::text_edit::TextEditOutput, rect: Rect) {
    if !enabled(ui.ctx()) {
        return;
    }
    let request = Request {
        galley: edit.galley.clone(),
        layer: ui.layer_id(),
        bounds: rect
            .intersect(edit.text_clip_rect)
            .intersect(ui.clip_rect()),
        origin: edit.galley_pos - egui::vec2(edit.galley.rect.left(), 0.),
        color: ui.visuals().text_color(),
        background: ui.visuals().panel_fill,
        selection: edit
            .cursor_range
            .filter(|range| !range.is_empty() && edit.response.has_focus()),
    };
    ui.ctx().data_mut(|d| d.insert_temp(key(), Some(request)));
}

#[derive(Resource, Default, Clone, ExtractResource)]
#[extract_app(RenderApp)]
struct Submission(Option<Arc<Job>>);
struct Job {
    image: AssetId<Image>,
    scene: vello::Scene,
    background: vello::peniko::Color,
    ctx: egui::Context,
    requested: Instant,
    size: UVec2,
    status: Arc<AtomicU8>,
    #[cfg(feature = "vello-timings")]
    presented: Arc<AtomicBool>,
}

struct CacheKey {
    job: Weak<egui::text::LayoutJob>,
    offset: Pos2,
    scale: f32,
    color: Color32,
    background: Color32,
    selection: Option<egui::text::CCursorRange>,
}

impl CacheKey {
    fn matches(&self, r: &Request, scale: f32) -> bool {
        self.job.ptr_eq(&Arc::downgrade(&r.galley.job))
            && self.offset == r.origin - r.bounds.min.to_vec2()
            && self.scale == scale
            && self.color == r.color
            && self.background == r.background
            && self.selection == r.selection
    }

    fn new(r: &Request, scale: f32) -> Self {
        Self {
            job: Arc::downgrade(&r.galley.job),
            offset: r.origin - r.bounds.min.to_vec2(),
            scale,
            color: r.color,
            background: r.background,
            selection: r.selection,
        }
    }
}

#[derive(Clone, Copy)]
struct ContentFallback(&'static str);

struct Rejected {
    key: CacheKey,
    size: UVec2,
}

struct Target {
    image: Handle<Image>,
    texture: egui::TextureId,
    status: Arc<AtomicU8>,
    #[cfg(feature = "vello-timings")]
    presented: Arc<AtomicBool>,
    size: UVec2,
    last: Option<CacheKey>,
}

#[derive(Default)]
struct State {
    fonts: glyphs::Fonts,
    target: Option<Target>,
    rejected: Option<Rejected>,
}

pub fn install(app: &mut App) {
    app.init_resource::<Submission>()
        .add_plugins(ExtractResourcePlugin::<Submission>::default())
        .add_systems(bevy_egui::EguiPrimaryContextPass, sync.after(crate::draw));
    app.sub_app_mut(RenderApp)
        .add_systems(Render, render.in_set(RenderSystems::PrepareBindGroups));
}

fn release_target(
    contexts: &mut EguiContexts,
    images: &mut Assets<Image>,
    target: &mut Option<Target>,
    submission: &mut Submission,
) {
    submission.0 = None;
    if let Some(target) = target.take() {
        target.status.store(FAILED, Ordering::Release);
        contexts.remove_image(target.image.id());
        let _ = images.remove(target.image.id());
        if std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
            eprintln!(
                "qt-vello-release width={} height={}",
                target.size.x, target.size.y
            );
        }
    }
}

fn fallback(ctx: &egui::Context, reason: &'static str) {
    if std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
        eprintln!("qt-vello-fallback {reason}");
    }
    ctx.data_mut(|d| {
        d.insert_temp(key(), false);
        d.insert_temp(key(), reason);
    });
}

// Content and size limitations are local to the current request. Keep Vello
// selected so a subsequent supported document or viewport can recover.
fn content_fallback(ctx: &egui::Context, reason: &'static str, new_request: bool) {
    ctx.data_mut(|d| {
        if new_request || d.get_temp::<ContentFallback>(key()).map(|r| r.0) != Some(reason) {
            if std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
                eprintln!("qt-vello-fallback {reason}");
            }
            d.insert_temp(key(), ContentFallback(reason));
        }
    });
}

fn sync(
    mut contexts: EguiContexts,
    mut state: Local<State>,
    mut images: ResMut<Assets<Image>>,
    mut submission: ResMut<Submission>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    let request = ctx.data_mut(|d| d.remove_temp::<Option<Request>>(key()).flatten());
    let scale = ctx.pixels_per_point();
    let size = request
        .as_ref()
        .map(|r| (r.bounds.size() * scale).ceil())
        .map(|v| UVec2::new(v.x as u32, v.y as u32))
        .unwrap_or_default();
    if state.target.as_ref().is_some_and(|t| t.size != size) {
        release_target(
            &mut contexts,
            &mut images,
            &mut state.target,
            &mut submission,
        );
    }
    let Some(r) = request else {
        state.fonts = Default::default();
        state.rejected = None;
        ctx.data_mut(|d| d.remove::<ContentFallback>(key()));
        return Ok(());
    };
    if size.min_element() == 0 || size.max_element() > 4096 || size.x * size.y > 8_388_608 {
        state.rejected = None;
        state.fonts = Default::default();
        content_fallback(&ctx, "Preview size outside GPU limit", false);
        return Ok(());
    }
    if state
        .rejected
        .as_ref()
        .is_some_and(|rejected| rejected.size == size && rejected.key.matches(&r, scale))
    {
        return Ok(());
    }
    state.rejected = None;
    let State {
        fonts,
        target,
        rejected,
    } = &mut *state;
    let t = target.get_or_insert_with(|| {
        let mut image = Image::new_target_texture(
            size.x,
            size.y,
            TextureFormat::Rgba8Unorm,
            Some(TextureFormat::Rgba8UnormSrgb),
        );
        if let Some(view) = &mut image.texture_view_descriptor {
            view.usage = Some(TextureUsages::TEXTURE_BINDING);
        }
        image.texture_descriptor.usage |= TextureUsages::STORAGE_BINDING;
        image.data = None;
        let image = images.add(image);
        let texture = contexts.add_image(EguiTextureHandle::Strong(image.clone()));
        Target {
            image,
            texture,
            status: Default::default(),
            #[cfg(feature = "vello-timings")]
            presented: Default::default(),
            size,
            last: None,
        }
    });
    let mut status = t.status.load(Ordering::Acquire);
    let mut failure = None;
    if status == PENDING
        && let Some(job) = &submission.0
        && job.requested.elapsed() > std::time::Duration::from_secs(5)
    {
        status = FAILED;
        failure = Some("Vello render timed out");
    }
    if matches!(status, FAILED | MISSING) {
        let reason = failure.unwrap_or(if status == MISSING {
            "Vello render target was lost"
        } else {
            "Vello submission failed"
        });
        release_target(&mut contexts, &mut images, target, &mut submission);
        *fonts = Default::default();
        fallback(&ctx, reason);
        return Ok(());
    }
    let hit = t.last.as_ref().is_some_and(|key| key.matches(&r, scale));
    let start = Instant::now();
    if !hit {
        let scene = match fonts.scene(&ctx, &r.galley, r.origin, r.bounds, r.color) {
            Ok(scene) => scene,
            Err(reason) => {
                release_target(&mut contexts, &mut images, target, &mut submission);
                *fonts = Default::default();
                *rejected = Some(Rejected {
                    key: CacheKey::new(&r, scale),
                    size,
                });
                content_fallback(&ctx, reason, true);
                return Ok(());
            }
        };
        // A different revision, selection, or viewport owns a new readiness
        // signal. An older render in flight cannot authorize this image.
        t.status = Arc::new(AtomicU8::new(PENDING));
        #[cfg(feature = "vello-timings")]
        {
            t.presented = Arc::new(AtomicBool::new(false));
        }
        status = PENDING;
        let [red, green, blue, _] = r.background.to_array();
        submission.0 = Some(Arc::new(Job {
            image: t.image.id(),
            scene,
            size,
            background: vello::peniko::Color::from_rgb8(red, green, blue),
            ctx: ctx.clone(),
            requested: Instant::now(),
            status: t.status.clone(),
            #[cfg(feature = "vello-timings")]
            presented: t.presented.clone(),
        }));
        t.last = Some(CacheKey::new(&r, scale));
    }
    ctx.data_mut(|d| d.remove::<ContentFallback>(key()));
    if std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
        eprintln!(
            "qt-vello ready={} hit={hit} scene_us={} target_bytes={} font_bytes={}",
            status == READY,
            start.elapsed().as_micros(),
            size.x * size.y * 4,
            fonts.bytes()
        );
    }
    if status == PENDING {
        // Completion wakes egui. Avoid spinning while shaders compile.
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        return Ok(());
    }
    ctx.data_mut(|d| d.remove::<&'static str>(key()));
    let shape = Shape::image(
        t.texture,
        r.bounds,
        Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
    #[cfg(feature = "vello-timings")]
    let mut repaint = false;
    ctx.graphics_mut(|layers| {
        let list = layers.entry(r.layer);
        let index = list.all_entries().position(
            |s| matches!(&s.shape, Shape::Text(text) if Arc::ptr_eq(&text.galley,&r.galley)),
        );
        if let Some(index) = index {
            #[cfg(feature = "vello-timings")]
            {
                repaint = !t.presented.swap(true, Ordering::AcqRel) && fault_mode().is_some();
            }
            if std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
                eprintln!("qt-vello-present width={} height={}", size.x, size.y);
            }
            list.set(egui::layers::ShapeIdx(index), r.bounds, shape);
        }
    });
    #[cfg(feature = "vello-timings")]
    if repaint {
        ctx.request_repaint();
    }
    Ok(())
}

#[derive(Default)]
struct Gpu {
    renderer: Option<vello::Renderer>,
    last: Weak<Job>,
}

// Test-only, one-shot failure after the preview has actually been presented.
#[cfg(feature = "vello-timings")]
fn fault_mode() -> Option<&'static str> {
    static MODE: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("QT_PREVIEW_FAULT").as_deref() {
        Ok("missing") => Some("missing"),
        Ok("submit") => Some("submit"),
        _ => None,
    })
}

#[cfg(feature = "vello-timings")]
fn inject_fault(job: &Job) -> Option<&'static str> {
    static FIRED: AtomicBool = AtomicBool::new(false);
    let mode = fault_mode()?;
    if job.presented.load(Ordering::Acquire) && !FIRED.swap(true, Ordering::AcqRel) {
        Some(mode)
    } else {
        None
    }
}

fn render(
    frame: Res<Submission>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut gpu: Local<Gpu>,
) {
    let Some(job) = &frame.0 else {
        *gpu = Gpu::default();
        return;
    };
    let status = job.status.load(Ordering::Acquire);
    if matches!(status, FAILED | MISSING) {
        *gpu = Gpu::default();
        return;
    }
    #[cfg(feature = "vello-timings")]
    let fault = inject_fault(job);
    #[cfg(not(feature = "vello-timings"))]
    let fault: Option<&str> = None;
    let image = if fault == Some("missing") {
        None
    } else {
        images.get(job.image)
    };
    let Some(image) = image else {
        // A target not yet extracted may arrive on a later frame. Once it
        // was ready, absence means the displayed target is no longer valid.
        if status == READY {
            job.status.store(MISSING, Ordering::Release);
            *gpu = Gpu::default();
            job.ctx.request_repaint();
        }
        return;
    };
    let ptr = Arc::downgrade(job);
    if fault == Some("submit") {
        job.status.store(FAILED, Ordering::Release);
        *gpu = Gpu::default();
        job.ctx.request_repaint();
        return;
    }
    if ptr.ptr_eq(&gpu.last) {
        return;
    }
    gpu.last = ptr;
    let start = Instant::now();
    let device = device.wgpu_device();
    if gpu.renderer.is_none() {
        let options = vello::RendererOptions {
            antialiasing_support: vello::AaSupport::area_only(),
            ..Default::default()
        };
        gpu.renderer = vello::Renderer::new(device, options).ok();
    }
    let init = start.elapsed();
    // Vello stores straight-alpha sRGB. Render an opaque panel in a linear
    // storage view and let egui sample through the corresponding sRGB view.
    let storage = image.texture.create_view(&Default::default());
    let ok = gpu.renderer.as_mut().is_some_and(|renderer| {
        renderer
            .render_to_texture(
                device,
                &queue,
                &job.scene,
                &storage,
                &vello::RenderParams {
                    base_color: job.background,
                    width: job.size.x,
                    height: job.size.y,
                    antialiasing_method: vello::AaConfig::Area,
                },
            )
            .is_ok()
    });
    job.status
        .store(if ok { READY } else { FAILED }, Ordering::Release);
    job.ctx.request_repaint();
    #[cfg(feature = "vello-timings")]
    if let Some(results) = gpu.renderer.as_mut().and_then(|r| r.profile_result.take())
        && std::env::var_os("QT_PREVIEW_TIMINGS").is_some()
    {
        // Queries are asynchronous and can arrive several submissions later.
        for result in results {
            if let Some(time) = result.time {
                eprintln!("qt-vello-gpu total_us={:.3}", (time.end - time.start) * 1e6);
            } else {
                eprintln!("qt-vello-gpu timestamps=unavailable");
            }
        }
    }
    if std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
        eprintln!(
            "qt-vello-submit ok={ok} init_us={} queue_us={}",
            init.as_micros(),
            (start.elapsed() - init).as_micros()
        );
    }
    if !ok {
        *gpu = Gpu::default();
    }
}
