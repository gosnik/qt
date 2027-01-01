use super::*;

pub(super) struct Editor {
    draft: Derivative,
    saved: Derivative,
    reviewing: bool,
    discard: bool,
}

impl Editor {
    pub(super) fn new(draft: Derivative) -> Self {
        Self {
            saved: draft.clone(),
            draft,
            reviewing: false,
            discard: false,
        }
    }
}

impl Panel {
    pub(super) fn open_delivery(&mut self, runtime: &Runtime, binding: &Binding, id: String) {
        self.job(runtime, binding, move |b, m, r| {
            Ok(Update::Series(
                b.open_derivative(m, r, &id)
                    .map(Box::new)
                    .map(Change::Release),
            ))
        });
    }

    pub(super) fn derivative_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(editor) = self.series.release.as_mut() else {
            return;
        };
        let d = &mut editor.draft;
        let Some(asset) = d.asset() else { return };
        let caption = asset.language.is_some();
        if ui.small_button("Back to export").clicked() {
            if editor.saved.metadata != d.metadata || editor.saved.target_video != d.target_video {
                editor.discard = true;
            } else {
                self.series.release = None;
                self.notice.clear();
                return;
            }
        }
        if editor.discard {
            if ui.button("Discard unsaved release edits").clicked() {
                self.series.release = None;
                return;
            }
            if ui.button("Keep editing").clicked() {
                editor.discard = false;
            }
            return;
        }
        ui.strong(if caption {
            "Caption release · existing video"
        } else {
            "New video · private release"
        });
        ui.label(&asset.file);
        if caption {
            ui.weak("Full caption track · source beat shown below");
        }
        ui.weak(format!(
            "{} · {}–{} ms · source review v{}",
            asset.source, asset.start_ms, asset.end_ms, asset.review
        ));
        ui.collapsing("Export evidence", |ui| {
            ui.label(format!("Episode · {}", asset.episode));
            ui.label(format!("SHA-256 · {}", asset.sha256));
        });
        ui.weak("Local review only. Channel and video IDs are entered manually. No upload is authorized.");
        ui.separator();
        if editor.reviewing {
            let data = &d.metadata;
            ui.strong(&data.copy.title);
            ui.label(format!("Channel · {}", data.channel));
            ui.label(format!("Language · {}", data.language));
            if caption {
                ui.label(format!("Target video · {}", d.target_video));
            } else {
                ui.label(&data.copy.description);
                if !data.credits.is_empty() {
                    ui.label(format!("Credits · {}", data.credits));
                }
                let answer = |v| if v == Some(true) { "Yes" } else { "No" };
                ui.label(format!(
                    "Made for kids · {}     Realistic altered content · {}",
                    answer(data.made_for_kids),
                    answer(data.altered)
                ));
            }
            ui.label(format!("File SHA-256 · {}", asset.sha256));
            if ui.button("Edit metadata").clicked() {
                editor.reviewing = false;
            }
            if !d.reviewed() && ui.button("Mark this release reviewed").clicked() {
                let draft = d.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.save_derivative(m, r, &draft, true)
                            .map(Box::new)
                            .map(Change::Release),
                    ))
                });
            }
            return;
        }
        let data = &mut d.metadata;
        field(
            ui,
            if caption { "Track name" } else { "Video title" },
            &mut data.copy.title,
            "Release title",
        );
        field(ui, "Target channel ID", &mut data.channel, "Channel ID");
        if caption {
            field(
                ui,
                "Target video ID",
                &mut d.target_video,
                "Existing video ID",
            );
            ui.label(format!("Track language · {}", data.language));
        } else {
            field(ui, "Video language", &mut data.language, "en");
            ui.label("Description");
            ui.add(
                TextEdit::multiline(&mut data.copy.description)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            field(ui, "Credits", &mut data.credits, "Optional");
            decision(ui, "Made for kids?", &mut data.made_for_kids);
            decision(ui, "Realistic altered content?", &mut data.altered);
        }
        let changed = *data != editor.saved.metadata || d.target_video != editor.saved.target_video;
        if d.reviewed() {
            ui.strong(format!("Reviewed locally · v{}", d.version()));
        }
        if !d.receipts().is_empty() {
            ui.collapsing(
                format!("Local review history ({})", d.receipts().len()),
                |ui| {
                    for receipt in d.receipts().iter().rev() {
                        ui.label(format!(
                            "{} · {} · {}",
                            receipt.asset.file,
                            receipt.metadata.copy.title,
                            receipt.metadata.channel
                        ));
                        if !receipt.target_video.is_empty() {
                            ui.label(format!("Target · {}", receipt.target_video));
                        }
                        ui.label(format!("Review · {}", receipt.revision));
                    }
                },
            );
        }
        if changed || d.needs_save {
            if d.needs_save && d.version() > 0 {
                ui.colored_label(ui.visuals().warn_fg_color,"Source revision changed. Check the previous metadata before saving a new draft.");
            }
            if ui.button("Save separate release draft").clicked() {
                let draft = d.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.save_derivative(m, r, &draft, false)
                            .map(Box::new)
                            .map(Change::Release),
                    ))
                });
            }
        } else {
            match d.revision() {
                Ok(_) => {
                    if ui.button("Review saved release").clicked() {
                        editor.reviewing = true;
                    }
                }
                Err(e) => {
                    ui.label(e.to_string());
                }
            }
        }
    }
}
