//! Linux desktop startup only. Bevy expects adapter discovery to succeed.
//! Check that assumption before the project or agent runtime is opened.
use bevy::render::{RenderPlugin, settings::RenderCreation};

pub(super) fn renderer() -> anyhow::Result<RenderPlugin> {
    let plugin = crate::wayland::renderer();
    if let RenderCreation::Automatic(settings) = &plugin.render_creation
        && let Some(backends) = settings.backends
    {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        descriptor.flags = settings.instance_flags;
        descriptor.memory_budget_thresholds = settings.instance_memory_budget_thresholds;
        descriptor.backend_options.gl.gles_minor_version = settings.gles3_minor_version;
        let instance = wgpu::Instance::new(descriptor);

        // Match Bevy 0.20's named adapter preference, then its normal
        // fallback policy. Do not create a device or change the environment.
        let fallback = std::env::var("WGPU_FORCE_FALLBACK_ADAPTER")
            .map_or(settings.force_fallback_adapter, |v| {
                !matches!(v.as_str(), "" | "0" | "false")
            });
        let name = std::env::var("WGPU_ADAPTER_NAME")
            .ok()
            .or_else(|| settings.adapter_name.clone());
        let available = bevy::tasks::block_on(async {
            if fallback && let Some(name) = name {
                let name = name.to_lowercase();
                if instance
                    .enumerate_adapters(backends)
                    .await
                    .iter()
                    .any(|a| a.get_info().name.to_lowercase().contains(&name))
                {
                    return true;
                }
            }
            instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: settings.power_preference,
                    force_fallback_adapter: fallback,
                    ..Default::default()
                })
                .await
                .is_ok()
        });
        anyhow::ensure!(
            available,
            "QT cannot find a usable graphics adapter. Check your graphics driver and WGPU or Vulkan overrides, or install a Mesa Vulkan software driver. For terminal use, run qt-cli."
        );
    }
    Ok(plugin)
}
