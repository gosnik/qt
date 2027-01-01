//! Desktop palette selection. File watching and watcher shutdown run off the UI thread.
use qt_core::resources::{
    Theme, ThemeToken, ThemeWatcher,
    themes::{canonicalize_theme_name, load_theme_file},
};
use std::{path::PathBuf, sync::mpsc};

type Selection = (PathBuf, String, Option<PathBuf>);
enum Command {
    Select(u64, Option<(String, PathBuf)>, egui::Context),
}

#[derive(Default)]
pub(super) struct Themes {
    selection: Option<Selection>,
    settings_key: Option<(PathBuf, u64)>,
    resources: Option<std::sync::Arc<qt_core::resources::ResourceSnapshot>>,
    generation: u64,
    pub revision: u64,
    pub theme: Option<Theme>,
    pub project_override: bool,
    worker: Option<mpsc::Sender<Command>>,
    updates: Option<mpsc::Receiver<(u64, Theme)>>,
}

impl Themes {
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        root: &std::path::Path,
        engine: &qt_core::Engine,
    ) {
        let resources = engine.resources();
        let revision = engine.settings_revision();
        let same_resources = self
            .resources
            .as_ref()
            .is_some_and(|old| std::sync::Arc::ptr_eq(old, &resources));
        let same_settings = self
            .settings_key
            .as_ref()
            .is_some_and(|(p, r)| p == root && *r == revision);
        if !same_settings || !same_resources {
            self.project_override = engine.project_settings_layer().contains_key("theme");
            let settings = engine.settings();
            let name = settings.raw().get("theme").and_then(|v| v.as_str());
            let path = name
                .and_then(|n| resources.themes.path_of(n))
                .map(PathBuf::from);
            let selection =
                name.map(|n| (root.to_owned(), canonicalize_theme_name(n), path.clone()));
            self.settings_key = Some((root.to_owned(), revision));
            self.resources = Some(resources.clone());
            if self.selection != selection || !same_resources {
                self.generation = self.generation.wrapping_add(1);
                self.selection = selection;
                self.theme = name.and_then(|n| resources.themes.resolve(n));
                self.revision = self.revision.wrapping_add(1);
                let file = name.zip(path).map(|(n, p)| (n.to_owned(), p));
                if file.is_some() && self.worker.is_none() {
                    let (tx, rx) = mpsc::channel();
                    let (updates, incoming) = mpsc::channel();
                    std::thread::spawn(move || {
                        let mut watcher: Option<ThemeWatcher> = None;
                        for Command::Select(generation, file, ctx) in rx {
                            drop(watcher.take());
                            if let Some((name, path)) = file {
                                let tx = updates.clone();
                                let wake = ctx.clone();
                                watcher = ThemeWatcher::start(&name, &path, move |theme| {
                                    let _ = tx.send((generation, theme));
                                    wake.request_repaint();
                                })
                                .ok()
                                .flatten();
                                // Catch changes made while this project was not selected.
                                if let Ok(theme) = load_theme_file(&path) {
                                    let _ = updates.send((generation, theme));
                                    ctx.request_repaint();
                                }
                            }
                        }
                    });
                    self.worker = Some(tx);
                    self.updates = Some(incoming);
                }
                if let Some(worker) = &self.worker {
                    let _ = worker.send(Command::Select(self.generation, file, ctx.clone()));
                }
            }
        }
        if let Some(updates) = &self.updates {
            while let Ok((generation, theme)) = updates.try_recv() {
                if generation == self.generation {
                    self.theme = Some(theme);
                    self.revision = self.revision.wrapping_add(1);
                }
            }
        }
    }
}

pub(super) fn color(theme: &Theme, token: ThemeToken) -> Option<egui::Color32> {
    theme
        .color(token)
        .rgb()
        .map(|c| egui::Color32::from_rgb(c.r, c.g, c.b))
}
pub(super) fn export_color(c: Option<qt_core::resources::ThemeColor>) -> Option<egui::Color32> {
    c.and_then(|c| c.rgb())
        .map(|c| egui::Color32::from_rgb(c.r, c.g, c.b))
}

/// Pi themes do not have a mandatory background. Prefer the same evidence as
/// the legacy desktop, falling back to the theme name.
pub(super) fn is_light(theme: &Theme) -> bool {
    let luminance = |c: qt_core::resources::themes::Rgb| {
        let linear = |n: u8| {
            let v = f32::from(n) / 255.;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    };
    theme
        .export
        .page_bg
        .and_then(|c| c.rgb())
        .or_else(|| theme.color(ThemeToken::UserMessageBg).rgb())
        .map(|c| luminance(c) >= 0.4)
        .or_else(|| {
            theme
                .color(ThemeToken::Text)
                .rgb()
                .map(|c| luminance(c) < 0.4)
        })
        .unwrap_or_else(|| theme.canonical_name.contains("light"))
}

#[cfg(test)]
mod tests {
    use super::super::theme;
    use egui::Color32;

    fn contrast(fg: Color32, bg: Color32) -> f32 {
        let luminance = |color: Color32| {
            let linear = egui::Rgba::from(color);
            0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
        };
        let (a, b) = (luminance(fg), luminance(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn built_in_palettes_keep_body_status_and_selection_legible() {
        for light in [false, true] {
            for prose in [false, true] {
                let ctx = egui::Context::default();
                theme(&ctx, light, false, false, prose, None);
                let style = ctx.global_style();
                let v = &style.visuals;
                for bg in [
                    v.panel_fill,
                    v.extreme_bg_color,
                    v.faint_bg_color,
                    v.widgets.inactive.bg_fill,
                ] {
                    for fg in [
                        v.text_color(),
                        v.weak_text_color(),
                        v.warn_fg_color,
                        v.error_fg_color,
                    ] {
                        assert!(
                            contrast(fg, bg) >= 4.5,
                            "{fg:?} on {bg:?}, light={light} prose={prose}"
                        );
                    }
                }
                assert!(contrast(v.selection.stroke.color, v.selection.bg_fill) >= 4.5);
            }
        }
    }
}
