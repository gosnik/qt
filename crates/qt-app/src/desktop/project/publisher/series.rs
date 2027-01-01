mod derivative;
use super::*;
use authoring::stamp;
use qt_runtime::qt_extensions::workbench::publisher::authoring::series::{
    Action, Draft, Feedback, Kind, Library, Stage,
    clip::{Clip, Preview},
    derivative::Derivative,
    track::Track,
};

#[derive(Default)]
pub(super) struct State {
    library: Option<Library>,
    release: Option<derivative::Editor>,
    editor: Option<Editor>,
    movie: Option<Movie>,
    requested: bool,
    draft: Draft,
    feedback: Feedback,
    show_closed: bool,
    closing: Option<String>,
}
pub(super) enum Change {
    Loaded(Library),
    Release(Box<Derivative>),
    Track(Track),
    Clip(Clip),
    Preview(Preview),
    Played,
    Exported(String),
    Added(Library),
    Brief(String),
}

const KINDS: [(Kind, &str); 9] = [
    (Kind::Callback, "Promise / callback"),
    (Kind::Topic, "Covered topic"),
    (Kind::Footage, "Reusable footage"),
    (Kind::Preference, "Production preference"),
    (Kind::Short, "Short clip"),
    (Kind::Opening, "Alternate opening"),
    (Kind::Caption, "Caption correction"),
    (Kind::Localization, "Localization task"),
    (Kind::AudienceFeedback, "Audience feedback"),
];

fn label(kind: Kind) -> &'static str {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("Note", |(_, s)| s)
}

impl Panel {
    pub(super) fn series_changed(&mut self, result: anyhow::Result<Change>) {
        self.series.closing = None;
        match result {
            Err(e) => self.notice = format!("Series · {e:#}"),
            Ok(Change::Release(draft)) => {
                self.series.release = Some(derivative::Editor::new(*draft))
            }
            Ok(Change::Clip(clip)) => {
                self.series.movie = Some(Movie {
                    draft: clip.clone(),
                    saved: clip,
                    preview: None,
                    frame: 0,
                    texture: None,
                    playing: None,
                })
            }
            Ok(Change::Played) => {}
            Ok(Change::Preview(preview)) => {
                if let Some(movie) = self.series.movie.as_mut() {
                    movie.preview = Some(preview);
                    movie.playing = Some(std::time::Instant::now());
                }
            }
            Ok(Change::Track(track)) => {
                self.series.editor = Some(Editor {
                    draft: track.clone(),
                    saved: track,
                    discard: false,
                    review: false,
                });
            }
            Ok(Change::Exported(name)) => {
                self.notice =
                    format!("Saved {name} in the project. Release settings are unchanged.")
            }
            Ok(Change::Loaded(l)) => self.series.library = Some(l),
            Ok(Change::Added(l)) => {
                self.series.library = Some(l);
                if self.series.draft.kind == Kind::AudienceFeedback {
                    self.series.feedback = Feedback::default();
                }
                self.series.draft.text.clear();
                self.notice = "Draft saved for editorial review.".into();
            }
            Ok(Change::Brief(text)) => {
                let brief = &mut self.plan.script.brief;
                if !brief.is_empty() {
                    brief.push('\n');
                }
                brief.push_str(&text);
                self.tab = Tab::Script;
                self.notice = "Added to the unsaved brief. Review before saving the script.".into();
            }
        }
    }
    pub(super) fn series_ui(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        prepared: Option<&Arc<Prepared>>,
    ) {
        if self.series.release.is_some() {
            self.derivative_ui(ui, runtime, binding);
            return;
        }
        if self.series.movie.is_some() {
            self.movie_ui(ui, runtime, binding);
            return;
        }
        if self.series.editor.is_some() {
            self.track_ui(ui, runtime, binding);
            return;
        }
        ui.strong("Project series");
        ui.weak("Editorial planning only. Each derivative needs its own release review.");
        let state = &mut self.series;
        if !state.requested || ui.small_button("Refresh library").clicked() {
            state.requested = true;
            self.job(runtime, binding, |b, m, r| {
                Ok(Update::Series(b.series(m, r).map(Change::Loaded)))
            });
            return;
        }
        let Some(library) = &state.library else {
            return;
        };
        let version = library.version;
        if let Some(p) = prepared
            && let Some(review) = self.plan.book.current(p)
            && self.plan.script == self.plan.book.script
            && !self.check_failed
        {
            let draft = &mut state.draft;
            if draft.review != review.version {
                draft.review = review.version;
                draft.beat_id.clear();
            }
            ui.separator();
            ui.strong(format!(
                "From {} · review v{}",
                review.video_path, review.version
            ));
            ui.horizontal_wrapped(|ui| {
                for b in &self.plan.script.beats {
                    if let Some(c) = p.transcript().cues().get(b.cue) {
                        ui.selectable_value(
                            &mut draft.beat_id,
                            b.id.clone(),
                            format!("{} · {}", stamp(c.start_ms), b.title),
                        );
                    }
                }
            });
            egui::ComboBox::from_id_salt("series-kind")
                .height(320.0)
                .selected_text(label(draft.kind))
                .show_ui(ui, |ui| {
                    for (kind, title) in KINDS {
                        ui.selectable_value(&mut draft.kind, kind, title);
                    }
                });
            let audience = draft.kind == Kind::AudienceFeedback;
            if audience {
                ui.weak("Added by you · private to this project. No analytics connection.");
                ui.label("Source label");
                ui.add(
                    TextEdit::singleline(&mut state.feedback.source)
                        .desired_width(f32::INFINITY)
                        .hint_text("e.g. Viewer survey, May"),
                );
                ui.label("Exact feedback");
                ui.add(
                    TextEdit::multiline(&mut state.feedback.excerpt)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .hint_text("Paste the selected comment"),
                );
                ui.label("Lesson for a future episode");
                ui.weak("Only the lesson and cut reference go into the script brief.");
            }
            let ready = !audience
                || (!state.feedback.source.trim().is_empty()
                    && !state.feedback.excerpt.trim().is_empty());
            ui.add(
                TextEdit::multiline(&mut draft.text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2)
                    .hint_text("Select a beat and describe what to carry forward"),
            );
            if ui
                .add_enabled(
                    ready && !draft.beat_id.is_empty() && !draft.text.trim().is_empty(),
                    egui::Button::new("Save series draft"),
                )
                .clicked()
            {
                let p = p.clone();
                let draft = draft.clone();
                let feedback = audience.then(|| state.feedback.clone());
                self.job(runtime, binding, move |b, m, r| {
                    let saved = match feedback {
                        Some(evidence) => b.save_feedback(m, r, &p, &draft, &evidence, version),
                        None => b.save_idea(m, r, &p, &draft, version),
                    };
                    Ok(Update::Series(saved.map(Change::Added)))
                });
                return;
            }
        } else {
            ui.label("Approve a cut with a saved script to add new entries.");
        }
        ui.separator();
        ui.checkbox(&mut state.show_closed, "Show closed entries");
        for entry in library.entries.iter().rev() {
            if entry.stage == Stage::Closed && !state.show_closed {
                continue;
            }
            ui.separator();
            ui.strong(format!("{} · {:?}", label(entry.draft.kind), entry.stage));
            if let Some(evidence) = &entry.feedback {
                ui.weak("Manually supplied · private evidence");
                ui.label(&evidence.source);
                ui.label(&evidence.excerpt);
                ui.strong("Lesson for reuse");
            }
            ui.label(&entry.draft.text);
            ui.weak(format!(
                "{} · {} · {}–{} · v{}",
                entry.sources.video,
                entry.title,
                stamp(entry.start_ms),
                stamp(entry.end_ms),
                entry.draft.review
            ));
            ui.push_id(&entry.id, |ui| {
                ui.collapsing("Source revisions", |ui| {
                    ui.label(format!("Episode · {}", entry.episode));
                    ui.label(format!("Video · {}", entry.video));
                    ui.label(format!("Transcript · {}", entry.transcript));
                    ui.label(format!("Script · {}", entry.script));
                });
            });
            let id = entry.id.clone();
            if entry.stage == Stage::Closed {
                continue;
            }
            if state.closing.as_ref() == Some(&id) {
                if ui.button("Confirm close · keep in history").clicked() {
                    self.job(runtime, binding, move |b, m, r| {
                        Ok(Update::Series(
                            b.decide_idea(m, r, &id, Action::Close, version)
                                .map(Change::Loaded),
                        ))
                    });
                    return;
                }
                if ui.button("Cancel").clicked() {
                    state.closing = None;
                }
                continue;
            }
            if entry.stage == Stage::Draft && ui.button("Approve for reuse").clicked() {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.decide_idea(m, r, &id, Action::Approve, version)
                            .map(Change::Loaded),
                    ))
                });
                return;
            }
            if entry.stage == Stage::Approved
                && matches!(entry.draft.kind, Kind::Short | Kind::Opening)
                && ui.button("Edit video segment").clicked()
            {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(b.open_clip(m, r, &id).map(Change::Clip)))
                });
                return;
            }
            if entry.stage == Stage::Approved
                && matches!(entry.draft.kind, Kind::Caption | Kind::Localization)
                && ui.button("Edit timed captions").clicked()
            {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(b.open_track(m, r, &id).map(Change::Track)))
                });
                return;
            }
            if entry.stage == Stage::Approved && ui.button("Append to script brief").clicked() {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.reuse_idea(m, r, &id, version).map(Change::Brief),
                    ))
                });
                return;
            }
            if ui.small_button("Close entry").clicked() {
                state.closing = Some(id);
            }
        }
    }
}

struct Editor {
    saved: Track,
    draft: Track,
    discard: bool,
    review: bool,
}

impl Panel {
    fn track_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(editor) = self.series.editor.as_mut() else {
            return;
        };
        let track = &mut editor.draft;
        let dirty = track.language != editor.saved.language || track.text != editor.saved.text;
        if ui.small_button("Back to series").clicked() {
            if dirty {
                editor.discard = true;
            } else {
                self.series.editor = None;
                self.notice.clear();
                return;
            }
        }
        if editor.discard {
            ui.horizontal(|ui| {
                if ui.button("Discard unsaved track edits").clicked() {
                    self.series.editor = None;
                } else if ui.button("Keep editing").clicked()
                    && let Some(e) = self.series.editor.as_mut()
                {
                    e.discard = false;
                }
            });
            return;
        }
        if let Some(entry) = self
            .series
            .library
            .as_ref()
            .and_then(|l| l.entries.iter().find(|e| e.id == track.entry()))
        {
            ui.strong(format!(
                "{} · {}",
                label(entry.draft.kind),
                entry.sources.video
            ));
            if let Some(evidence) = &entry.feedback {
                ui.weak("Manually supplied · private evidence");
                ui.label(&evidence.source);
                ui.label(&evidence.excerpt);
                ui.strong("Lesson for reuse");
            }
            ui.label(&entry.draft.text);
            ui.weak(format!(
                "{} · {}–{} · source review v{}",
                entry.title,
                stamp(entry.start_ms),
                stamp(entry.end_ms),
                entry.draft.review
            ));
        }
        ui.separator();
        if editor.review {
            ui.strong(format!(
                "Review SRT · {} · v{}",
                track.language, track.version
            ));
            ui.weak("Approval applies only to this local track. No upload is authorized.");
            ui.monospace(&track.text);
            if ui.button("Return to editor").clicked() {
                editor.review = false;
            }
            if ui.button("Approve this track").clicked() {
                let t = track.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.save_track(m, r, &t, true).map(Change::Track),
                    ))
                });
            }
            return;
        }
        field(ui, "Track language", &mut track.language, "en or fr-CA");
        ui.weak("Edit the full track. Keep cue numbers and timing unchanged.");
        let id = egui::Id::new(("series-track", track.entry()));
        ui.add(
            TextEdit::multiline(&mut track.text)
                .id_salt(id)
                .code_editor()
                .desired_width(f32::INFINITY)
                .desired_rows(8),
        );
        let changed = track.language != editor.saved.language || track.text != editor.saved.text;
        if changed || track.version == 0 {
            if track.approved.is_some() {
                ui.weak("Saving changes will clear this track’s approval.");
            }
            if ui
                .add_enabled(changed, egui::Button::new("Save track draft"))
                .clicked()
            {
                let t = track.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.save_track(m, r, &t, false).map(Change::Track),
                    ))
                });
            }
        } else if track.approved.is_some() {
            ui.strong(format!("Approved track · v{}", track.version));
            if ui.button("Open caption release draft").clicked() {
                let id = track.entry().to_owned();
                self.open_delivery(runtime, binding, id);
            } else if ui.button("Export approved SRT").clicked() {
                let t = track.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.export_track(m, r, &t).map(Change::Exported),
                    ))
                });
            }
        } else if ui.button("Review saved track").clicked() {
            editor.review = true;
        }
    }
}

struct Movie {
    saved: Clip,
    draft: Clip,
    preview: Option<Preview>,
    frame: usize,
    texture: Option<(usize, egui::TextureHandle)>,
    playing: Option<std::time::Instant>,
}
impl Movie {
    fn play(&mut self, ui: &mut Ui) {
        let Some(preview) = &self.preview else { return };
        const SIZE: usize = 320 * 180 * 3;
        let count = preview.frames.len() / SIZE;
        if count == 0 {
            return;
        }
        if let Some(start) = self.playing {
            let index = (start.elapsed().as_millis() / 250) as usize;
            self.frame = index.min(count - 1);
            if index >= count {
                self.playing = None;
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if self.texture.as_ref().is_none_or(|(i, _)| *i != self.frame) {
            let bytes = &preview.frames[self.frame * SIZE..(self.frame + 1) * SIZE];
            let image = egui::ColorImage::from_rgb([320, 180], bytes);
            self.texture = Some((
                self.frame,
                ui.ctx()
                    .load_texture("clip", image, egui::TextureOptions::LINEAR),
            ));
        }
        if let Some((_, tex)) = &self.texture {
            let w = ui.available_width().min(320.);
            ui.image((tex.id(), egui::vec2(w, w * 9. / 16.)));
        }
        ui.horizontal_wrapped(|ui| {
            if self.playing.is_some() {
                if ui.button("Pause").clicked() {
                    self.playing = None;
                }
            } else if ui.button("Replay").clicked() {
                self.playing = Some(std::time::Instant::now());
            }
            if ui
                .add(egui::Slider::new(&mut self.frame, 0..=count - 1).show_value(false))
                .changed()
            {
                self.playing = None;
            }
            ui.weak(format!(
                "{:.2} s · silent preview · 4 fps",
                self.frame as f32 / 4.
            ));
        });
    }
}
impl Panel {
    fn movie_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(movie) = self.series.movie.as_mut() else {
            return;
        };
        if ui.small_button("Back to series").clicked() {
            self.series.movie = None;
            self.notice.clear();
            return;
        }
        let c = &mut movie.draft;
        let Some(e) = self
            .series
            .library
            .as_ref()
            .and_then(|l| l.entries.iter().find(|e| e.id == c.entry()))
        else {
            return;
        };
        ui.strong(format!("{} · {}", label(e.draft.kind), e.sources.video));
        ui.label(&e.draft.text);
        ui.weak(format!(
            "{} · {}–{} · source review v{}",
            e.title,
            stamp(e.start_ms),
            stamp(e.end_ms),
            e.draft.review
        ));
        ui.horizontal_wrapped(|ui| {
            ui.label("Start");
            ui.add(
                egui::DragValue::new(&mut c.start_ms)
                    .speed(100)
                    .range(e.start_ms..=e.end_ms)
                    .suffix(" ms"),
            );
            ui.label("End");
            ui.add(
                egui::DragValue::new(&mut c.end_ms)
                    .speed(100)
                    .range(e.start_ms..=e.end_ms)
                    .suffix(" ms"),
            );
        });
        let length = c.end_ms.saturating_sub(c.start_ms);
        ui.weak(format!(
            "{:.3} s · choose 1–60 seconds within this beat",
            length as f64 / 1000.
        ));
        let changed = *c != movie.saved;
        if changed || c.version == 0 {
            movie.playing = None;
            if changed && c.version > 0 {
                ui.label("Rendering replaces the saved segment and clears approval.");
            }
            if ui
                .add_enabled(
                    (1000..=60000).contains(&length),
                    egui::Button::new("Render segment"),
                )
                .clicked()
            {
                let draft = c.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.render_clip(m, r, &draft).map(Change::Clip),
                    ))
                });
            } else if changed && ui.button("Reset range").clicked() {
                *c = movie.saved.clone();
            }
            return;
        }
        ui.separator();
        ui.weak(format!(
            "Render v{} · {}",
            c.version,
            c.output_hash().chars().take(16).collect::<String>()
        ));
        if movie.preview.is_none() && ui.button("Preview rendered video").clicked() {
            let clip = c.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Series(
                    b.preview_clip(m, r, &clip).map(Change::Preview),
                ))
            });
            return;
        }
        if ui
            .button("Play full video in FFplay")
            .on_hover_text("Opens a local player with audio if present. Press Q to close.")
            .clicked()
        {
            movie.playing = None;
            let clip = c.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Series(
                    b.play_clip(m, r, &clip).map(|()| Change::Played),
                ))
            });
            return;
        }
        movie.play(ui);
        if movie.saved.approved {
            if ui.button("Open video release draft").clicked() {
                let id = movie.saved.entry().to_owned();
                self.open_delivery(runtime, binding, id);
            } else if ui.button("Export approved MP4").clicked() {
                let clip = movie.saved.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.export_clip(m, r, &clip).map(Change::Exported),
                    ))
                });
            }
        } else if movie.preview.is_some() {
            ui.weak("Local approval only. No upload is authorized.");
            if ui.button("Approve this render").clicked()
                && let Some(preview) = movie.preview.take()
            {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Series(
                        b.approve_clip(m, r, &preview).map(Change::Clip),
                    ))
                });
            }
        }
    }
}
