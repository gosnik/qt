//! Native companion window. Its egui pass is owned by bevy_egui's unscheduled
//! context and painted serially by the primary desktop pass.
use crate::desktop::Desktop;
use bevy::{
    camera::RenderTarget,
    prelude::*,
    window::{WindowCloseRequested, WindowRef, WindowResizeConstraints},
};
use bevy_egui::{EguiContext, EguiContexts};

#[derive(Resource, Default)]
pub struct Secondary {
    window: Option<Entity>,
    camera: Option<Entity>,
}

impl Secondary {
    /// Actual native client rectangles in physical desktop pixels. Platforms
    /// without trustworthy position or minimized state cannot drag between windows.
    pub fn geometry(&self, primary: Entity) -> Option<[egui::Rect; 2]> {
        let secondary = self.window?;
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
                let rect = |entity| {
                    let window = windows.get_window(entity)?;
                    if window.is_minimized() != Some(false) {
                        return None;
                    }
                    let pos = window.inner_position().ok()?;
                    let size = window.inner_size();
                    if size.width == 0 || size.height == 0 {
                        return None;
                    }
                    // f32 represents these integer coordinates exactly in the
                    // supported range, including monitors to the left or above.
                    let x2 = i64::from(pos.x) + i64::from(size.width);
                    let y2 = i64::from(pos.y) + i64::from(size.height);
                    const EXACT: i64 = 1 << 24;
                    if [i64::from(pos.x), i64::from(pos.y), x2, y2]
                        .iter()
                        .any(|v| !(-EXACT..=EXACT).contains(v))
                    {
                        return None;
                    }
                    Some(egui::Rect::from_min_max(
                        egui::pos2(pos.x as f32, pos.y as f32),
                        egui::pos2(x2 as f32, y2 as f32),
                    ))
                };
                Some([rect(primary)?, rect(secondary)?])
            })
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            let _ = (primary, secondary);
            None
        }
    }

    pub fn context(&self, contexts: &mut EguiContexts) -> Option<egui::Context> {
        self.camera
            .and_then(|camera| contexts.ctx_for_entity_mut(camera).ok())
            .map(|context| context.clone())
    }
}

pub fn close(
    mut requests: MessageReader<WindowCloseRequested>,
    secondary: Res<Secondary>,
    mut desktop: NonSendMut<Desktop>,
) {
    if requests.read().any(|r| Some(r.window) == secondary.window) {
        desktop.reattach();
    }
}

pub fn sync(
    mut commands: Commands,
    mut secondary: ResMut<Secondary>,
    desktop: NonSend<Desktop>,
    mut windows: Query<&mut Window>,
) {
    let Some(title) = desktop.detached_title() else {
        if let Some(camera) = secondary.camera.take() {
            commands.entity(camera).try_despawn();
        }
        if let Some(window) = secondary.window.take() {
            commands.entity(window).try_despawn();
        }
        return;
    };
    if let Some(window) = secondary.window {
        if let Ok(mut window) = windows.get_mut(window)
            && window.title != title
        {
            window.title = title;
        }
        return;
    }
    let window = commands
        .spawn(Window {
            title,
            name: Some("qt-companion".into()),
            resolution: (760, 700).into(),
            resize_constraints: WindowResizeConstraints {
                min_width: 360.,
                min_height: 320.,
                ..default()
            },
            ..default()
        })
        .id();
    // No EguiSchedule: bevy_egui begins and ends this context around the
    // primary pass. A schedule here would begin it a second time.
    let camera = commands
        .spawn((
            Camera2d,
            RenderTarget::Window(WindowRef::Entity(window)),
            EguiContext::default(),
        ))
        .id();
    secondary.window = Some(window);
    secondary.camera = Some(camera);
}
