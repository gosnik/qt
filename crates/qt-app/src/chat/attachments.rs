//! Explicit snapshots of the current editor or a reviewed diff. Snapshot text
//! is data, never a second source of local commands or file mentions.
use super::*;

const TEXT_LIMIT: usize = 256 * 1024;

fn clipboard_image(resize: bool) -> anyhow::Result<ContentBlock> {
    let mut clipboard = arboard::Clipboard::new()?;
    let image = clipboard.get_image()?;
    anyhow::ensure!(
        image
            .width
            .checked_mul(image.height)
            .is_some_and(|pixels| pixels <= 32 * 1024 * 1024),
        "Clipboard image exceeds 32 megapixels"
    );
    let mut png = Vec::new();
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &image.bytes,
        image.width.try_into()?,
        image.height.try_into()?,
        image::ExtendedColorType::Rgba8,
    )?;
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    Ok(qt_core::images::prepare_image(&data, "image/png", resize)?.0)
}

impl Chat {
    // QT routes Paste directly. Also accept bevy_egui’s Command+V then Text.
    // Only inspect that clipboard event, never ordinary text or IME input.
    pub(super) fn image_paste(&mut self, ui: &mut egui::Ui) {
        if self.style.draft.is_some() || !input::Submission::local(self.conversation.engine()) {
            return;
        }
        let candidate = ui.input_mut(|input| {
            let index = input.events.iter().enumerate().find_map(|(i, event)| match event {
                egui::Event::Paste(text) => Some((i, text)),
                egui::Event::Text(text) if i > 0 && matches!(
                    &input.events[i - 1],
                    egui::Event::Key { key: egui::Key::V, modifiers, pressed: true, .. } if modifiers.command
                ) => Some((i, text)),
                _ => None,
            });
            let found = index.and_then(|(i, text)| {
                let paths = qt_core::input::clipboard_image_paths(text)?;
                let original = text.clone();
                Some((i, original, paths))
            });
            if let Some((index, _, _)) = &found {
                input.events.remove(*index);
            }
            // A missing/non-image file behaves like normal text paste. Reinject
            // only into this conversation, preserving the editor's undo handling.
            for text in self.literal_pastes.drain(..).rev() {
                input.events.insert(0, egui::Event::Paste(text));
            }
            found
        });
        let Some((_, original, paths)) = candidate else {
            return;
        };
        let engine = self.conversation.engine();
        let scope = engine.workspace_policy();
        let policy = scope.clone();
        let resize = engine.settings().image_auto_resize();
        let tx = self.attachment_tx.clone();
        self.loading_attachments += 1;
        engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || -> anyhow::Result<Dropped> {
                use std::io::Read;
                let mut images = Vec::new();
                let mut remaining = 64 * 1024 * 1024;
                for path in paths {
                    let path = policy.check(&path)?;
                    if !path.is_file() {
                        return Ok(Dropped::LiteralPaste(original));
                    }
                    let mut bytes = Vec::new();
                    std::fs::File::open(path)?
                        .take(remaining + 1)
                        .read_to_end(&mut bytes)?;
                    anyhow::ensure!(
                        bytes.len() as u64 <= remaining,
                        "Paste at most 64 MiB of images at a time."
                    );
                    remaining -= bytes.len() as u64;
                    let Some(format) = qt_core::images::sniff_format(&bytes) else {
                        return Ok(Dropped::LiteralPaste(original));
                    };
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    images
                        .push(qt_core::images::prepare_image(&data, format.mime_type(), resize)?.0);
                }
                Ok(Dropped::PastedImages(images))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| format!("Cannot attach images · {e:#}")));
            let _ = tx.send((scope, result)).await;
        });
    }

    pub fn attach_context(&mut self, label: &str, text: &str) {
        if !input::Submission::local(self.conversation.engine()) || self.style.draft.is_some() {
            self.notice = Some("Attach project context from a local project conversation.".into());
            return;
        }
        let used: usize = self
            .attachments
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.len()),
                _ => None,
            })
            .sum();
        if text.is_empty() || used + label.len() + text.len() + 1 > TEXT_LIMIT {
            self.notice =
                Some("Attach nonempty text up to 256 KiB total. Try a smaller selection.".into());
            return;
        }
        self.attachments.push(ContentBlock::Text {
            text: format!("{}\n{text}", label.replace(['\n', '\r'], " ")),
        });
    }

    pub(super) fn attach_menu(&mut self, ui: &mut egui::Ui, files: &crate::files::Files) {
        if !input::Submission::local(self.conversation.engine()) || self.style.draft.is_some() {
            return;
        }
        ui.menu_button("Attach", |ui| {
            let path = files.selected_path();
            let name = path
                .as_deref()
                .and_then(|p| p.file_name())
                .unwrap_or_default()
                .to_string_lossy();
            let buffer = path
                .as_deref()
                .and_then(|p| files.open_documents().get(p))
                .map(|doc| doc.text());
            for (title, kind, source) in [
                ("Current buffer", "Buffer", buffer),
                ("Selection", "Selection", files.selected_excerpt()),
            ] {
                if ui
                    .add_enabled(source.is_some(), egui::Button::new(title))
                    .clicked()
                    && let Some(text) = source
                {
                    self.attach_context(&format!("{kind} · {name}"), text);
                    ui.close();
                }
            }
            if ui.button("Clipboard image").clicked() {
                let tx = self.attachment_tx.clone();
                let engine = self.conversation.engine();
                self.loading_attachments += 1;
                let scope = engine.workspace_policy();
                let resize = engine.settings().image_auto_resize();
                engine.spawn(async move {
                    let result = tokio::task::spawn_blocking(move || clipboard_image(resize))
                        .await
                        .map_err(|err| err.to_string())
                        .and_then(|r| {
                            r.map(Dropped::Image)
                                .map_err(|err| format!("Clipboard image unavailable · {err}"))
                        });
                    let _ = tx.send((scope, result)).await;
                });
                ui.close();
            }
        });
    }

    pub(super) fn attachment_strip(&mut self, ui: &mut egui::Ui) {
        if self.attachments.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.menu_button(format!("Attachments ({})", self.attachments.len()), |ui| {
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        for (i, block) in self.attachments.iter().enumerate() {
                            let label = match block {
                                ContentBlock::Text { text } => {
                                    text.lines().next().unwrap_or("Text").to_string()
                                }
                                _ => format!("Image {}", i + 1),
                            };
                            ui.push_id(i, |ui| {
                                if ui.button(format!("Remove {label}")).clicked() {
                                    remove = Some(i);
                                    ui.close();
                                }
                                if let ContentBlock::Text { text } = block {
                                    ui.collapsing("Preview", |ui| {
                                        ui.set_max_width(320.);
                                        ui.label(text);
                                    });
                                }
                            });
                        }
                    });
                if let Some(index) = remove {
                    self.attachments.remove(index);
                }
            });
            if ui.small_button("Clear").clicked() {
                self.attachments.clear();
            }
        });
    }
}
