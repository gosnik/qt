//! Some remote and nested compositors only accept shared-memory buffers.
//! Selecting a discrete Vulkan device there can leave Bevy with no present modes.
use bevy::{
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        renderer::{RenderAdapter, RenderInstance},
        settings::RenderCreation,
    },
    window::PrimaryWindow,
    winit::WINIT_WINDOWS,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry::{Event, WlRegistry},
};

struct Probe;

// We only need the initial registry snapshot. No event loop or surface is created.
impl Dispatch<WlRegistry, GlobalListContents> for Probe {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn shared_memory_only<'a>(interfaces: impl Iterator<Item = &'a str>) -> bool {
    let mut shm = false;
    for name in interfaces {
        match name {
            "wl_shm" => shm = true,
            "wl_drm" | "zwp_linux_dmabuf_v1" => return false,
            _ => {}
        }
    }
    shm
}

fn prefer_software() -> bool {
    // connect_to_env consumes WAYLAND_SOCKET. Leave an inherited connection
    // exclusively to Winit, and respect explicit choices of graphics adapter.
    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty())
        || [
            "WAYLAND_SOCKET",
            "WGPU_ADAPTER_NAME",
            "WGPU_FORCE_FALLBACK_ADAPTER",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some())
    {
        return false;
    }
    let Ok(conn) = Connection::connect_to_env() else {
        return false;
    };
    let Ok((globals, _queue)) = registry_queue_init::<Probe>(&conn) else {
        return false;
    };
    globals
        .contents()
        .with_list(|list| shared_memory_only(list.iter().map(|entry| entry.interface.as_str())))
}

pub(super) fn renderer() -> RenderPlugin {
    let mut plugin = RenderPlugin::default();
    if let RenderCreation::Automatic(options) = &mut plugin.render_creation
        && options.backends.is_some()
        && options.adapter_name.is_none()
        && !options.force_fallback_adapter
        && prefer_software()
    {
        // Bevy falls back to normal selection if the named adapter isn't
        // installed. Never change the driver list or process environment.
        options.adapter_name = Some("llvmpipe".into());
    }
    plugin
}

/// Bevy configures the swapchain under the assumption that the selected
/// device advertises a present mode. Some Wayland drivers return none.
pub(super) struct SurfaceCheck;

#[derive(Resource)]
struct StartupInstance(RenderInstance);

impl Plugin for SurfaceCheck {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, check_surface);
    }

    fn finish(&self, app: &mut App) {
        // The renderer has just selected its device. After plugin cleanup
        // the pipelined render world is no longer accessible here.
        if let Some(instance) = app
            .get_sub_app(RenderApp)
            .and_then(|render| render.world().get_resource::<RenderInstance>())
        {
            app.insert_resource(StartupInstance(instance.clone()));
        }
    }
}

fn check_surface(world: &mut World) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Some(StartupInstance(instance)) = world.remove_resource::<StartupInstance>() else {
        return;
    };
    let Ok(entity) = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
    else {
        return;
    };
    let adapter = world.resource::<RenderAdapter>();
    // Exclusive startup systems run on the main thread. Borrow Winit's
    // window only for the capability query and drop the unconfigured
    // surface before Bevy creates its own.
    let unsupported = WINIT_WINDOWS.with_borrow(|windows| {
        let Some(window) = windows.get_window(entity) else {
            return false;
        };
        if !matches!(
            window.window_handle().map(|h| h.as_raw()),
            Ok(RawWindowHandle::Wayland(_))
        ) {
            return false;
        }
        let Ok(surface) = instance.create_surface(&**window) else {
            return true;
        };
        let caps = surface.get_capabilities(adapter);
        caps.present_modes.is_empty() || caps.formats.is_empty()
    });
    if unsupported {
        eprintln!(
            "QT cannot display a window on this Wayland compositor with {}. Check graphics driver overrides or install a compatible Mesa Vulkan software driver.",
            adapter.get_info().name
        );
        // AppExit would still let Bevy run the first frame, which can
        // crash inside the incompatible driver. Flush drafts and shut
        // down runtime workers before leaving this startup error path.
        drop(world.remove_non_send::<crate::Desktop>());
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_prefer_software_with_positive_shared_memory_evidence() {
        for (interfaces, expected) in [
            (vec!["wl_compositor"], false),
            (vec!["wl_compositor", "wl_shm"], true),
            (vec!["wl_shm", "zwp_linux_dmabuf_v1"], false),
            (vec!["wl_drm", "wl_shm"], false),
        ] {
            assert_eq!(shared_memory_only(interfaces.into_iter()), expected);
        }
    }
}
