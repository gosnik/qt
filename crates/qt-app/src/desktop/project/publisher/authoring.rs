use super::*;
use qt_runtime::qt_extensions::workbench::publisher::authoring::{
    Beat, CueMatch, Decision, MatchKind, Note, Review, Revision, Shot, Status,
};

#[derive(Default)]
pub(super) struct State {
    pub(super) book: Book,
    pub(super) previous: Option<Box<history::Snapshot>>,
    pub(super) assistance: Option<assistance::Draft>,
    pub(super) footage: Option<footage::Picker>,
    pub(super) claims: claims::Draft,
    importing: bool,
    import_path: String,
    pub(super) replace_brief: bool,
    pub(super) replace_lines: std::collections::BTreeSet<String>,
    pub(super) import_preview: Option<Box<ScriptImport>>,
    pub(super) matches: Option<Box<Alignment>>,
    pub(super) chosen: std::collections::BTreeSet<usize>,
    note: Note,
    feedback_path: String,
    pub(super) returned: Vec<Note>,
    revision: Revision,
    pub(super) script: Script,
    pub(super) selected: usize,
    pub(super) open_source: Option<(String, String, u64)>,
    pub(super) decision: Decision,
}
impl State {
    pub(super) fn unsaved_script(&self) -> bool {
        !self.importing && self.footage.is_none() && self.script != self.book.script
    }

    pub(super) fn review_version(&self, p: &Prepared) -> Option<u64> {
        self.book.current(p).map(|r| r.version)
    }
    pub(super) fn checking(&self, tab: Tab, pending: bool) -> bool {
        tab == Tab::Cut && pending && !self.book.history.is_empty()
    }
    pub(super) fn noted(&mut self, book: Book) {
        self.book = book;
        self.note.text.clear();
    }
    pub(super) fn load(&mut self, book: Book) {
        self.previous = None;
        self.assistance = None;
        self.claims = Default::default();
        self.footage = None;
        self.importing = false;
        self.import_preview = None;
        self.matches = None;
        self.note = Note::default();
        self.returned.clear();
        self.feedback_path = "feedback.json".into();
        self.revision = Revision::default();
        if let Some(last) = book.history.last() {
            self.revision.wording.clone_from(&last.decision.wording);
            self.revision.visual.clone_from(&last.decision.visual);
        }
        self.script = book.script.clone();
        self.book = book;
        self.decision = Decision::default();
    }
}

pub(super) fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}", ms / 60000, ms / 1000 % 60)
}

pub(super) fn precise(ms: u64) -> String {
    format!("{}.{:03}", stamp(ms), ms % 1000)
}

fn cue_label(first: usize, last: usize) -> String {
    if first == last {
        format!("cue {}", first.saturating_add(1))
    } else {
        format!(
            "cues {}–{}",
            first.saturating_add(1),
            last.saturating_add(1)
        )
    }
}

impl Panel {
    fn import_script(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        files: &crate::files::Files,
    ) {
        ui.strong("Import Markdown script");
        if ui.button("Cancel import").clicked() {
            self.plan.importing = false;
            self.plan.import_preview = None;
            self.notice.clear();
            return;
        }
        if self.plan.script != self.plan.book.script {
            ui.label("Save the current shot plan before importing.");
            return;
        }
        let saved = |path: &str| {
            !files
                .open_documents()
                .get(Path::new(path))
                .is_some_and(|d| d.dirty() || d.saving() || d.conflict())
        };
        if let Some(preview) = &self.plan.import_preview {
            ui.label(preview.source());
            ui.collapsing(
                format!("Source revision · {}", &preview.hash()[..12]),
                |ui| {
                    ui.monospace(preview.hash());
                },
            );
            let saved_script = &self.plan.book.script;
            if !saved_script.beats.is_empty() {
                ui.weak(
                    "Use the incoming order. Keep saved wording unless you select a replacement.",
                );
            }
            if !saved_script.beats.is_empty() && saved_script.brief != preview.script().brief {
                ui.label(format!("Saved promise · {}", saved_script.brief));
                ui.checkbox(&mut self.plan.replace_brief, "Use incoming promise");
            }
            ui.strong(&preview.script().brief);
            for (i, beat) in preview.script().beats.iter().enumerate() {
                ui.separator();
                ui.strong(format!("{} · {}", i + 1, beat.title));
                if let Some(original) = saved_script
                    .beats
                    .iter()
                    .find(|b| b.id == beat.id && b.line != beat.line)
                {
                    ui.label(format!("Saved · {}", original.line));
                    let mut replace = self.plan.replace_lines.contains(&beat.id);
                    if ui
                        .push_id(&beat.id, |ui| {
                            ui.checkbox(&mut replace, "Use incoming line")
                        })
                        .inner
                        .changed()
                    {
                        if replace {
                            self.plan.replace_lines.insert(beat.id.clone());
                        } else {
                            self.plan.replace_lines.remove(&beat.id);
                        }
                    }
                }
                ui.label(&beat.line);
                ui.weak(format!(
                    "{} s estimate · {} {}",
                    beat.seconds,
                    beat.shots.len(),
                    if beat.shots.len() == 1 {
                        "shot"
                    } else {
                        "shots"
                    }
                ));
            }
            ui.separator();
            ui.label("Saving updates this episode’s script and expires its cut review. The Markdown file and release metadata stay unchanged.");
            if !saved(preview.source()) {
                ui.label("Save the Markdown source and preview again.");
                self.plan.import_preview = None;
            } else if ui.button("Save imported script").clicked()
                && let Some(preview) = self.plan.import_preview.take()
            {
                let marker = files
                    .open_documents()
                    .get(Path::new(preview.source()))
                    .map(|doc| doc.revision_marker());
                let book = self.plan.book.clone();
                let replace_brief = self.plan.replace_brief;
                let replace_lines = std::mem::take(&mut self.plan.replace_lines);
                self.job(runtime, binding, move |b, m, r| {
                    let preview = preview.reconcile(&book, replace_brief, &replace_lines)?;
                    let current = || marker.is_none_or(|m| m.upgrade().is_some());
                    Ok(Update::Plan(
                        Box::new(b.save_script_import_if_current(m, r, &preview, current)?),
                        false,
                    ))
                });
            }
        } else {
            ui.label("Use # for the audience promise and ## for each beat. Write the spoken lines below each beat.");
            ui.weak("Reimport keeps shots and timing for the same named beats in this file.");
            field(
                ui,
                "Project Markdown file",
                &mut self.plan.import_path,
                "script.md",
            );
            let path = self.plan.import_path.trim().to_owned();
            if !saved(&path) {
                ui.label("Save the Markdown source before previewing.");
            } else if ui.button("Preview script").clicked() {
                let version = self.plan.book.version;
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::ScriptPreview(Box::new(
                        b.preview_script_import(m, r, version, &path)?,
                    )))
                });
            }
        }
    }

    pub(super) fn script(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        prepared: Option<Arc<Prepared>>,
        files: &crate::files::Files,
    ) {
        if self.plan.footage.is_some() {
            self.footage_ui(ui, runtime, binding);
            return;
        }
        if self.plan.importing {
            self.import_script(ui, runtime, binding, files);
            return;
        }
        if let Some(p) = &prepared
            && self.plan.script == self.plan.book.script
            && !self.plan.script.beats.is_empty()
        {
            if self
                .plan
                .matches
                .as_ref()
                .is_some_and(|a| a.matches(p, self.plan.book.version))
            {
                self.match_review(ui, runtime, binding, p.clone());
                return;
            }
            if ui
                .button("Match beats to cut")
                .on_hover_text("Compare the saved script with timed text locally")
                .clicked()
            {
                let version = self.plan.book.version;
                let p = p.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Matches(Box::new(
                        b.align_script(m, r, &p, version)?,
                    )))
                });
                return;
            }
        }
        self.plan.matches = None;
        let p = prepared.as_deref();
        let plan = &mut self.plan;
        let script = &mut plan.script;
        ui.label("Audience promise");
        ui.add(
            TextEdit::multiline(&mut script.brief)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("What will the audience see or learn?"),
        );
        let mut selected = plan.selected;
        ui.horizontal_wrapped(|ui| {
            if let Some(p) = p
                && script.beats.is_empty()
                && ui.button("Start from timed cues").clicked()
            {
                script.beats = Script::from_cut(p).beats;
                selected = 0;
            }
            if ui
                .add_enabled(
                    *script == plan.book.script,
                    egui::Button::new("Import Markdown script"),
                )
                .on_disabled_hover_text("Save your current script first")
                .clicked()
            {
                plan.importing = true;
                if plan.import_path.is_empty() {
                    plan.import_path = "script.md".into();
                }
            }
            if script.beats.len() < 100 && ui.button("Add beat").clicked() {
                selected = script.beats.len();
                script.beats.push(Beat::new(selected));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, b) in script.beats.iter().enumerate() {
                ui.selectable_value(&mut selected, i, format!("{} · {}", i + 1, b.title));
            }
        });
        if script.beats.is_empty() {
            return;
        }
        selected = selected.min(script.beats.len() - 1);
        ui.horizontal(|ui| {
            if selected > 0 && ui.button("Move earlier").clicked() {
                script.beats.swap(selected, selected - 1);
                selected -= 1;
            }
            if selected + 1 < script.beats.len() && ui.button("Move later").clicked() {
                script.beats.swap(selected, selected + 1);
                selected += 1;
            }
        });
        plan.selected = selected;
        let can_suggest = *script == plan.book.script;
        let beat = &mut script.beats[selected];
        ui.push_id(beat.id.clone(), |ui| {
            field(ui, "Chapter / objective", &mut beat.title, "Chapter title");
            ui.label("Script");
            ui.add(
                TextEdit::multiline(&mut beat.line)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            field(ui, "Project source", &mut beat.source, "brief.md");
            let saved = plan
                .book
                .script
                .beats
                .iter()
                .any(|b| b.id == beat.id && b.source == beat.source);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(saved, egui::Button::new("Open source"))
                    .on_disabled_hover_text("Save the script to verify this source first")
                    .clicked()
                {
                    plan.open_source =
                        Some((beat.source.clone(), beat.id.clone(), plan.book.version));
                }
                if ui
                    .add_enabled(can_suggest, egui::Button::new("Suggest beats and shots"))
                    .on_disabled_hover_text("Save the script before requesting suggestions")
                    .clicked()
                {
                    plan.assistance = Some(assistance::Draft::new(beat.id.clone()));
                    self.notice.clear();
                }
            });
            claims::plan(ui, beat);
            ui.horizontal_wrapped(|ui| {
                ui.label("Estimate");
                ui.add(
                    egui::DragValue::new(&mut beat.seconds)
                        .range(1..=86400)
                        .suffix(" s"),
                );
                if let Some(p) = p {
                    let count = p.transcript().cues().len();
                    let mut first = beat.cue.saturating_add(1).clamp(1, count);
                    ui.label("First cue");
                    if ui
                        .add(egui::DragValue::new(&mut first).range(1..=count))
                        .changed()
                    {
                        let end = beat
                            .last_cue
                            .unwrap_or(first - 1)
                            .clamp(first - 1, count - 1);
                        beat.assign(first - 1, end);
                    }
                    let mut last = beat.last().saturating_add(1).clamp(first, count);
                    ui.label("Last");
                    if ui
                        .add(egui::DragValue::new(&mut last).range(first..=count))
                        .changed()
                    {
                        beat.assign(first - 1, last - 1);
                    }
                    if let Some(range) = beat.range(p.transcript()) {
                        ui.weak(format!(
                            "{}–{} · {}",
                            precise(range.start),
                            precise(range.end),
                            p.sources().video
                        ));
                    } else if ui.button("Reset missing cues").clicked() {
                        beat.assign(first - 1, first - 1);
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong("Shots");
                if ui.button("Add shot").clicked() {
                    beat.shots.push(Shot::default());
                }
            });
            let mut earlier = None;
            let cut = p.and_then(|p| {
                beat.range(p.transcript())
                    .map(|range| (p.sources().video.as_str(), range))
            });
            for (i, shot) in beat.shots.iter_mut().enumerate() {
                ui.push_id(egui::Id::new(&shot.id), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(TextEdit::singleline(&mut shot.role).desired_width(122.));
                        for status in [Status::Planned, Status::Captured, Status::Pickup] {
                            ui.selectable_value(&mut shot.status, status, format!("{status:?}"));
                        }
                        ui.checkbox(&mut shot.required, "Required");
                        if ui
                            .small_button(if shot.footage.is_some() {
                                "View footage"
                            } else {
                                "Link footage"
                            })
                            .clicked()
                        {
                            plan.footage = Some(footage::Picker::for_shot(shot, cut.clone()));
                        }
                        if i > 0 && ui.small_button("Earlier").clicked() {
                            earlier = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = earlier {
                beat.shots.swap(i, i - 1);
            }
            ui.collapsing("Beat and shot IDs", |ui| {
                ui.monospace(&beat.id);
                for s in &beat.shots {
                    ui.monospace(&s.id);
                }
            });
        });
        let shots = script.beats.iter().flat_map(|b| &b.shots);
        ui.weak(format!(
            "{} planned · {} pickups",
            shots
                .clone()
                .filter(|s| s.status == Status::Planned)
                .count(),
            shots.filter(|s| s.status == Status::Pickup).count()
        ));
        let mut gaps = Vec::new();
        for (index, beat) in script.beats.iter().enumerate() {
            if beat.source.trim().is_empty() {
                gaps.push((index, "Add source", ""));
            }
            for item in &beat.claims {
                if item.quote.trim().is_empty() {
                    gaps.push((index, "Unsourced claim", item.claim.as_str()));
                }
                if !beat.line.contains(&item.claim) {
                    gaps.push((index, "Changed claim", item.claim.as_str()));
                }
            }
            for shot in &beat.shots {
                if shot.status == Status::Pickup {
                    gaps.push((
                        index,
                        if shot.required {
                            "Required pickup"
                        } else {
                            "Pickup"
                        },
                        shot.role.as_str(),
                    ));
                } else if shot.required && shot.status == Status::Planned {
                    gaps.push((index, "Missing shot", shot.role.as_str()));
                }
            }
        }
        if !gaps.is_empty() {
            egui::CollapsingHeader::new(format!("To check · {}", gaps.len()))
                .id_salt("shot-coverage")
                .show(ui, |ui| {
                    for (index, issue, role) in gaps {
                        let beat = &script.beats[index];
                        let title = if beat.title.is_empty() {
                            "Untitled"
                        } else {
                            &beat.title
                        };
                        let label = format!("{} · {title} · {issue} {role}", index + 1);
                        if ui.link(label.trim_end()).clicked() {
                            plan.selected = index;
                            ui.ctx().request_repaint();
                        }
                    }
                });
        }
        if *script != plan.book.script {
            plan.claims = Default::default();
            plan.decision = Decision::default();
            if !plan.book.history.is_empty() {
                ui.label("Script changed · review required");
            }
        }
        if *script == plan.book.script {
            // Reconfirm a changed source even if the beat text is identical.
            let history = plan.book.previous_script.is_some();
            ui.horizontal_wrapped(|ui| {
                self.save_script_button(ui, runtime, binding);
                if history && ui.button("Previous scripts").clicked() {
                    self.earlier_script(runtime, binding);
                }
            });
        }
    }

    pub(super) fn save_script_button(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        if ui.button("Save reviewed script").clicked() {
            let script = self.plan.script.clone();
            let version = self.plan.book.version;
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Plan(
                    Box::new(b.save_script(m, r, &script, version)?),
                    false,
                ))
            });
        }
    }

    fn match_review(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        p: Arc<Prepared>,
    ) {
        let plan = &mut self.plan;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Match beats to cut");
            if ui.button("Back to script").clicked() {
                plan.matches = None;
            }
        });
        let Some(matches) = plan.matches.as_ref() else {
            return;
        };
        ui.weak(
            "Check the wording and select timing changes. Visual checks stay in Final-cut review.",
        );
        let mut assigned = Vec::<(usize, std::ops::Range<u64>)>::new();
        let mut conflict = false;
        for (i, (beat, row)) in plan.script.beats.iter().zip(matches.rows()).enumerate() {
            ui.separator();
            ui.strong(format!(
                "{} · {} · {}",
                i + 1,
                beat.title,
                cue_label(beat.cue, beat.last())
            ));
            ui.label(format!("Script · {}", beat.line));
            let mut cue = (beat.cue, beat.last());
            match *row {
                CueMatch::Missing => {
                    ui.label("No close wording · match manually");
                }
                CueMatch::Ambiguous => {
                    ui.label("Multiple equally close cues · match manually");
                }
                CueMatch::Found(index, last, kind) => {
                    let Some(range) = p.transcript().cue_range(index, last) else {
                        return;
                    };
                    let proposed = cue_label(index, last);
                    let label = match kind {
                        MatchKind::Exact => "Exact words",
                        MatchKind::Similar => "Similar words",
                        MatchKind::Title => "Title only",
                    };
                    ui.weak(format!(
                        "{label} · {proposed} · {}–{}",
                        precise(range.start),
                        precise(range.end)
                    ));
                    for item in &p.transcript().cues()[index..=last] {
                        ui.label(&item.text);
                    }
                    if (index, last) != cue {
                        let mut checked = plan.chosen.contains(&i);
                        if ui
                            .checkbox(&mut checked, format!("Use {proposed}"))
                            .changed()
                        {
                            if checked {
                                plan.chosen.insert(i);
                            } else {
                                plan.chosen.remove(&i);
                            }
                        }
                        if checked {
                            cue = (index, last);
                        }
                    } else {
                        ui.weak("Already assigned");
                    }
                }
            }
            if let Some(range) = p.transcript().cue_range(cue.0, cue.1) {
                if let Some((previous, _)) = assigned
                    .iter()
                    .find(|(_, r)| r.start < range.end && range.start < r.end)
                {
                    conflict = true;
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Overlaps beat {}", previous + 1),
                    );
                }
                assigned.push((i, range));
            } else {
                conflict = true;
                ui.colored_label(ui.visuals().warn_fg_color, "Missing cue range");
            }
        }
        ui.separator();
        if ui
            .add_enabled(
                !conflict && !plan.chosen.is_empty(),
                egui::Button::new("Apply to script draft"),
            )
            .clicked()
            && let Some(matches) = plan.matches.take()
        {
            let chosen = plan.chosen.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Matched(
                    b.apply_alignment(m, r, &p, &matches, &chosen)?,
                ))
            });
        }
    }

    pub(super) fn cut(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        p: Arc<Prepared>,
    ) {
        let plan = &mut self.plan;
        let script = &plan.script;
        if script.beats.is_empty() || *script != plan.book.script {
            ui.label("Save your reviewed script and shots before comparing the cut.");
            return;
        }
        let version = plan.book.version;
        let check = ui
            .horizontal_wrapped(|ui| {
                ui.strong(&script.brief);
                ui.small_button("Check coverage").clicked()
            })
            .inner;
        if check {
            let chapters = self.draft.metadata.copy.chapters.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Coverage(Box::new(
                    b.coverage(m, r, &p, version, &chapters)?,
                )))
            });
            return;
        }
        ui.collapsing("Revisions and previous reviews", |ui| {
            ui.label(format!(
                "Script · {}",
                script.revision().unwrap_or_default()
            ));
            ui.label(format!("Video · {}", p.video_hash()));
            ui.label(format!("Transcript · {}", p.transcript().revision()));
            for review in plan.book.history.iter().rev() {
                ui.collapsing(
                    format!("v{} · {}", review.version, review.video_path),
                    |ui| {
                        ui.label(&review.script);
                        ui.label(&review.video);
                        ui.label(&review.transcript);
                        for quote in &review.quotes {
                            ui.label(quote);
                        }
                        for item in &review.claims {
                            ui.push_id(&item.id, |ui| claims::evidence(ui, item));
                        }
                        ui.label(&review.decision.visual);
                        ui.label(&review.decision.wording);
                        accepted(ui, review);
                        for (index, n) in review.notes.iter().enumerate() {
                            ui.label(format!("#{} · {}", index + 1, note_label(n)));
                        }
                    },
                );
            }
        });
        let current = plan.book.current(&p);
        if !plan.book.history.is_empty() && (current.is_none() || self.check_failed) {
            ui.label("Stale or unchecked review · recheck the cut and sources");
        }
        let mut estimate = 0;
        let mut capture = None;
        for beat in &script.beats {
            let Some(c) = beat.range(p.transcript()) else {
                ui.label("Match missing cues in Script & shots");
                return;
            };
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&beat.title);
                ui.weak(format!("Plan {} · cut", stamp(estimate)));
                let range = format!("{}–{}", precise(c.start), precise(c.end));
                if ui.button(&range).clicked() {
                    capture = Some((beat.cue, range));
                }
                if ui
                    .link(&beat.source)
                    .on_hover_text("Open the saved script source")
                    .clicked()
                {
                    plan.open_source = Some((beat.source.clone(), beat.id.clone(), version));
                }
            });
            estimate += u64::from(beat.seconds) * 1000;
            let Some(text) = p.transcript().cue_text(beat.cue, beat.last()) else {
                return;
            };
            let actual = text
                .split_once('\n')
                .filter(|(heading, _)| heading.trim().eq_ignore_ascii_case(beat.title.trim()))
                .map_or(text.as_str(), |(_, line)| line);
            let changed = !beat.line.split_whitespace().eq(actual.split_whitespace());
            let frame = self
                .frame
                .as_ref()
                .filter(|(_, label)| *label == format!("{}–{}", precise(c.start), precise(c.end)));
            let show_frame = |ui: &mut Ui| {
                if let Some((texture, title)) = frame {
                    let w = ui.available_width().min(360.);
                    ui.image((texture.id(), egui::vec2(w, w * 9. / 16.)));
                    ui.weak(format!("Frame at range start · {title}"));
                }
            };
            if ui.available_width() >= 510. {
                ui.columns(2, |columns| {
                    columns[0].strong("Planned");
                    columns[0].label(&beat.line);
                    columns[1].strong("In the cut");
                    if changed {
                        columns[1].colored_label(columns[1].visuals().warn_fg_color, actual);
                    } else {
                        columns[1].label(actual);
                    }
                    show_frame(&mut columns[1]);
                });
            } else {
                if changed {
                    ui.label(format!("Script · {}", beat.line));
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Cut · {actual}"));
                } else {
                    ui.label(actual);
                }
                show_frame(ui);
            }
            ui.push_id(&beat.id, |ui| {
                if let Some(review) = current {
                    for item in review.claims.iter().filter(|c| c.beat_id == beat.id) {
                        ui.push_id(&item.id, |ui| {
                            ui.collapsing("Reviewed evidence", |ui| claims::evidence(ui, item));
                        });
                    }
                } else {
                    plan.claims.row(ui, beat);
                }
            });
            for shot in &beat.shots {
                if let Some(link) = &shot.footage {
                    ui.weak(format!(
                        "{} · {} · {}–{}",
                        shot.role,
                        link.path,
                        precise(link.start_ms),
                        precise(link.end_ms)
                    ));
                }
                if shot.required && shot.status != Status::Captured {
                    let issue = if shot.status == Status::Pickup {
                        "Required pickup"
                    } else {
                        "Missing required shot"
                    };
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("{issue} · {}", shot.role),
                    );
                } else if shot.status == Status::Pickup {
                    ui.label(format!("Pickup · {}", shot.role));
                }
            }
        }
        if let Some((index, title)) = capture {
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Frame(b.preview(m, r, &p, Some(index))?, title))
            });
            return;
        }
        ui.separator();
        if let Some(review) = current
            && !self.check_failed
        {
            ui.strong(format!("Cut review approved · v{version}"));
            if review.claims.is_empty() {
                ui.weak("No source quotes were checked in this review.");
            }
            accepted(ui, review);
            ui.label(&review.decision.wording);
            ui.label(&review.decision.visual);
            if let Ok(text) = p.transcript().chapters(&review.chapters) {
                ui.monospace(text);
            }
            let sheet = ui.button("Export production sheet")
                .on_hover_text("Save a new JSON file in the project folder with shots, pickups, source paths and cut markers.").clicked();
            let chapters = ui.button("Copy approved chapters to metadata").clicked();
            let action =
                egui::CollapsingHeader::new(format!("Reviewer feedback ({})", review.notes.len()))
                    .id_salt(("cut-feedback", version))
                    .show(ui, |ui| {
                        if let Some(path) = blender(
                            ui,
                            &mut plan.feedback_path,
                            &mut plan.returned,
                            &mut plan.note,
                        ) {
                            return Some(Feedback::Preview(path));
                        }
                        feedback(ui, script, &p, review, &mut plan.note, &mut plan.revision)
                    })
                    .body_returned
                    .flatten();
            if sheet {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Sheet(b.export_sheet(m, r, &p, version)))
                });
            } else if chapters {
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Chapters(b.handoff(m, r, &p, version)?))
                });
            } else if let Some(action) = action {
                self.job(runtime, binding, move |b, m, r| match action {
                    Feedback::Preview(path) => {
                        Ok(Update::Blender(b.preview_blender(m, r, &p, version, &path)))
                    }
                    Feedback::Save(n) => {
                        Ok(Update::Noted(Box::new(b.add_note(m, r, &p, version, &n)?)))
                    }
                    Feedback::Accept(d) => Ok(Update::Plan(
                        Box::new(b.revise_cut(m, r, &p, version, &d)?),
                        true,
                    )),
                });
            }
            return;
        }
        ui.weak(format!(
            "{} of {} beats with source evidence",
            plan.claims
                .accepted
                .iter()
                .map(|c| &c.beat_id)
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            script.beats.len()
        ));
        let d = &mut plan.decision;
        if script.moved() {
            ui.checkbox(
                &mut d.intentional_order,
                "The changed beat order is intentional",
            );
        }
        field(
            ui,
            "Wording decision",
            &mut d.wording,
            "Which changes are intentional?",
        );
        field(
            ui,
            "Visual check · author finding",
            &mut d.visual,
            "Check the promise against the actual video",
        );
        ui.checkbox(
            &mut d.timing,
            "Approve chapter starts from the matched cut cues",
        );
        if ui.button("Approve cut review").clicked() {
            let d = d.clone();
            let selected = plan.claims.accepted.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Plan(
                    Box::new(b.approve_cut_with_claims(m, r, &p, &d, version, &selected)?),
                    true,
                ))
            });
        }
    }
}

enum Feedback {
    Preview(String),
    Save(Note),
    Accept(Revision),
}

fn note_label(n: &Note) -> String {
    format!(
        "{}.{:03} · {} · {}",
        stamp(n.at_ms),
        n.at_ms % 1000,
        n.author,
        n.text
    )
}

fn accepted(ui: &mut Ui, review: &Review) {
    if let Some(change) = &review.revision {
        let refs = change
            .accepted
            .iter()
            .map(|i| format!("#{}", i.saturating_add(1)))
            .collect::<Vec<_>>()
            .join(", ");
        ui.weak(format!(
            "Accepted {refs} from v{}",
            review.version.saturating_sub(1)
        ));
    }
}

fn feedback(
    ui: &mut Ui,
    script: &Script,
    p: &Prepared,
    review: &Review,
    note: &mut Note,
    revision: &mut Revision,
) -> Option<Feedback> {
    ui.weak("Private notes · select a beat and a time in the cut");
    ui.horizontal_wrapped(|ui| {
        for b in &script.beats {
            let Some(c) = p.transcript().cues().get(b.cue) else {
                continue;
            };
            if ui
                .selectable_label(note.beat_id == b.id, &b.title)
                .clicked()
                || note.beat_id.is_empty()
            {
                note.beat_id.clone_from(&b.id);
                note.at_ms = c.start_ms;
            }
        }
    });
    let beat = script.beats.iter().find(|b| b.id == note.beat_id)?;
    let range = beat.range(p.transcript())?;
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{} · {}", beat.title, stamp(note.at_ms)));
        ui.add(
            egui::DragValue::new(&mut note.at_ms)
                .range(range.start..=range.end.saturating_sub(1))
                .suffix(" ms"),
        );
    });
    field(ui, "Reviewer", &mut note.author, "Name");
    field(ui, "Note", &mut note.text, "What needs attention here?");
    if ui
        .add_enabled(
            !note.author.trim().is_empty() && !note.text.trim().is_empty(),
            egui::Button::new("Save private note"),
        )
        .clicked()
    {
        return Some(Feedback::Save(note.clone()));
    }
    if review.notes.is_empty() {
        return None;
    }
    ui.separator();
    ui.strong("Apply feedback to a new review");
    for (i, n) in review.notes.iter().enumerate() {
        let mut selected = revision.accepted.contains(&i);
        if ui
            .checkbox(&mut selected, format!("#{} · {}", i + 1, note_label(n)))
            .changed()
        {
            revision.accepted.retain(|v| *v != i);
            if selected {
                revision.accepted.push(i);
            }
        }
    }
    if !revision.accepted.is_empty() {
        field(
            ui,
            "Revised wording decision",
            &mut revision.wording,
            "Updated finding",
        );
        field(
            ui,
            "Revised visual check",
            &mut revision.visual,
            "Updated finding",
        );
        ui.weak("All notes stay with this revision. Timing and release metadata stay unchanged.");
        let changed = revision.wording.trim() != review.decision.wording.trim()
            || revision.visual.trim() != review.decision.visual.trim();
        if ui
            .add_enabled(
                changed
                    && !revision.visual.trim().is_empty()
                    && !revision.wording.trim().is_empty()
                    && note.text.is_empty(),
                egui::Button::new("Accept and approve new review"),
            )
            .clicked()
        {
            return Some(Feedback::Accept(revision.clone()));
        }
    }
    None
}

fn blender(
    ui: &mut Ui,
    path: &mut String,
    returned: &mut Vec<Note>,
    note: &mut Note,
) -> Option<String> {
    ui.collapsing("From Blender Video Sequencer", |ui| {
        ui.weak("Open the JSON returned by sdk/publisher-blender.py");
        if ui
            .add(
                TextEdit::singleline(path)
                    .desired_width(f32::INFINITY)
                    .hint_text("Project-relative feedback path"),
            )
            .changed()
        {
            returned.clear();
        }
        if ui.button("Preview Blender notes").clicked() {
            returned.clear();
            return Some(path.clone());
        }
        for n in returned {
            ui.label(note_label(n));
            if ui
                .add_enabled(note.text.is_empty(), egui::Button::new("Use as draft"))
                .on_disabled_hover_text("Save or clear the current note first")
                .clicked()
            {
                *note = n.clone();
            }
        }
        None
    })
    .body_returned
    .flatten()
}
