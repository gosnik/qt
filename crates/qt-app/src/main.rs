//! qt desktop application.

// Release builds on Windows are GUI-subsystem executables (no console window
// when launched from the Start menu / MSI shortcut).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod chat;
mod desktop;
mod files;
mod fonts;
mod graph;
#[cfg(target_os = "linux")]
mod graphics;
mod launcher;
mod layouts;
mod manuscript;
mod model_jobs;
mod model_jobs_client;
mod navigation;
#[cfg(target_os = "linux")]
mod phase_trace;
#[cfg(feature = "vello-preview")]
mod preview_gpu;
mod projects;
mod secondary;
mod services;
mod sessions;
mod startup;
#[cfg(windows)]
mod story_profile;
mod viewport;
mod views;
mod wake;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod window_station;
mod workflow_editor;

use bevy::{
    prelude::*,
    window::{WindowCloseRequested, WindowResizeConstraints},
    winit::{UpdateMode, WinitSettings},
};
use bevy_egui::{EguiContexts, EguiPlugin, EguiPreUpdateSet, EguiPrimaryContextPass};
use desktop::Desktop;
use qt_core::logging::{LoggingOptions, init_logging};
use qt_runtime::cli_args::{self, Severity};
use qt_runtime::initial_prompt::prepare_initial_prompt;
use qt_runtime::{RunMode, Runtime};
use std::time::Duration;

const IDLE_UPDATE_INTERVAL: Duration = Duration::from_millis(500);
const INTERACTIVE_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Resource)]
struct WorkerWake {
    waker: std::task::Waker,
    interactive_until: Duration,
    progress_visible: bool,
}

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOCATOR: qt_runtime::qt_extensions::workbench::worker_heap::WorkerHeap =
    qt_runtime::qt_extensions::workbench::worker_heap::WorkerHeap;

fn main() -> anyhow::Result<()> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(all(windows, not(test)))]
    if raw == [story_profile::ARG] {
        return story_profile::run();
    }
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    if raw == ["--instagram-fixture"] {
        anyhow::ensure!(
            std::env::var("QT_PUBLISHER_LOOPBACK_ONLY").as_deref() == Ok("1"),
            "Instagram fixture requires explicit loopback mode"
        );
        return qt_runtime::qt_extensions::workbench::instagram::publication::serve_fixture();
    }
    let _scripts = qt_runtime::qt_extensions::workbench::script_worker::initialize(&raw);
    let logging = LoggingOptions::from_args(&raw);
    if let Err(e) = init_logging(&logging) {
        eprintln!("qt: cannot open log file: {e}");
    }
    // Headless web server: no window, no display needed.
    if raw.first().map(String::as_str) == Some("serve") || raw.iter().any(|a| a == "--headless") {
        let rest: Vec<String> = if raw.first().map(String::as_str) == Some("serve") {
            raw[1..].to_vec()
        } else {
            raw.into_iter().filter(|a| a != "--headless").collect()
        };
        let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
        let home = qt_core::config::AgentHome::from_env();
        std::process::exit(qt_server::cli::main(&rest, &cwd, &home));
    }
    let args = match startup::parse_args(raw) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("Error: {err:#}");
            std::process::exit(1);
        }
    };
    let mut failed = false;
    for (severity, message) in &args.cli.diagnostics {
        match severity {
            Severity::Error => {
                eprintln!("Error: {message}");
                failed = true;
            }
            Severity::Warning => eprintln!("Warning: {message}"),
        }
    }
    if failed {
        std::process::exit(1);
    }
    if args.cli.version {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.cli.help {
        print!("{}", startup::USAGE);
        return Ok(());
    }
    let offline = args.cli.offline || qt_core::tools::offline_mode_enabled(&Default::default());
    if offline {
        // SAFETY: single-threaded at this point; children inherit it.
        unsafe {
            std::env::set_var("PI_OFFLINE", "1");
            std::env::set_var("PI_SKIP_VERSION_CHECK", "1");
        }
    }
    let launch_dir = std::env::current_dir()?;
    #[cfg(target_os = "macos")]
    let launch_dir = if launch_dir == std::path::Path::new("/")
        && std::env::current_exe().is_ok_and(|exe| launcher::bundle_for(&exe).is_some())
    {
        // Finder starts application bundles with the filesystem root as cwd.
        std::env::home_dir().unwrap_or(launch_dir)
    } else {
        launch_dir
    };
    let cwd = match &args.cwd {
        Some(dir) => launch_dir.join(dir),
        None => launch_dir.clone(),
    };
    anyhow::ensure!(cwd.is_dir(), "{} is not a directory", cwd.display());
    #[cfg(target_os = "linux")]
    let renderer = graphics::renderer()?;
    #[cfg(windows)]
    window_station::require_interactive()?;
    let stdin = startup::read_piped_stdin();
    // Paths on the command line are relative to where qt was started; the
    // session runs in the project directory.
    let mut options = cli_args::runtime_options(&args.cli, RunMode::Interactive, &launch_dir, None);
    options.offline = offline;
    options.cwd = cwd.clone();
    options.startup_migrations = true;
    options.desktop_activity = true;
    let runtime = Runtime::build(options)?;
    for diagnostic in runtime.diagnostics() {
        eprintln!("qt: {diagnostic}");
    }
    let engine = runtime.engine().clone();
    let startup = match startup::resolve(&engine, &args.session) {
        Ok(action) => action,
        Err(err) => {
            eprintln!("{err:#}");
            std::process::exit(1);
        }
    };
    let messages: Vec<String> = args
        .cli
        .messages
        .iter()
        .chain(runtime.extra_messages())
        .cloned()
        .collect();
    let initial = match prepare_initial_prompt(
        &messages,
        &args.cli.file_args,
        stdin.as_deref(),
        &launch_dir,
        engine.settings().image_auto_resize(),
    ) {
        Ok((prompt, diagnostics)) => {
            for d in diagnostics {
                eprintln!("Warning: {}", d.message);
            }
            (!prompt.is_empty()).then_some(prompt)
        }
        Err(message) => {
            eprintln!("Error: {message}");
            std::process::exit(1);
        }
    };
    runtime.start_background_services();
    #[cfg(all(target_os = "linux", feature = "editor-load-probe"))]
    phase_trace::workload::install(&runtime);
    let project = engine
        .cwd()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| engine.cwd().display().to_string());

    let desktop = Desktop::new(runtime, startup, initial)?;
    let mut app = App::new();
    let plugins = DefaultPlugins.build();
    #[cfg(target_os = "linux")]
    let plugins = plugins.set(renderer);
    #[cfg(target_os = "linux")]
    let plugins = if std::env::var_os("QT_EDITOR_PHASES").is_some()
        && std::env::var_os("QT_EDITOR_SERIAL_TRACE").is_some()
    {
        plugins.disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>()
    } else {
        plugins
    };
    let window = Window {
        title: format!("qt — {project}"),
        name: Some("qt".into()),
        resolution: (1320, 880).into(),
        resize_constraints: WindowResizeConstraints {
            min_width: 720.,
            min_height: 480.,
            ..default()
        },
        ..default()
    };
    #[cfg(target_os = "linux")]
    let window = phase_trace::configure(window);
    app.insert_non_send(desktop)
        .insert_resource(WinitSettings {
            focused_mode: UpdateMode::reactive_low_power(INTERACTIVE_INTERVAL),
            unfocused_mode: UpdateMode::reactive_low_power(IDLE_UPDATE_INTERVAL),
        })
        .add_plugins(plugins.set(WindowPlugin {
            primary_window: Some(window),
            close_when_requested: false,
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        .add_systems(
            PreUpdate,
            shortcut_modifiers.in_set(bevy_egui::EguiInputSet::ReadBevyMessages),
        )
        .add_systems(Startup, setup)
        .init_resource::<secondary::Secondary>()
        .add_systems(
            PreUpdate,
            (request_close, secondary::close, secondary::sync)
                .chain()
                .before(EguiPreUpdateSet::ProcessInput),
        )
        .add_systems(
            PreUpdate,
            (accessibility_actions, accessibility_output)
                .after(EguiPreUpdateSet::ProcessInput)
                .before(EguiPreUpdateSet::BeginPass),
        )
        .init_resource::<viewport::Viewport>()
        .add_systems(
            PostUpdate,
            viewport::sync
                .after(bevy_egui::EguiPostUpdateSet::EndPass)
                .before(bevy::camera::CameraUpdateSystems)
                .before(bevy::transform::TransformSystems::Propagate),
        )
        .add_systems(
            EguiPrimaryContextPass,
            (draw, update_reactive_rate.after(draw)),
        );
    app.world_mut()
        .resource_mut::<bevy_egui::EguiGlobalSettings>()
        .input_system_settings
        .run_write_keyboard_input_messages_system = false;
    if std::env::var_os("QT_FRAME_TIMINGS").is_some() {
        app.insert_resource(FrameTimings::default())
            .add_systems(First, frame_start)
            .add_systems(Last, frame_end);
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("QT_EDITOR_PHASES").is_some() {
        phase_trace::install(&mut app);
    }
    #[cfg(feature = "vello-preview")]
    preview_gpu::install(&mut app);
    #[cfg(target_os = "linux")]
    app.add_plugins(wayland::SurfaceCheck);
    app.run();
    Ok(())
}

/// Opt-in timing for the main schedule only. Rendering and presentation
/// may run concurrently. Never include input, project paths or document text.
#[derive(Resource, Default)]
struct FrameTimings {
    first: Option<std::time::Instant>,
    interval: Duration,
}

fn frame_start(mut trace: ResMut<FrameTimings>) {
    let now = std::time::Instant::now();
    if let Some(last) = trace.first.replace(now) {
        trace.interval = now.duration_since(last);
    }
}

fn frame_end(trace: Res<FrameTimings>, viewport: Res<viewport::Viewport>) {
    if let Some(start) = trace.first {
        eprintln!(
            "qt-frame-us {} {} {}",
            viewport.requested_rate().unwrap_or(0),
            trace.interval.as_micros(),
            start.elapsed().as_micros()
        );
    }
}

/// bevy_egui enables tree construction as soon as a window has an adapter,
/// but publishes it only after a client requests the tree. Follow that same
/// request before each pass, including first activation on an idle window.
fn accessibility_output(
    requested: Res<bevy::a11y::AccessibilityRequested>,
    mut contexts: Query<&mut bevy_egui::EguiContext>,
) {
    for mut context in &mut contexts {
        if requested.get() {
            context.get_mut().enable_accesskit();
        } else {
            context.get_mut().disable_accesskit();
        }
    }
}

/// Bevy collects native requests in PostUpdate. bevy_egui publishes the
/// accessibility tree but does not pass those requests back to its widgets.
fn accessibility_actions(
    mut actions: MessageReader<bevy::a11y::ActionRequest>,
    windows: Query<(Entity, &Window, Has<bevy::window::PrimaryWindow>)>,
    mapping: Option<Res<bevy_egui::input::WindowToEguiContextMap>>,
    primary_context: Query<Entity, With<bevy_egui::PrimaryEguiContext>>,
    mut inputs: Query<&mut bevy_egui::EguiInput>,
) {
    let context = windows
        .iter()
        .find(|(_, window, _)| window.focused)
        .and_then(|(window, _, primary)| {
            mapping
                .as_ref()
                .and_then(|map| map.window_to_contexts.get(&window))
                .and_then(|contexts| contexts.iter().next().copied())
                .or_else(|| primary.then(|| primary_context.single().ok()).flatten())
        });
    for request in actions.read() {
        if let Some(context) = context
            && let Ok(mut input) = inputs.get_mut(context)
        {
            input
                .0
                .events
                .push(egui::Event::AccessKitActionRequest(request.0.clone()));
        }
    }
}

/// Route keys before clipboard dispatch. bevy_egui uses the final modifiers of
/// the frame and can paste when a printable AltGr glyph falls back to V.
#[derive(Default)]
struct KeyboardState {
    window: Option<Entity>,
    held: std::collections::HashSet<KeyCode>,
    alt_graph: bool,
    redraws: u8,
}

fn shortcut_modifiers(
    mut keyboard: bevy_egui::input::EguiContextMessageReader<bevy::input::keyboard::KeyboardInput>,
    mut blur: MessageReader<bevy::input::keyboard::KeyboardFocusLost>,
    mut state: Local<KeyboardState>,
    mut redraw: MessageWriter<bevy::window::RequestRedraw>,
    mut clipboard: Option<ResMut<bevy_egui::EguiClipboard>>,
    mut output: MessageWriter<bevy_egui::input::EguiInputEvent>,
    contexts: Query<&bevy_egui::EguiContextSettings>,
) {
    use bevy::input::keyboard::Key;
    use bevy_egui::helpers::{bevy_to_egui_key, bevy_to_egui_physical_key};
    if !blur.is_empty() {
        blur.clear();
        *state = KeyboardState::default();
    }
    for (event, context) in keyboard.read_with_non_window_focused(|event| event.window) {
        if state.window != Some(event.window) {
            state.window = Some(event.window);
            state.held.clear();
            state.alt_graph = false;
        }
        let pressed = event.state.is_pressed();
        if event.logical_key == Key::AltGraph {
            // XKB can report AltGraph with an unidentified physical code.
            state.alt_graph = pressed;
            continue;
        }
        if matches!(
            event.logical_key,
            Key::Alt | Key::Control | Key::Super | Key::Meta | Key::Shift
        ) {
            if pressed {
                state.held.insert(event.key_code);
                if event.logical_key == Key::Alt {
                    state.redraws = 3;
                }
            } else {
                state.held.remove(&event.key_code);
            }
            continue;
        }
        if !contexts.get(context).is_ok_and(|settings| {
            settings
                .input_system_settings
                .run_write_keyboard_input_messages_system
        }) {
            continue;
        }
        let mut send = |event| {
            output.write(bevy_egui::input::EguiInputEvent { context, event });
        };
        let down = |left, right| state.held.contains(&left) || state.held.contains(&right);
        let ctrl = down(KeyCode::ControlLeft, KeyCode::ControlRight);
        let alt = state.alt_graph || down(KeyCode::AltLeft, KeyCode::AltRight);
        let system = down(KeyCode::SuperLeft, KeyCode::SuperRight);
        let mac_cmd = cfg!(target_os = "macos") && system;
        let logical = bevy_to_egui_key(&event.logical_key);
        let physical_key = bevy_to_egui_physical_key(&event.key_code);
        let text = match &event.logical_key {
            Key::Character(s) if !s.chars().any(char::is_control) => Some(s.as_str()),
            Key::Space => Some(" "),
            _ => None,
        };
        // Some layouts report Ctrl+Alt instead of AltGraph. A symbol such
        // as [ on the 8 key can itself be a recognized egui key.
        let layout_symbol = logical != physical_key
            && text.is_some_and(|s| s.chars().all(|ch| ch.is_ascii_punctuation()));
        let glyph = text.is_some()
            && (state.alt_graph || (alt && !system && (logical.is_none() || layout_symbol)));
        let modifiers = egui::Modifiers {
            alt,
            ctrl,
            mac_cmd,
            shift: down(KeyCode::ShiftLeft, KeyCode::ShiftRight),
            command: !glyph
                && if cfg!(target_os = "macos") {
                    mac_cmd
                } else {
                    ctrl
                },
        };
        if pressed
            && (glyph || (!system && !ctrl))
            && let Some(text) = text
        {
            send(egui::Event::Text(text.to_owned()));
        }
        let Some(key) = logical.or(physical_key) else {
            continue;
        };
        if pressed
            && alt
            && matches!(
                key,
                egui::Key::ArrowLeft
                    | egui::Key::ArrowRight
                    | egui::Key::ArrowUp
                    | egui::Key::ArrowDown
            )
        {
            state.redraws = 3;
        }
        send(egui::Event::Key {
            key,
            physical_key,
            modifiers,
            pressed,
            repeat: false,
        });
        if pressed && modifiers.command {
            match key {
                egui::Key::C => send(egui::Event::Copy),
                egui::Key::X => send(egui::Event::Cut),
                egui::Key::V => {
                    if let Some(contents) = clipboard.as_mut().and_then(|c| c.get_text()) {
                        // TextEdit ignores a lone newline in typed text. A paste
                        // preserves it in prose and flattens it in single-line fields.
                        send(egui::Event::Paste(contents));
                    }
                }
                _ => {}
            }
        }
    }
    if state.redraws != 0 {
        state.redraws -= 1;
        redraw.write(bevy::window::RequestRedraw);
    }
}

fn setup(
    mut commands: Commands,
    #[cfg(feature = "editor-load-probe")] adapter: Option<
        Res<bevy::render::renderer::RenderAdapterInfo>,
    >,
    desktop: NonSend<Desktop>,
    proxy: Res<bevy::winit::EventLoopProxyWrapper>,
    #[cfg(target_os = "linux")] windows: Query<Entity, With<bevy::window::PrimaryWindow>>,
) {
    #[cfg(feature = "editor-load-probe")]
    if std::env::var_os("QT_PREVIEW_TIMINGS").is_some()
        && let Some(adapter) = adapter
    {
        eprintln!(
            "qt-preview-adapter {:?} {} {} {}",
            adapter.backend, adapter.name, adapter.driver, adapter.driver_info
        );
    }
    commands.insert_resource(WorkerWake {
        waker: desktop.worker_waker(&proxy),
        interactive_until: Duration::from_secs(2),
        progress_visible: false,
    });
    let samples = Msaa::default();
    #[cfg(target_os = "linux")]
    let samples = phase_trace::window_samples().unwrap_or(samples);
    commands.spawn((Camera2d, samples));
    #[cfg(target_os = "linux")]
    if let Ok(entity) = windows.single()
        && let Some(image) = launcher::window_icon()
        && let Ok(icon) =
            winit::window::Icon::from_rgba(image.as_raw().clone(), image.width(), image.height())
    {
        bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
            if let Some(window) = windows.get_window(entity) {
                window.set_window_icon(Some(icon));
            }
        });
    }
}

fn request_close(
    mut requests: MessageReader<WindowCloseRequested>,
    primary: Query<Entity, With<bevy::window::PrimaryWindow>>,
    mut desktop: NonSendMut<Desktop>,
) {
    if requests
        .read()
        .any(|request| primary.get(request.window).is_ok())
    {
        desktop.request_close();
    }
}

#[allow(clippy::too_many_arguments)] // Bevy system parameters are independently borrowed.
fn draw(
    mut contexts: EguiContexts,
    mut desktop: NonSendMut<Desktop>,
    secondary: Res<secondary::Secondary>,
    mut exit: MessageWriter<AppExit>,
    mut viewport: ResMut<viewport::Viewport>,
    clock: Res<Time<Real>>,
    mut wake: ResMut<WorkerWake>,
    mut windows: Query<(Entity, &mut Window), With<bevy::window::PrimaryWindow>>,
) -> bevy::prelude::Result {
    let secondary_context = secondary.context(&mut contexts);
    let geometry = || {
        windows
            .single()
            .ok()
            .and_then(|(primary, _)| secondary.geometry(primary))
    };
    desktop.set_secondary(secondary_context.clone(), geometry);
    let ctx = contexts.ctx_mut()?;
    viewport.begin(clock.elapsed());
    if ctx.input(|i| {
        i.pointer.any_pressed()
            || i.pointer.any_released()
            || i.smooth_scroll_delta != egui::Vec2::ZERO
            || !i.raw.dropped_files.is_empty()
            || i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Ime(_)
                )
            })
    }) {
        wake.interactive_until = clock.elapsed() + Duration::from_secs(2);
    }
    desktop.draw(
        ctx,
        &mut viewport,
        &wake.waker,
        clock.elapsed() < wake.interactive_until,
    );
    // Consume both flags, including when the primary window already has one.
    wake.progress_visible =
        wake::take_progress(ctx) | secondary_context.as_ref().is_some_and(wake::take_progress);
    if let Ok((_, mut window)) = windows.single_mut() {
        let title = desktop.title();
        if window.title != title {
            window.title = title;
        }
    }
    if desktop.exiting() {
        exit.write(AppExit::Success);
    }
    Ok(())
}

/// Input and worker events can wake Winit immediately. Retain a bounded
/// fallback for external edits, layout checkpoints and timer-only panels.
fn update_reactive_rate(
    viewport: Res<viewport::Viewport>,
    clock: Res<Time<Real>>,
    wake: Res<WorkerWake>,
    mut settings: ResMut<WinitSettings>,
) {
    // This same fallback services elapsed labels, autosave, branch status
    // and credit deadlines. In bevy_egui 0.43 a delayed egui repaint would
    // request another frame immediately, even for a five-minute deadline.
    let fallback = if wake.progress_visible || clock.elapsed() < wake.interactive_until {
        INTERACTIVE_INTERVAL
    } else {
        IDLE_UPDATE_INTERVAL
    };
    let interval = viewport
        .requested_rate()
        .map(|hz| Duration::from_secs_f64(1. / f64::from(hz)))
        .unwrap_or(fallback);
    settings.focused_mode = UpdateMode::reactive_low_power(interval);
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;
    use bevy::input::{
        ButtonState::{Pressed, Released},
        keyboard::{Key, KeyboardFocusLost, KeyboardInput},
    };
    use bevy_egui::input::{EguiInputEvent, WindowToEguiContextMap};

    pub(crate) fn keyboard() -> (App, Entity) {
        let mut app = App::new();
        app.add_message::<KeyboardInput>()
            .add_message::<KeyboardFocusLost>()
            .add_message::<EguiInputEvent>()
            .add_message::<bevy::window::RequestRedraw>()
            .add_systems(Update, shortcut_modifiers);
        let window = app
            .world_mut()
            .spawn(bevy_egui::EguiContextSettings::default())
            .id();
        let mut map = WindowToEguiContextMap::default();
        map.window_to_contexts
            .entry(window)
            .or_default()
            .insert(window);
        app.insert_resource(map);
        (app, window)
    }

    pub(crate) fn events(app: &mut App) -> Vec<egui::Event> {
        app.update();
        app.world_mut()
            .resource_mut::<Messages<EguiInputEvent>>()
            .drain()
            .map(|e| e.event)
            .collect()
    }

    /// Send press and release in one Bevy update. By the time the editor
    /// receives the batch, the frame's modifier state is empty again.
    pub(crate) fn editor_chord(key: egui::Key, extras: egui::Modifiers) -> Vec<egui::Event> {
        let (mut app, window) = keyboard();
        let mut chord = vec![if cfg!(target_os = "macos") {
            (KeyCode::SuperLeft, Key::Super)
        } else {
            (KeyCode::ControlLeft, Key::Control)
        }];
        if extras.alt {
            chord.push((KeyCode::AltLeft, Key::Alt));
        }
        if extras.shift {
            chord.push((KeyCode::ShiftLeft, Key::Shift));
        }
        chord.push(match key {
            egui::Key::Enter => (KeyCode::Enter, Key::Enter),
            egui::Key::Space => (KeyCode::Space, Key::Space),
            egui::Key::B => (KeyCode::KeyB, Key::Character("b".into())),
            egui::Key::U => (KeyCode::KeyU, Key::Character("u".into())),
            egui::Key::Z => (KeyCode::KeyZ, Key::Character("z".into())),
            _ => unreachable!(),
        });
        for ((code, logical), state) in chord
            .iter()
            .map(|k| (k, Pressed))
            .chain(chord.iter().rev().map(|k| (k, Released)))
        {
            app.world_mut().write_message(KeyboardInput {
                key_code: *code,
                logical_key: logical.clone(),
                state,
                text: None,
                repeat: false,
                window,
            });
        }
        let output = events(&mut app);
        assert!(
            matches!(output.as_slice(),[egui::Event::Key{key: k,pressed:true,modifiers,..},egui::Event::Key{pressed:false,..}] if *k==key && modifiers.matches_exact(egui::Modifiers::COMMAND | extras))
        );
        output
    }

    #[test]
    fn quick_activity_chords_keep_modifiers_at_press_time() {
        let (mut app, window) = keyboard();
        let mut expected = Vec::new();
        for (modifier, code, key, physical, mapped) in [
            (
                Key::Shift,
                KeyCode::ShiftLeft,
                Key::Tab,
                KeyCode::Tab,
                egui::Key::Tab,
            ),
            (
                Key::Shift,
                KeyCode::ShiftRight,
                Key::F2,
                KeyCode::F2,
                egui::Key::F2,
            ),
            (
                Key::Control,
                KeyCode::ControlLeft,
                Key::F3,
                KeyCode::F3,
                egui::Key::F3,
            ),
            (
                Key::Alt,
                KeyCode::AltLeft,
                Key::F4,
                KeyCode::F4,
                egui::Key::F4,
            ),
            (
                Key::Shift,
                KeyCode::ShiftLeft,
                Key::Escape,
                KeyCode::Escape,
                egui::Key::Escape,
            ),
            (
                Key::Shift,
                KeyCode::ShiftLeft,
                Key::ArrowRight,
                KeyCode::ArrowRight,
                egui::Key::ArrowRight,
            ),
            (
                Key::Control,
                KeyCode::ControlRight,
                Key::ArrowLeft,
                KeyCode::ArrowLeft,
                egui::Key::ArrowLeft,
            ),
        ] {
            expected.push(mapped);
            for (key_code, logical_key, state) in [
                (code, modifier.clone(), Pressed),
                (physical, key.clone(), Pressed),
                (physical, key, Released),
                (code, modifier, Released),
            ] {
                app.world_mut().write_message(KeyboardInput {
                    key_code,
                    logical_key,
                    state,
                    text: None,
                    repeat: false,
                    window,
                });
            }
        }
        let events = events(&mut app);
        let actual: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key {
                    pressed: true, key, ..
                } => Some(*key),
                _ => None,
            })
            .collect();
        assert_eq!(actual, expected);
        let pressed: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key {
                    pressed: true,
                    modifiers,
                    ..
                } => Some((modifiers.shift, modifiers.ctrl, modifiers.alt)),
                _ => None,
            })
            .collect();
        assert_eq!(
            pressed,
            [
                (true, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true),
                (true, false, false),
                (true, false, false),
                (false, true, false)
            ]
        );
    }

    #[test]
    fn same_frame_picture_chord_and_altgr_text_stay_distinct() {
        let (mut app, window) = keyboard();
        let (command, code) = if cfg!(target_os = "macos") {
            (Key::Super, KeyCode::SuperLeft)
        } else {
            (Key::Control, KeyCode::ControlLeft)
        };
        for (physical, mapped, text, altgr) in [
            (KeyCode::KeyJ, egui::Key::J, "j", false),
            (KeyCode::KeyJ, egui::Key::J, "ĳ", true),
            (KeyCode::KeyU, egui::Key::U, "u", false),
            (KeyCode::KeyU, egui::Key::U, "ü", true),
            (KeyCode::KeyL, egui::Key::L, "ł", true),
            (KeyCode::KeyF, egui::Key::F, "đ", true),
            (KeyCode::KeyC, egui::Key::C, "ć", true),
            (KeyCode::KeyX, egui::Key::X, "ź", true),
            (KeyCode::KeyV, egui::Key::V, "„", true),
        ] {
            let (control, modifier) = if altgr {
                (Key::Control, KeyCode::ControlLeft)
            } else {
                (command.clone(), code)
            };
            let missing_text = altgr && physical == KeyCode::KeyF;
            let (alt, side) = if missing_text {
                (
                    Key::AltGraph,
                    KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Xkb(84)),
                )
            } else if altgr {
                (Key::AltGraph, KeyCode::AltRight)
            } else {
                (Key::Alt, KeyCode::AltLeft)
            };
            for (key_code, logical_key, state) in [
                (modifier, control.clone(), Pressed),
                (side, alt.clone(), Pressed),
                (physical, Key::Character(text.into()), Pressed),
                (physical, Key::Character(text.into()), Released),
                (side, alt, Released),
                (modifier, control, Released),
            ] {
                app.world_mut().write_message(KeyboardInput {
                    key_code,
                    logical_key,
                    state,
                    text: None,
                    repeat: false,
                    window,
                });
            }
            let output = events(&mut app);
            let keys = if altgr {
                assert!(matches!(&output[0], egui::Event::Text(t) if t==text));
                &output[1..]
            } else {
                &output[..]
            };
            assert!(
                matches!(keys, [
                egui::Event::Key{key,modifiers,pressed:true,..},egui::Event::Key{pressed:false,..}
            ] if *key==mapped && modifiers.alt && modifiers.command != altgr),
                "{output:?}"
            );
        }
    }

    #[test]
    fn layout_symbols_and_clipboard_commands_stay_in_their_window() {
        let (mut app, first) = keyboard();
        let second = app
            .world_mut()
            .spawn(bevy_egui::EguiContextSettings::default())
            .id();
        app.world_mut()
            .resource_mut::<WindowToEguiContextMap>()
            .window_to_contexts
            .entry(second)
            .or_default()
            .insert(second);
        for (window, key_code, logical_key) in [
            (first, KeyCode::ControlLeft, Key::Control),
            (first, KeyCode::AltRight, Key::Alt),
            (first, KeyCode::Digit8, Key::Character("[".into())),
            (first, KeyCode::AltRight, Key::AltGraph),
            (second, KeyCode::KeyX, Key::Character("x".into())),
            if cfg!(target_os = "macos") {
                (second, KeyCode::SuperLeft, Key::Super)
            } else {
                (second, KeyCode::ControlLeft, Key::Control)
            },
            (second, KeyCode::KeyC, Key::Character("c".into())),
        ] {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key,
                state: Pressed,
                text: None,
                repeat: false,
                window,
            });
        }
        let output = events(&mut app);
        assert!(
            matches!(&output[..], [
            egui::Event::Text(symbol),egui::Event::Key{modifiers: first,..},
            egui::Event::Text(x),egui::Event::Key{modifiers: plain,..},
            egui::Event::Key{modifiers: copy,..},egui::Event::Copy
        ] if symbol=="[" && !first.command && x=="x" && plain.is_none() && copy.command && !copy.alt),
            "{output:?}"
        );
    }

    #[test]
    fn same_frame_editing_shortcuts_remove_only_their_own_text_and_preserve_altgr() {
        let (mut app, window) = keyboard();
        let (command, code) = if cfg!(target_os = "macos") {
            (Key::Super, KeyCode::SuperLeft)
        } else {
            (Key::Control, KeyCode::ControlLeft)
        };
        for (key_code, logical_key, state) in [
            (KeyCode::KeyS, Key::Character("s".into()), Pressed),
            (code, command.clone(), Pressed),
            (KeyCode::KeyS, Key::Character("s".into()), Pressed),
            (KeyCode::KeyK, Key::Character("k".into()), Pressed),
            (KeyCode::KeyP, Key::Character("p".into()), Pressed),
            (KeyCode::KeyR, Key::Character("r".into()), Pressed),
            (KeyCode::Comma, Key::Character(",".into()), Pressed),
            (KeyCode::Home, Key::Home, Pressed),
            (KeyCode::KeyA, Key::Character("a".into()), Pressed),
            (KeyCode::End, Key::End, Pressed),
            (KeyCode::AltRight, Key::AltGraph, Pressed),
            (KeyCode::KeyS, Key::Character("ß".into()), Pressed),
            (KeyCode::AltRight, Key::AltGraph, Released),
            (code, command, Released),
        ] {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key,
                state,
                text: None,
                repeat: false,
                window,
            });
        }
        let events = events(&mut app);
        assert!(matches!(&events[..], [
            egui::Event::Text(s),
            egui::Event::Key { modifiers: plain, .. },
            egui::Event::Key { modifiers: save, .. },
            egui::Event::Key { modifiers: palette, key: egui::Key::K, .. },
            egui::Event::Key { modifiers: files, key: egui::Key::P, .. },
            egui::Event::Key { modifiers: threads, key: egui::Key::R, .. },
            egui::Event::Key { modifiers: settings, key: egui::Key::Comma, .. },
            egui::Event::Key { modifiers: home, .. },
            egui::Event::Key { modifiers: select, .. },
            egui::Event::Key { modifiers: end, .. },
            egui::Event::Text(other),
            egui::Event::Key { modifiers: altgr, .. },
        ] if s == "s" && !plain.command && save.command && !save.alt && palette.command && files.command && threads.command && settings.command && home.command && select.command && end.command && other == "ß" && altgr.alt));
    }
}
