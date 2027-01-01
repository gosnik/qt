//! A margin note belongs to one conversation and one working revision.
//! The review floats over the workspace so it never replaces a pinned pane.
use super::*;
use crate::files::{Files, Guidance};
use qt_core::documents::Revision;

pub(super) struct Note {
    path: PathBuf,
    session: Revision,
    revision: Revision,
    range: [usize; 2],
    passage: String,
    request: String,
    submitted: Option<(usize, String)>,
    lookup: Option<StyleReply>,
    guidance: Option<Guidance>,
    include_style: bool,
    checking: Option<(u64, StyleReply)>,
    warning: Option<String>,
    focus: bool,
    rewrite: bool,
    edits: Option<Vec<(qt_novel::Suggestion, Decision)>>,
    applied: Vec<usize>,
    original: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Pending,
    Accepted,
    Rejected,
}

const ADVICE: &str = "Offer one brief suggestion about clarity, voice or continuity.";
const REWRITE: &str = "Line edit for clarity while preserving my voice.";

impl Note {
    fn prompt(&self) -> String {
        let mut prompt = format!(
            "Editorial review only. Do not edit the document.\n{}",
            self.request
        );
        if self.include_style
            && let Some(style) = &self.guidance
        {
            prompt.push_str("\n\n");
            prompt.push_str(&style.notes);
        }
        if self.rewrite {
            prompt.push_str("\nReturn only the revised passage as plain prose, without commentary, quotes around it or code fences. Preserve all unchanged wording and paragraph breaks.");
        }
        format!("{prompt}\n\n{}", self.passage)
    }

    fn style(&mut self, ui: &mut egui::Ui) {
        if let Some(rx) = &self.lookup {
            match rx.try_recv() {
                Ok(Ok(notes)) => self.guidance = notes,
                Err(async_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(80));
                    return;
                }
                _ => self.warning = Some("Writer Style unavailable. No guidance attached.".into()),
            }
            self.lookup = None;
        }
        if let Some(style) = &self.guidance {
            if style.stale {
                ui.weak("Writer Style sources changed. Refresh your profile before including it.");
            } else {
                ui.checkbox(&mut self.include_style, "Include approved Writer Style");
                if self.include_style {
                    ui.label(&style.notes);
                }
            }
        }
    }
}

impl Chat {
    fn start_note(&mut self, files: &Files) {
        let Some(path) = files.selected_path() else {
            return;
        };
        let Some(doc) = files.open_documents().get(&path) else {
            return;
        };
        let Some(range) = files.atlas_selection() else {
            return;
        };
        let Some(passage) = files.review_excerpt() else {
            if let Some(reason) = files.review_restriction() {
                self.notice = Some(reason.into());
            }
            return;
        };
        if passage.len() > 65536 {
            self.notice = Some("Select up to 64 KiB for a margin note.".into());
            return;
        }
        self.margin = Some(Note {
            path,
            session: doc.session(),
            revision: doc.revision(),
            range,
            passage: passage.into(),
            original: passage.into(),
            rewrite: false,
            edits: None,
            applied: Vec::new(),
            request: ADVICE.into(),
            submitted: None,
            lookup: files.has_writer_style().then(|| files.check_style()),
            guidance: None,
            include_style: false,
            checking: None,
            warning: None,
            focus: true,
        });
    }

    pub(crate) fn margin_ui(&mut self, ui: &mut egui::Ui, files: &Files) {
        if self.margin.is_some() {
            ui.weak("Passage review is open in the manuscript.");
        } else if let Some(text) = files.review_excerpt() {
            if text.len() > 65536 {
                ui.weak("Select up to 64 KiB for review.");
            } else if ui.button("Review passage…").clicked() {
                self.start_note(files);
            }
        } else {
            ui.weak(
                files
                    .review_restriction()
                    .unwrap_or("Select prose for a margin note · Ctrl Shift M"),
            );
        }
    }

    pub(crate) fn passage_review(&mut self, ui: &mut egui::Ui, files: &mut Files, busy: bool) {
        let requested = files.take_passage_review();
        if requested && self.margin.is_none() {
            self.start_note(files);
        }
        let Some(mut note) = self.margin.take() else {
            return;
        };
        let same = files.selected_path().as_ref() == Some(&note.path)
            && files
                .open_documents()
                .get(&note.path)
                .is_some_and(|d| d.session() == note.session && d.revision() == note.revision);
        let current = same
            && files.atlas_selection() == Some(note.range)
            && files.review_excerpt() == Some(note.passage.as_str());
        let title = if same {
            files.selected_scene().map(|s| s.title)
        } else {
            None
        }
        .unwrap_or_else(|| note.path.display().to_string());
        let mut open = true;
        let mut dismiss = false;
        let mut send = false;
        let ctx = ui.ctx();
        let screen = ctx.content_rect();
        let window = egui::Window::new("Review passage")
            .id(ui.make_persistent_id(("passage-review", note.session)))
            .open(&mut open)
            .collapsible(false)
            .default_pos(egui::pos2(
                (screen.right() - 465.).max(screen.left()),
                screen.top() + 65.,
            ))
            .default_width(410.)
            .max_width((screen.width() - 40.).max(140.))
            .max_height((screen.height() - 125.).max(120.))
            .vscroll(true);
        window.show(ctx, |ui| {
            ui.strong(title)
                .on_hover_text(note.path.display().to_string());
            egui::ScrollArea::vertical()
                .id_salt("excerpt")
                .max_height(142.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&note.passage).italics()).wrap());
                });
            ui.separator();
            if !current {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "The draft or selection changed. Start a new review to send.",
                );
            }
            if note.submitted.is_some() {
                self.note_answer(ui, &mut note, files, current);
            } else if current {
                send = self.note_request(ui, files, &mut note, busy, requested);
            }
            let label = if note.submitted.is_some() {
                "Return to writing"
            } else {
                "Cancel"
            };
            dismiss = ui.button(label).clicked();
        });
        if !open || dismiss {
            if same && files.atlas_selection() == Some(note.range) {
                files.restore_atlas_selection(note.range);
            }
            return;
        }
        if send {
            let prompt = note.prompt();
            note.submitted = Some((self.conversation.messages().len(), prompt.clone()));
            note.checking = None;
            self.enqueue(prompt, Vec::new());
        } else if !current {
            note.checking = None;
        }
        self.margin = Some(note);
    }

    fn note_answer(&self, ui: &mut egui::Ui, note: &mut Note, files: &mut Files, current: bool) {
        if note.edits.is_some() {
            note.review_edits(ui, files, current);
            return;
        }
        let Some((first, prompt)) = note.submitted.as_ref() else {
            return;
        };
        let first = *first;
        let messages = self.conversation.messages();
        if let Some(Message::User {
            content: UserContent::Text(text),
            ..
        }) = messages.get(first)
            && text == prompt.trim()
            && let Some(Message::Assistant(answer)) = messages[first + 1..]
                .iter()
                .take_while(|m| !matches!(m, Message::User { .. }))
                .filter(|m| matches!(m, Message::Assistant(_)))
                .last()
        {
            let text = answer.text();
            if note.rewrite
                && !self.busy()
                && answer.stop_reason == StopReason::Stop
                && !text.trim().is_empty()
                && text.len() <= 65536
            {
                note.edits = Some(
                    qt_novel::suggestions(&note.original, &text)
                        .into_iter()
                        .map(|s| (s, Decision::Pending))
                        .collect(),
                );
                note.review_edits(ui, files, current);
            } else {
                ui.strong("Margin note");
                ui.label(text);
            }
        } else if self.busy() {
            ui.spinner();
        } else {
            ui.weak("Check Chat for this request’s status.");
        }
    }

    fn note_request(
        &self,
        ui: &mut egui::Ui,
        files: &Files,
        note: &mut Note,
        busy: bool,
        requested: bool,
    ) -> bool {
        ui.label("What should the assistant look for?");
        ui.add_enabled_ui(note.checking.is_none(), |ui| {
            if ui
                .checkbox(&mut note.rewrite, "Suggest a rewrite")
                .changed()
                && matches!(note.request.as_str(), ADVICE | REWRITE)
            {
                note.request = if note.rewrite { REWRITE } else { ADVICE }.into();
            }
            let request = ui.add(
                egui::TextEdit::multiline(&mut note.request)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .char_limit(4096),
            );
            if std::mem::take(&mut note.focus) || requested {
                request.request_focus();
            }
            note.style(ui);
        });
        ui.collapsing("Preview request", |ui| {
            ui.label(note.prompt());
        });
        ui.weak("Uses this conversation’s history. Sending saves the request in Chat.");
        files.assistant_profile(ui, busy);
        let fiction = self.runtime.engine().workspace_profile().is_some();
        let clear = !self.busy() && self.attachments.is_empty() && self.draft.is_empty();
        if !fiction {
            ui.weak("Choose Fiction for read-only assistance before sending.");
        }
        if !clear {
            ui.weak("Finish the active request or clear the Chat composer first.");
        }
        let allowed = fiction && clear && !note.request.trim().is_empty();
        let frame = ui.ctx().cumulative_frame_nr();
        if let Some((last, rx)) = &mut note.checking {
            // Never dispatch a delayed approval after hiding this document or switching threads.
            if allowed && frame.saturating_sub(*last) <= 1 {
                *last = frame;
                match rx.try_recv() {
                    Err(async_channel::TryRecvError::Empty) => {
                        ui.spinner();
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(60));
                        return false;
                    }
                    Ok(Ok(Some(style))) if Some(&style) == note.guidance.as_ref() => return true,
                    _ => {}
                }
            }
            note.checking = None;
            note.guidance = None;
            note.include_style = false;
            note.warning =
                Some("Review conditions changed. Writer Style removed. Nothing sent.".into());
        } else if ui
            .add_enabled(allowed, egui::Button::new("Send for review"))
            .clicked()
        {
            if !note.include_style {
                return true;
            }
            note.checking = Some((frame, files.check_style()));
        }
        if let Some(warning) = &note.warning {
            ui.label(warning);
        }
        false
    }
}

impl Note {
    fn review_edits(&mut self, ui: &mut egui::Ui, files: &mut Files, current: bool) {
        let Some(edits) = &mut self.edits else { return };
        ui.strong("Suggested changes");
        if edits.is_empty() {
            ui.weak("No wording changes.");
        }
        let mut change = None;
        let mut undo = false;
        for (i, (edit, state)) in edits.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.separator();
                let before = &self.original[edit.range.clone()];
                if !before.is_empty() {
                    ui.label(format!("− {before}"));
                }
                if !edit.replacement.is_empty() {
                    ui.label(format!("+ {}", edit.replacement));
                }
                match state {
                    Decision::Pending => {
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(current, egui::Button::new("Accept"))
                                .clicked()
                            {
                                change = Some(i);
                            }
                            if ui.button("Reject").clicked() {
                                *state = Decision::Rejected;
                            }
                        });
                    }
                    Decision::Accepted => {
                        ui.weak("Accepted");
                    }
                    Decision::Rejected => {
                        ui.weak("Rejected");
                    }
                }
            });
        }
        if let Some(&i) = self.applied.last()
            && ui
                .add_enabled(current, egui::Button::new("Undo last acceptance"))
                .clicked()
        {
            change = Some(i);
            undo = true;
        }
        if let Some(i) = change {
            // Translate the original byte range by the changes already accepted before it.
            let edit = &edits[i].0;
            let offset: isize = edits[..i]
                .iter()
                .filter(|(_, state)| *state == Decision::Accepted)
                .map(|(e, _)| e.replacement.len() as isize - e.range.len() as isize)
                .sum();
            let start = edit.range.start.saturating_add_signed(offset);
            let original = &self.original[edit.range.clone()];
            let (old, new) = if undo {
                (edit.replacement.as_str(), original)
            } else {
                (original, edit.replacement.as_str())
            };
            let span = start..start + old.len();
            if self.passage.get(span.clone()) != Some(old) {
                self.warning = Some("The suggestion no longer matches this passage.".into());
                return;
            }
            let mut next = self.passage.clone();
            next.replace_range(span.clone(), new);
            match files.apply_review(
                ui.ctx(),
                self.revision,
                self.range,
                &self.passage,
                span,
                new,
            ) {
                Ok((revision, range)) => {
                    self.revision = revision;
                    self.range = range;
                    self.passage = next;
                    self.warning = None;
                    if undo {
                        self.applied.pop();
                        edits[i].1 = Decision::Pending;
                    } else {
                        self.applied.push(i);
                        edits[i].1 = Decision::Accepted;
                    }
                }
                Err(message) => self.warning = Some(message.into()),
            }
        }
        if let Some(warning) = &self.warning {
            ui.label(warning);
        }
    }
}
