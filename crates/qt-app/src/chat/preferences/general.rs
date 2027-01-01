//! Global controls use the same persisted keys and queue setters as the CLI.
use super::*;
use qt_core::{
    config::{GuiAppearance, Settings},
    harness::settings::{self, HarnessSettings, QueueMode},
};

enum Change {
    Appearance(GuiAppearance, GuiAppearance),
    Toggle(&'static str, bool),
    History(usize),
    Queue(bool, QueueMode),
}

fn nested(s: &mut Settings, group: &str, key: &str, value: serde_json::Value) {
    let section = s
        .raw_mut()
        .entry(group.to_owned())
        .or_insert(serde_json::Value::Null);
    if !section.is_object() {
        *section = serde_json::json!({});
    }
    section[key] = value;
}

impl Preferences {
    pub(super) fn theme_ui(&mut self, ui: &mut egui::Ui) {
        let engine = self.conversation.engine().clone();
        let settings = engine.settings();
        let selected = settings.raw().get("theme").and_then(|value| value.as_str());
        ui.strong("Appearance theme");
        if engine.project_settings_layer().contains_key("theme") {
            ui.weak(format!(
                "Project theme · {}",
                selected.unwrap_or("Desktop palette")
            ));
            ui.weak("Project settings override the global theme.");
            return;
        }

        let mut choice = None;
        egui::ComboBox::from_id_salt("preferences-appearance-theme")
            .selected_text(selected.unwrap_or("Desktop palette"))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(selected.is_none(), "Desktop palette")
                    .clicked()
                {
                    choice = Some(None);
                }
                for name in engine.resources().themes.available_names() {
                    if ui
                        .selectable_label(selected == Some(name.as_str()), &name)
                        .clicked()
                    {
                        choice = Some(Some(name));
                    }
                }
            });
        if let Some(choice) = choice {
            self.save_preference(ui, move || {
                if engine.project_settings_layer().contains_key("theme") {
                    anyhow::bail!("Project settings override the global theme");
                }
                engine.update_settings(|settings| {
                    if let Some(name) = choice {
                        settings.raw_mut().insert("theme".into(), name.into());
                    } else {
                        settings.raw_mut().remove("theme");
                    }
                })?;
                Ok("Theme saved.".into())
            });
        }
    }

    pub(super) fn settings_ui(&mut self, ui: &mut egui::Ui, target: Option<&str>) {
        ui.label(target.unwrap_or("Global settings"));
        let settings = self.conversation.engine().global_settings();
        let harness = HarnessSettings::from_settings(&settings);
        let mut look = settings.gui_appearance();
        if let Some(zoom) = self.zoom_preview {
            look.zoom = zoom;
        } else if self.saving.is_none() && (ui.ctx().zoom_factor() - look.zoom).abs() > 0.001 {
            ui.ctx().set_zoom_factor(look.zoom);
        }
        let mut commit_zoom = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("App zoom");
            if ui.button("−").clicked() {
                look.zoom -= GuiAppearance::ZOOM_STEP;
                commit_zoom = true;
            }
            ui.label(format!("{:.0}%", look.zoom * 100.));
            if ui.button("+").clicked() {
                look.zoom += GuiAppearance::ZOOM_STEP;
                commit_zoom = true;
            }
            if ui.button("Reset").clicked() {
                look.zoom = 1.;
                commit_zoom = true;
            }
        });
        let mut percent = (look.zoom * 100.).round() as i32;
        let arrows = ui.input(|input| {
            i32::from(
                input.key_pressed(egui::Key::ArrowRight) || input.key_pressed(egui::Key::ArrowUp),
            ) - i32::from(
                input.key_pressed(egui::Key::ArrowLeft) || input.key_pressed(egui::Key::ArrowDown),
            )
        });
        let slider = ui.add(
            egui::Slider::new(&mut percent, 50..=200)
                .step_by(5.)
                .show_value(false),
        );
        let (pressed, down, pointer) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.events.iter().rev().find_map(|event| match event {
                    egui::Event::PointerMoved(pos) | egui::Event::PointerButton { pos, .. } => {
                        Some(*pos)
                    }
                    _ => None,
                }),
            )
        });
        if pressed && slider.contains_pointer() {
            slider.request_focus();
            // Keep the original physical track while the UI itself changes scale.
            let scale = ui.ctx().pixels_per_point();
            let inset = slider.rect.height() * 0.5;
            self.zoom_drag = Some([
                (slider.rect.left() + inset) * scale,
                (slider.rect.right() - inset) * scale,
                f32::NAN,
            ]);
        }
        if let Some([left, right, last_x]) = self.zoom_drag {
            if let Some(pointer) = pointer
                && pointer.x != last_x
                && (down || pressed)
            {
                let x = pointer.x * ui.ctx().pixels_per_point();
                self.zoom_drag = Some([left, right, pointer.x]);
                let fraction = ((x - left) / (right - left).max(1.)).clamp(0., 1.);
                percent = (50. + fraction * 150.).round() as i32;
                percent = ((percent + 2) / 5 * 5).clamp(50, 200);
                look.zoom = percent as f32 / 100.;
                self.zoom_preview = Some(look.zoom);
                ui.ctx().set_zoom_factor(look.zoom);
            }
            if !down {
                self.zoom_drag = None;
                commit_zoom = true;
            }
        } else if slider.has_focus() && arrows != 0 {
            look.zoom =
                GuiAppearance::clamp_zoom(look.zoom + arrows as f32 * GuiAppearance::ZOOM_STEP);
            self.zoom_preview = Some(look.zoom);
            ui.ctx().set_zoom_factor(look.zoom);
            commit_zoom = true;
        } else if slider.changed() && !commit_zoom {
            look.zoom = percent as f32 / 100.;
            self.zoom_preview = Some(look.zoom);
            ui.ctx().set_zoom_factor(look.zoom);
            commit_zoom = true;
        }
        look.zoom = GuiAppearance::clamp_zoom(look.zoom);
        if commit_zoom {
            self.zoom_preview = Some(look.zoom);
            ui.ctx().set_zoom_factor(look.zoom);
        }
        if let Some(choices) = crate::fonts::appearance::choices(ui.ctx()) {
            let choices: Vec<_> = choices.collect();
            for (index, (label, family)) in [
                ("Interface font", &mut look.font_family),
                ("Code font", &mut look.mono_font_family),
            ]
            .into_iter()
            .enumerate()
            {
                ui.horizontal_wrapped(|ui| {
                    ui.label(label);
                    egui::ComboBox::from_id_salt(label)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .selected_text(family.as_deref().unwrap_or("Default"))
                        .show_ui(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.font_filters[index])
                                    .hint_text("Filter fonts"),
                            );
                            if ui.selectable_value(family, None, "Default").clicked() {
                                ui.close();
                            }
                            let filter = self.font_filters[index].to_lowercase();
                            for name in &choices {
                                if !name.to_lowercase().contains(&filter) {
                                    continue;
                                }
                                if ui
                                    .selectable_label(family.as_ref() == Some(*name), name.as_str())
                                    .clicked()
                                {
                                    *family = Some((*name).clone());
                                    ui.close();
                                }
                            }
                        });
                });
                if family.as_ref().is_some_and(|name| !choices.contains(&name)) {
                    ui.weak("Unavailable font. Using the default.");
                }
            }
        } else {
            ui.weak("Finding installed fonts…");
        }
        let previous = settings.gui_appearance();
        let appearance_changed = commit_zoom
            || look.font_family != previous.font_family
            || look.mono_font_family != previous.mono_font_family;
        let mut change =
            (appearance_changed && look != previous).then_some(Change::Appearance(previous, look));
        ui.separator();
        for (key, label, mut value) in [
            ("resize", "Resize images", settings.image_auto_resize()),
            ("compaction", "Auto-compaction", harness.compaction.enabled),
            ("retry", "Auto-retry", harness.retry.enabled),
        ] {
            if ui.checkbox(&mut value, label).changed() {
                change = Some(Change::Toggle(key, value));
            }
        }
        let mut limit = settings.prompt_history_limit();
        egui::ComboBox::from_label("Prompt history")
            .selected_text(limit.to_string())
            .show_ui(ui, |ui| {
                for n in [0, 50, 100, 250, 500, 1000, 5000] {
                    if ui.selectable_value(&mut limit, n, n.to_string()).changed() {
                        change = Some(Change::History(n));
                    }
                }
            });
        for (label, follow, mut mode) in [
            ("Steering", false, harness.steering_mode),
            ("Follow up", true, harness.follow_up_mode),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(label);
                for (value, title) in [
                    (QueueMode::OneAtATime, "One at a time"),
                    (QueueMode::All, "All"),
                ] {
                    if ui.selectable_value(&mut mode, value, title).changed() {
                        change = Some(Change::Queue(follow, value));
                    }
                }
            });
        }
        ui.separator();
        for (key, label, default) in [
            ("quietStartup", "Quiet startup", false),
            ("collapseChangelog", "Collapse changelog", false),
            ("hideThinkingBlock", "Hide thinking", false),
            ("enableSkillCommands", "Skill commands", true),
            (
                "allowExternalFilesystemAccess",
                "External file access",
                false,
            ),
        ] {
            let mut value = settings
                .raw()
                .get(key)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(default);
            if ui.checkbox(&mut value, label).changed() {
                change = Some(Change::Toggle(key, value));
            }
        }
        if let Some(change) = change {
            let conversation = self.conversation.clone();
            let ctx = ui.ctx().clone();
            self.save_preference(ui, move || {
                let engine = conversation.engine();
                match change {
                    Change::Queue(true, mode) => conversation.set_follow_up_mode(mode),
                    Change::Queue(false, mode) => conversation.set_steering_mode(mode),
                    Change::Appearance(previous, change) => {
                        let old = engine.global_settings().gui_appearance();
                        engine.update_settings(|s| {
                            let mut look = s.gui_appearance();
                            if previous.zoom != change.zoom {
                                look.zoom = change.zoom;
                            }
                            if previous.font_family != change.font_family {
                                look.font_family = change.font_family;
                            }
                            if previous.mono_font_family != change.mono_font_family {
                                look.mono_font_family = change.mono_font_family;
                            }
                            s.set_gui_appearance(&look);
                        })?;
                        let look = engine.global_settings().gui_appearance();
                        if old.font_family != look.font_family
                            || old.mono_font_family != look.mono_font_family
                        {
                            let definitions = crate::fonts::appearance::definitions(&look);
                            let latest = engine.global_settings().gui_appearance();
                            if latest.font_family == look.font_family
                                && latest.mono_font_family == look.mono_font_family
                            {
                                ctx.set_fonts(definitions);
                            }
                        }
                        ctx.set_zoom_factor(engine.global_settings().gui_appearance().zoom);
                        Ok(())
                    }
                    Change::History(limit) => engine.update_settings(|s| {
                        nested(s, "terminal", "promptHistoryLimit", limit.into())
                    }),
                    Change::Toggle(key, value) => engine.update_settings(|s| match key {
                        "resize" => nested(s, "images", "autoResize", value.into()),
                        "compaction" => settings::set_compaction_enabled(s, value),
                        "retry" => settings::set_retry_enabled(s, value),
                        _ => {
                            s.raw_mut().insert(key.into(), value.into());
                        }
                    }),
                }?;
                Ok("Settings saved.".into())
            });
        }
    }
}
