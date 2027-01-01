//! Linux-only diagnostic for the isolated editor probe. Share CLOCK_MONOTONIC
//! with Python and carry timestamps through extraction, even when the next
//! main schedule overlaps rendering. Never record key values or document data.
use bevy::{
    input::keyboard::KeyboardInput,
    prelude::*,
    render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems, renderer::render_system},
};
use rustix::time::{ClockId, clock_gettime};

#[cfg(feature = "editor-load-probe")]
pub mod workload;

#[derive(Resource, Default, Clone, Copy)]
struct Timing {
    first: i64,
    last: i64,
    extract: i64,
    render: i64,
}

fn micros() -> i64 {
    let t = clock_gettime(ClockId::Monotonic);
    t.tv_sec * 1_000_000 + i64::from((t.tv_nsec / 1_000) as i32)
}

/// Time synchronous keyboard navigation separately from drawing the result.
/// The caller only reports when this pass actually changed projects.
pub(crate) fn navigation_start() -> Option<i64> {
    static ENABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("QT_EDITOR_PHASES").is_some());
    ENABLED.then(micros)
}

pub(crate) fn project_activated(start: i64) {
    eprintln!("qt-project-us {start} {}", micros());
}

/// End of a widget pass which actually changed the document. Emit no
/// identifier, text, revision value or input event.
pub(crate) fn document_changed() {
    static ENABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("QT_EDITOR_EDITS").is_some());
    if *ENABLED {
        eprintln!("qt-document-us {}", micros());
    }
}

pub fn window_samples() -> Option<Msaa> {
    if std::env::var_os("QT_EDITOR_PHASES").is_some() {
        match std::env::var("QT_EDITOR_SAMPLES").as_deref() {
            Ok("4") => return Some(Msaa::Sample4),
            Ok("1") => return Some(Msaa::Off),
            _ => {}
        }
    }
    None
}

fn sampling(
    cameras: Query<(&bevy::render::camera::ExtractedCamera, &Msaa)>,
    mut reported: Local<bool>,
) {
    if !*reported
        && let Some((_, samples)) = cameras.iter().find(|(camera, _)| {
            matches!(
                camera.target,
                Some(bevy::camera::NormalizedRenderTarget::Window(_))
            )
        })
    {
        eprintln!("qt-window-samples {}", samples.samples());
        *reported = true;
    }
}

pub fn configure(mut window: Window) -> Window {
    use bevy::window::PresentMode;
    if std::env::var_os("QT_EDITOR_PHASES").is_some() {
        match std::env::var("QT_EDITOR_PRESENT").as_deref() {
            Ok("fifo-one") => window.desired_maximum_frame_latency = std::num::NonZeroU32::new(1),
            Ok("auto") => window.present_mode = PresentMode::AutoNoVsync,
            Ok("mailbox") => window.present_mode = PresentMode::Mailbox,
            _ => {}
        }
    }
    window
}

// Report the actual request received by the render world. The driver can
// still choose a fallback presentation mode or clamp the latency hint.
fn presentation(
    adapter: Res<bevy::render::renderer::RenderAdapterInfo>,
    windows: Query<&bevy::render::view::ExtractedWindow, With<bevy::window::PrimaryWindow>>,
    mut reported: Local<bool>,
) {
    if !*reported && let Ok(window) = windows.single() {
        eprintln!(
            "qt-adapter {:?} {:?} {}",
            adapter.backend, adapter.device_type, adapter.name
        );
        eprintln!(
            "qt-present-request {:?} {:?}",
            window.present_mode, window.desired_maximum_frame_latency
        );
        *reported = true;
    }
}

// CPU schedule bounds only. Window preparation includes swapchain acquisition,
// and render_system still submits readbacks and presents after graph submission.
#[derive(Resource, Default)]
struct GraphTiming {
    prepare_start: i64,
    prepare_end: i64,
    submit_start: i64,
    submit_end: i64,
}

fn trace_graph(app: &mut App) {
    use bevy::render::{
        renderer::{RenderGraph, RenderGraphSystems},
        view::prepare_windows,
    };
    app.sub_app_mut(RenderApp)
        .init_resource::<GraphTiming>()
        .add_systems(
            Render,
            (
                (|mut g: ResMut<GraphTiming>| {
                    *g = GraphTiming {
                        prepare_start: micros(),
                        ..default()
                    };
                })
                .before(prepare_windows),
                (|mut g: ResMut<GraphTiming>| g.prepare_end = micros()).after(prepare_windows),
            )
                .in_set(RenderSystems::PrepareViews),
        )
        .add_systems(
            RenderGraph,
            (
                (|mut g: ResMut<GraphTiming>| g.submit_start = micros())
                    .after(RenderGraphSystems::Render)
                    .before(RenderGraphSystems::Submit),
                (|mut g: ResMut<GraphTiming>| g.submit_end = micros())
                    .after(RenderGraphSystems::Submit)
                    .before(RenderGraphSystems::Finish),
            ),
        );
}

pub fn install(app: &mut App) {
    if std::env::var_os("QT_EDITOR_RENDER_TRACE").is_some() {
        trace_graph(app);
    }
    app.init_resource::<Timing>()
        .add_systems(First, first)
        .add_systems(Last, last);
    if std::env::var_os("QT_EDITOR_PENDING").is_some() {
        app.add_systems(bevy_egui::EguiPrimaryContextPass, causes);
        app.sub_app_mut(RenderApp).add_systems(
            Render,
            pending.in_set(RenderSystems::Render).after(render_system),
        );
    }
    app.sub_app_mut(RenderApp)
        .init_resource::<Timing>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(
            Render,
            (presentation, sampling).in_set(RenderSystems::Cleanup),
        )
        .add_systems(
            Render,
            (
                before.in_set(RenderSystems::Render).before(render_system),
                after.in_set(RenderSystems::Render).after(render_system),
            ),
        );
}

fn first(mut keys: MessageReader<KeyboardInput>, mut timing: ResMut<Timing>) {
    let start = micros();
    let pressed = keys.read().any(|key| key.state.is_pressed());
    keys.clear();
    timing.first = if pressed { start } else { 0 };
}

fn last(mut timing: ResMut<Timing>) {
    timing.last = micros();
}

fn extract(source: Extract<Res<Timing>>, mut timing: ResMut<Timing>) {
    *timing = **source;
    timing.extract = micros();
}

fn before(mut timing: ResMut<Timing>) {
    timing.render = micros();
}

fn after(timing: Res<Timing>, graph: Option<Res<GraphTiming>>) {
    if timing.first != 0 {
        eprintln!(
            "qt-phases-us {} {} {} {} {}",
            timing.first,
            timing.last,
            timing.extract,
            timing.render,
            micros()
        );
        if let Some(g) = graph {
            eprintln!(
                "qt-graph-us {} {} {} {} {}",
                timing.last, g.prepare_start, g.prepare_end, g.submit_start, g.submit_end
            );
        }
    }
}

// Keep the trace independent of filenames in the project and widget content.
// Repaint causes describe the previous egui pass, not the current pass.
fn causes(mut contexts: bevy_egui::EguiContexts, timing: Res<Timing>) -> bevy::prelude::Result {
    let ctx = contexts.ctx_mut()?;
    let mut origins = Vec::new();
    for cause in ctx.repaint_causes() {
        let file = cause.file.rsplit(['/', '\\']).next().unwrap_or_default();
        let location = (file, cause.line);
        if !origins.contains(&location) {
            origins.push(location);
        }
    }
    eprintln!("qt-repaint {} {:?}", timing.first, origins);
    Ok(())
}

fn pending(timing: Res<Timing>) {
    eprintln!(
        "qt-render-us {} {} {} {}",
        timing.last,
        timing.extract,
        timing.render,
        micros()
    );
}
