//! Explicit local review. The package registers placement and receives no
//! media, transcript, review data, provider credentials or upload capability.
mod assistance;
mod authoring;
mod claims;
mod coverage;
mod footage;
mod history;
mod queue;
mod series;
mod templates;
mod thumbnails;
use super::{Manager, Runtime};
use egui::{TextEdit, Ui};
use qt_runtime::qt_extensions::workbench::publisher::authoring::{
    Alignment, Book, Note, Script, ScriptImport,
};
use qt_runtime::qt_extensions::workbench::publisher::{
    Binding, Chapter, Prepared, Record, Sources,
    upload::{self, Approval, Channel, Phase, Progress, YouTube},
};
pub(super) use queue::Queue;
use std::{path::Path, sync::Arc};

#[derive(Default, PartialEq, Eq, Clone, Copy, Debug, Hash)]
enum Tab {
    #[default]
    Files,
    Script,
    Series,
    Templates,
    Cut,
    Transcript,
    Metadata,
    Review,
}

enum Update {
    Thumbnails(thumbnails::Change),
    PreviousScript(Box<history::Snapshot>),
    Coverage(Box<coverage::Report>),
    ClaimAdvice(String),
    ApplyAdvice(String),
    Suggestion(Box<assistance::Change>),
    Loaded(
        Box<Record>,
        Option<anyhow::Result<Prepared>>,
        Option<Box<Progress>>,
        Box<Book>,
    ),
    Plan(Box<Book>, bool),
    Matches(Box<Alignment>),
    Matched(Script),
    ScriptPreview(Box<ScriptImport>),
    Claim(Box<qt_runtime::qt_extensions::workbench::publisher::authoring::ClaimEvidence>),
    Footage(
        String,
        qt_runtime::qt_extensions::workbench::publisher::authoring::Footage,
        Vec<u8>,
    ),
    Chapters(Vec<Chapter>),
    CheckedCut,
    Templates(anyhow::Result<templates::Change>),
    Series(anyhow::Result<series::Change>),
    Noted(Box<Book>),
    Blender(anyhow::Result<Vec<Note>>),
    Sheet(anyhow::Result<String>),
    Connected(Arc<YouTube>, Channel),
    Transfer(anyhow::Result<Progress>),
    Located(Box<(Progress, Prepared)>),
    Prepared(Prepared),
    Frame(Vec<u8>, String),
    Saved(Box<Record>),
}

#[derive(Default)]
pub(super) struct Panel {
    sources: Sources,
    draft: Record,
    loaded: bool,
    receipt_error: bool,
    pending: Option<async_channel::Receiver<anyhow::Result<Update>>>,
    prepared: Option<Arc<Prepared>>,
    frame: Option<(egui::TextureHandle, String)>,
    tab: Tab,
    notice: String,
    consent: bool,
    reload: bool,
    check_failed: bool,
    connection: Option<(Arc<YouTube>, Channel)>,
    progress: Arc<std::sync::Mutex<Option<Progress>>>,

    confirm_withdrawal: bool,
    grant_tracks: bool,
    plan: authoring::State,
    coverage: Option<Box<coverage::Report>>,
    series: series::State,
    templates: templates::State,
    thumbnails: thumbnails::State,
}

fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(label);
    ui.add(
        TextEdit::singleline(value)
            .id_salt(label)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
}

fn decision(ui: &mut Ui, label: &str, answer: &mut Option<bool>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.selectable_value(answer, Some(true), "Yes");
        ui.selectable_value(answer, Some(false), "No");
    });
}

fn phase_label(phase: &Phase) -> String {
    match phase {
        Phase::CheckingCaptions => "Caption check pending".into(),
        other => format!("{other:?}"),
    }
}

impl Panel {
    fn job(
        &mut self,
        runtime: &Runtime,
        binding: &Binding,
        work: impl FnOnce(&Binding, &Manager, &Path) -> anyhow::Result<Update> + Send + 'static,
    ) {
        let manager = Manager::new(runtime.agent_home());
        let root = runtime.engine().cwd().to_owned();
        let binding = binding.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        self.notice.clear();
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || work(&binding, &manager, &root))
                .await
                .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
        });
    }

    fn poll(&mut self, ui: &mut Ui) {
        let Some(rx) = &self.pending else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Publisher worker stopped")),
        };
        self.pending = None;
        match result {
            Err(e) => {
                self.notice = format!("{e:#}");

                self.check_failed = true;
                self.thumbnails = Default::default();
                self.frame = None;
            }
            Ok(Update::Thumbnails(change)) => self.thumbnail_result(ui, change),
            Ok(Update::PreviousScript(snapshot)) => self.plan.previous = Some(snapshot),
            Ok(Update::Coverage(report)) => self.coverage = Some(report),
            Ok(Update::ClaimAdvice(text)) => self.plan.claims.advice.response = Some(text),
            Ok(Update::ApplyAdvice(text)) => self.plan.claims.apply_advice(text),
            Ok(Update::Suggestion(change)) => self.plan.receive_suggestion(*change),
            Ok(Update::Footage(id, footage, frame)) => {
                if let Some(edit) = &mut self.plan.footage {
                    edit.receive(ui, &id, footage, &frame);
                }
            }
            Ok(Update::Claim(claim)) => {
                self.plan.claims.preview = Some(claim);
            }
            Ok(Update::ScriptPreview(preview)) => {
                self.plan.replace_brief = false;
                self.plan.replace_lines.clear();
                self.plan.import_preview = Some(preview);
            }
            Ok(Update::Matches(matches)) => {
                self.plan.matches = Some(matches);
                self.plan.chosen.clear();
            }
            Ok(Update::Matched(script)) => {
                self.plan.assistance = None;
                self.plan.matches = None;
                self.plan.script = script;
                self.plan.claims = Default::default();
                self.plan.decision = Default::default();
                self.notice =
                    "Cue changes are in the draft. Review and save the script separately.".into();
            }
            Ok(Update::Connected(api, channel)) => {
                self.connection = Some((api, channel));
            }
            Ok(Update::Transfer(result)) => match result {
                Ok(progress) => {
                    if progress.phase == Phase::Withdrawn {
                        self.notice="Approval withdrawn. Save a fresh local review before approving an upload.".into();
                    }
                    self.set_progress(Some(progress))
                }
                Err(e) => self.notice = format!("{e:#}"),
            },
            Ok(Update::Blender(result)) => match result {
                Ok(notes) => {
                    self.notice = format!(
                        "Blender feedback ({}) · select a note to edit before saving.",
                        notes.len()
                    );
                    self.plan.returned = notes;
                }
                Err(e) => self.notice = format!("Cannot preview feedback · {e:#}"),
            },
            Ok(Update::Noted(book)) => {
                self.plan.noted(*book);
                self.notice = "Feedback saved privately. Review approval is unchanged.".into();
            }
            Ok(Update::Plan(book, approved)) => {
                self.plan.load(*book);
                self.check_failed = false;
                self.notice = if approved {
                    "Cut review saved. Release metadata is unchanged."
                } else {
                    "Script and shot plan saved."
                }
                .into();
            }
            Ok(Update::Sheet(result)) => {
                self.notice = match result {
                    Ok(name) => format!("Saved {name} in the project folder."),
                    Err(e) => {
                        self.check_failed = !e
                            .downcast_ref::<std::io::Error>()
                            .is_some_and(|io| io.kind() == std::io::ErrorKind::AlreadyExists);
                        format!("Production sheet unavailable · {e}")
                    }
                }
            }
            Ok(Update::Templates(result)) => self.templates_changed(result),
            Ok(Update::Series(change)) => self.series_changed(change),
            Ok(Update::CheckedCut) => self.check_failed = false,
            Ok(Update::Chapters(chapters)) => {
                self.draft.metadata.copy.chapters = chapters;
                self.tab = Tab::Metadata;
                self.notice="Approved timing copied into the editable release. Check and save the metadata.".into();
            }
            Ok(Update::Loaded(record, prepared, progress, book)) => {
                self.receipt_error = false;
                self.plan.load(*book);
                self.draft = *record;
                self.sources = progress
                    .as_ref()
                    .and_then(|p| p.relocated.as_deref())
                    .or_else(|| self.draft.sources())
                    .cloned()
                    .unwrap_or_default();
                self.set_progress(progress.map(|p| *p));
                if let Some(result) = prepared {
                    match result {
                        Ok(p)
                            if p.matches(&self.draft)
                                || self
                                    .snapshot()
                                    .is_some_and(|j| j.matches_relocated(&p, &self.draft)) =>
                        {
                            self.tab = if self.draft.reviewed().is_some() {
                                Tab::Review
                            } else {
                                Tab::Metadata
                            };
                            self.prepared = Some(Arc::new(p));
                        }
                        Ok(_) => {
                            self.notice =
                                "Source files changed. Prepare again before review.".into()
                        }
                        Err(e) => self.notice = format!("Check the source files · {e:#}"),
                    }
                }
            }
            Ok(Update::Located(result)) => {
                self.thumbnails = Default::default();
                let (progress, prepared) = *result;
                self.receipt_error = false;
                self.set_progress(Some(progress));
                self.notice = "Files match the saved review. No transfer started.".into();
                self.check_failed = false;
                self.frame = None;
                self.consent = false;
                self.plan.claims = Default::default();
                self.prepared = Some(Arc::new(prepared));
                self.tab = Tab::Review;
            }
            Ok(Update::Prepared(p)) => {
                self.thumbnails = Default::default();
                self.check_failed = false;
                if self
                    .prepared
                    .as_ref()
                    .is_some_and(|old| old.transcript().revision() != p.transcript().revision())
                    || (self.prepared.is_none() && !p.matches(&self.draft))
                {
                    self.draft.suggestion = None;
                    self.draft.metadata.copy.chapters.clear();
                }
                self.prepared = Some(Arc::new(p));
                self.frame = None;
                self.consent = false;
                self.plan.claims = Default::default();
                self.plan.decision = Default::default();
                self.tab = Tab::Transcript;
            }
            Ok(Update::Saved(record)) => {
                self.check_failed = false;
                self.notice = if record.reviewed().is_some() {
                    "Local review saved. No upload authorized."
                } else {
                    "Draft saved."
                }
                .into();
                self.draft = *record;
            }
            Ok(Update::Frame(bytes, title)) => {
                let image = egui::ColorImage::from_rgb([480, 270], &bytes);
                self.frame = Some((
                    ui.ctx()
                        .load_texture("episode", image, egui::TextureOptions::LINEAR),
                    title,
                ));
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        files: &crate::files::Files,
        chat: &qt_core::Conversation,
    ) {
        if !self.loaded {
            self.loaded = true;
            self.job(runtime, binding, |b, m, root| {
                let record = b.load(m, root)?;
                let progress = b.upload_progress(m, root)?;
                let media = progress
                    .as_ref()
                    .and_then(|p| p.relocated.as_deref())
                    .or_else(|| record.sources())
                    .map(|s| b.prepare(m, root, s));
                Ok(Update::Loaded(
                    Box::new(record),
                    media,
                    progress.map(Box::new),
                    Box::new(b.authoring(m, root)?),
                ))
            });
        }
        self.poll(ui);
        let prepared = self
            .prepared
            .clone()
            .filter(|p| p.sources() == &self.sources);
        let withdrawn = self.progress.lock().ok().is_some_and(|p| {
            p.as_ref().is_some_and(|p| {
                p.phase == Phase::Withdrawn && self.draft.version() <= p.review_version
            })
        });
        let relocated = self.snapshot().filter(|j| j.relocated.is_some());
        let reviewed = !withdrawn
            && !self.check_failed
            && prepared.as_ref().is_some_and(|p| {
                if let Some(job) = &relocated {
                    return job.matches_relocated(p, &self.draft);
                }
                p.matches(&self.draft)
                    && p.revision(&self.draft.metadata)
                        .is_ok_and(|v| Some(v.as_str()) == self.draft.reviewed())
            });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Release");
            ui.weak(if self.check_failed {
                "Check required"
            } else if reviewed {
                "Reviewed · private"
            } else if prepared.is_some() {
                "Draft"
            } else {
                "Local files"
            });
            if self.pending.is_some() {
                ui.spinner();
            } else if ui.small_button("Reload").clicked() {
                self.reload = true;
            }
        });
        if self.reload {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Discard unsaved changes and reload").clicked() {
                    *self = Self::default();
                }
                if ui.button("Cancel").clicked() {
                    self.reload = false;
                }
            });
            return;
        }
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        if self.pending.is_some() {
            ui.disable();
        }
        let previous_tab = self.tab;
        if let Some(p) = &prepared {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&self.sources.video);
                ui.weak(format!(
                    "{:.1} s · {} cues · v{}",
                    p.duration_ms() as f64 / 1000.,
                    p.transcript().cues().len(),
                    self.draft.version()
                ));
            });
            ui.horizontal_wrapped(|ui| {
                for (tab, title) in [
                    (Tab::Files, "Files"),
                    (Tab::Script, "Script & shots"),
                    (Tab::Cut, "Final-cut review"),
                    (Tab::Transcript, "Transcript"),
                    (Tab::Metadata, "Metadata"),
                    (Tab::Review, "Review release"),
                    (Tab::Series, "Series"),
                    (Tab::Templates, "Templates"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, title);
                }
            });
        } else {
            if !matches!(self.tab, Tab::Script | Tab::Series | Tab::Templates) {
                self.tab = Tab::Files;
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Files, "Files");
                ui.selectable_value(&mut self.tab, Tab::Script, "Script & shots");
                ui.selectable_value(&mut self.tab, Tab::Series, "Series");
                ui.selectable_value(&mut self.tab, Tab::Templates, "Templates");
            });
        }
        if self.tab != Tab::Script {
            self.plan.previous = None;
        }
        if self.tab != Tab::Cut {
            self.coverage = None;
        }
        if self.tab == Tab::Cut && previous_tab != Tab::Cut {
            self.frame = None;
            if let Some(cut) = prepared.as_ref()
                && let Some(version) = self.plan.review_version(cut)
            {
                let cut = cut.clone();
                self.job(runtime, binding, move |b, m, r| {
                    b.handoff(m, r, &cut, version)?;
                    Ok(Update::CheckedCut)
                });
            }
        }
        if self.tab == Tab::Script && self.plan.unsaved_script() {
            ui.horizontal_wrapped(|ui| {
                self.save_script_button(ui, runtime, binding);
                ui.weak("Unsaved changes");
            });
            if self.pending.is_some() {
                ui.disable();
            }
        }
        if self.plan.checking(self.tab, self.pending.is_some()) {
            ui.label("Checking the cut and source revisions…");
            return;
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("publisher", self.tab, self.plan.assistance.is_some(), self.plan.previous.as_ref().map(|s| s.version), self.coverage.is_some()))
            .show(ui, |ui| {
                if self.tab == Tab::Templates {
                    self.templates_ui(ui, runtime, binding, prepared.is_some());
                    return;
                }
                if self.tab == Tab::Series {
                    self.series_ui(ui, runtime, binding, prepared.as_ref());
                    return;
                }
                if self.tab == Tab::Script {
                    if self.plan.previous.is_some() {
                        self.script_history(ui,runtime,binding);
                    } else if self.plan.assistance.is_some() {
                        self.suggest(ui, runtime, binding, files, chat);
                    } else {
                        self.script(ui, runtime, binding, prepared, files);
                    }
                    return;
                }
                if self.tab == Tab::Files {
                    self.files(ui, runtime, binding);
                    return;
                }
                let Some(p) = prepared else {
                    return;
                };
                match self.tab {
                    Tab::Transcript => self.transcript(ui, runtime, binding, p),
                    Tab::Metadata => {
                        let before = self.draft.metadata.clone();
                        metadata(ui, &mut self.draft, &p);
                        if self.draft.metadata != before {
                            self.notice.clear();
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    self.snapshot().is_none(),
                                    egui::Button::new("Save draft"),
                                )
                                .clicked()
                            {
                                self.save(runtime, binding, p, None);
                            }
                            if ui.button("Review release").clicked() {
                                self.tab = Tab::Review;
                            }
                        });
                    }
                    Tab::Review => {
                        if let Some(job) = &relocated {
                            if !reviewed {
                                ui.label("These inputs differ from the linked upload. Check the paths in Files or reload your saved review.");
                                return;
                            }
                            ui.strong("Using verified copies for this upload");
                            let episode = self.draft.reviewed_episode().unwrap_or(p.episode());
                            review(ui, &p, &self.draft, episode);
                            ui.weak("Original release revision");
                            ui.label(&job.revision);
                            self.delivery(ui, runtime, binding, true);
                            return;
                        }
                        review(ui, &p, &self.draft, p.episode());
                        match p.revision(&self.draft.metadata) {
                            Err(e) => {
                                ui.label(format!("{e:#}"));
                            }
                            Ok(revision) => {
                                ui.weak("Release revision");
                                ui.label(&revision);
                                if self.snapshot().is_none()
                                    && ui
                                        .button(if reviewed {
                                            "Recheck files and review"
                                        } else {
                                            "Save local review"
                                        })
                                        .clicked()
                                {
                                    self.save(runtime, binding, p, Some(revision));
                                }
                            }
                        }
                        ui.weak(
                            "Review records your choices locally. It does not authorize an upload.",
                        );
                        self.delivery(ui, runtime, binding, reviewed);
                    }
                    Tab::Cut if self.coverage.is_some() => self.coverage_ui(ui,&p),
                    Tab::Cut if self.plan.claims.editing() => self.claim_ui(ui, runtime, binding, p, chat, files),
                    Tab::Cut => self.cut(ui, runtime, binding, p),
                    Tab::Files | Tab::Script | Tab::Series | Tab::Templates => {}
                }
            });
    }

    fn files(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let job = self.snapshot();
        if let Some(p) = &job {
            self.withdrawal(ui, runtime, binding, p);
        }
        let current = job.filter(Progress::can_locate);
        if let Some(job) = &current {
            ui.strong("Locate reviewed files");
            ui.label(format!("{} · review v{}", job.channel, job.review_version));
            ui.weak("Use identical copies for this upload. Original project files and the saved review stay unchanged.");
            if let Some(original) = self.draft.sources() {
                ui.collapsing("Original paths", |ui| {
                    for path in [&original.video, &original.transcript, &original.thumbnail] {
                        if !path.is_empty() {
                            ui.label(path);
                        }
                    }
                });
            }
        } else {
            ui.strong("Prepare an episode");
        }
        ui.weak("Choose saved files relative to this project.");
        field(ui, "Finished video", &mut self.sources.video, "video.mp4");
        field(
            ui,
            "Timed transcript",
            &mut self.sources.transcript,
            "captions.srt or captions.vtt",
        );
        field(
            ui,
            "Thumbnail · optional",
            &mut self.sources.thumbnail,
            "thumbnail.png",
        );
        let prepare_label = if current.is_some() {
            "Prepare for local editing only"
        } else {
            "Prepare locally"
        };
        if let Some(job) = current
            && ui.button("Check and use for this upload").clicked()
        {
            let sources = self.sources.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Located(Box::new(
                    b.locate_private(m, r, &job, &sources)?,
                )))
            });
            return;
        }
        if ui.button(prepare_label).clicked() {
            let sources = self.sources.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Prepared(b.prepare(m, r, &sources)?))
            });
        }
        ui.weak("Uses local FFmpeg and FFprobe. No upload or network access.");
    }

    fn snapshot(&self) -> Option<Progress> {
        self.progress
            .lock()
            .ok()?
            .clone()
            .filter(|p| p.phase != Phase::Withdrawn)
    }

    fn set_progress(&self, value: Option<Progress>) {
        if let Ok(mut state) = self.progress.lock() {
            *state = value;
        }
    }

    pub(super) fn activity(&self) -> Option<String> {
        if self.receipt_error {
            return Some("YouTube · Cannot read saved upload status".into());
        }
        let p = self.snapshot()?;
        let mut label = format!(
            "YouTube · {} · {}%",
            phase_label(&p.phase),
            p.bytes.saturating_mul(100) / p.total.max(1)
        );
        if let Some(id) = p.video_id {
            label.push_str(&format!(" · {id}"));
        }
        if p.thumbnail_pending {
            label.push_str(" · thumbnail pending");
        }
        if p.captions_pending && p.phase != Phase::CheckingCaptions {
            label.push_str(" · captions pending");
        }
        Some(label)
    }

    fn withdrawal(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding, p: &Progress) {
        if p.phase != Phase::Approved {
            return;
        }
        ui.group(|ui| {
            ui.strong("Private upload approved · not started");
            ui.label(format!("Channel {} · review v{}", p.channel, p.review_version));
            if !self.confirm_withdrawal {
                self.confirm_withdrawal = ui.button("Withdraw approval…").clicked();
                return;
            }
            ui.label("Keep the draft and unlock editing? Uploading will require a new review and approval.");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Keep approval").clicked() {
                    self.confirm_withdrawal = false;
                }
                if ui.button("Confirm withdrawal").clicked() {
                    self.confirm_withdrawal = false;
                    let expected = p.clone();
                    let state = self.progress.clone();
                    let ctx = ui.ctx().clone();
                    self.job(runtime, binding, move |b, m, r| {
                        let result = b.withdraw_private(m, r, &expected);
                        if let Ok(progress) = &result
                            && let Ok(mut slot) = state.lock()
                        {
                            *slot = Some(progress.clone());
                        }
                        ctx.request_repaint();
                        Ok(Update::Transfer(result))
                    });
                }
            });
        });
    }

    fn delivery(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding, reviewed: bool) {
        ui.separator();
        ui.strong("YouTube · Private only");
        #[cfg(all(feature = "publisher-loopback", debug_assertions))]
        let fixture = std::env::var_os("QT_PUBLISHER_LOOPBACK_ONLY").is_some();
        #[cfg(all(feature = "publisher-loopback", debug_assertions))]
        if fixture {
            ui.strong("Local upload test · no YouTube access");
        }
        let job = self.snapshot();
        if let Some(p) = &job {
            ui.label(format!(
                "{} · {} · {}",
                phase_label(&p.phase),
                p.channel,
                p.video_id.as_deref().unwrap_or("Waiting for video ID")
            ));
            ui.add(
                egui::ProgressBar::new(p.bytes as f32 / p.total.max(1) as f32).show_percentage(),
            );
            if let Some(privacy) = &p.privacy {
                ui.label(format!(
                    "Last checked · {privacy} · {}",
                    p.processing.as_deref().unwrap_or("unknown")
                ));
            }
            if p.thumbnail_pending {
                ui.label("Thumbnail pending");
            }
            if p.phase == Phase::CheckingCaptions {
                ui.label("Check the existing track against the reviewed text and timing. QT will not upload another copy.");
            } else if p.captions_pending {
                ui.label("Captions pending");
            }
            if let Some(id) = &p.caption_id {
                ui.label(format!("Caption track · {id}"));
            }
            self.withdrawal(ui, runtime, binding, p);
            if self.confirm_withdrawal || self.pending.is_some() {
                return;
            }
            ui.weak("This upload locks the saved review for this episode.");
            if Some(p.revision.as_str()) != self.draft.reviewed() {
                ui.label("The saved review differs from this job.");
                return;
            }
        }
        if !reviewed {
            ui.weak("Save a local review or reload the approved release to continue.");
            return;
        }
        let captions = self.draft.metadata.captions;
        let Some((api, channel)) = self.connection.clone() else {
            ui.weak("Connect for this session to check channel ownership and upload videos. Signing in sends no media.");
            if captions {
                ui.checkbox(
                    &mut self.grant_tracks,
                    "Request additional YouTube management permission for captions",
                );
            }
            if ui
                .add_enabled(
                    !captions || self.grant_tracks,
                    egui::Button::new("Connect YouTube"),
                )
                .clicked()
            {
                let ctx = ui.ctx().clone();
                self.job(runtime, binding, move |b, m, r| {
                    b.upload_progress(m, r)?;
                    let connect = || {
                        upload::connect(captions, |url| {
                            ctx.open_url(egui::OpenUrl::new_tab(url));
                            ctx.request_repaint();
                        })
                    };
                    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
                    let result = if fixture {
                        super::check_fixture_root(r)?;
                        upload::connect_fixture(captions)
                    } else {
                        connect()
                    };
                    #[cfg(not(all(feature = "publisher-loopback", debug_assertions)))]
                    let result = connect();
                    ctx.request_repaint();
                    let (api, channel) = match result {
                        Ok(pair) => pair,
                        Err(e) => return Ok(Update::Transfer(Err(e))),
                    };
                    b.upload_progress(m, r)?;
                    Ok(Update::Connected(Arc::new(api), channel))
                });
            }
            return;
        };
        ui.label(format!(
            "Connected · {} ({})",
            channel.title(),
            channel.id()
        ));
        if ui.small_button("Disconnect").clicked() {
            self.connection = None;
            self.grant_tracks = false;
            return;
        }
        if channel.id() != self.draft.metadata.channel {
            ui.label("Connect the channel named in the review.");
            return;
        }
        let label = match job.as_ref().map(|p| &p.phase) {
            None => "Approve private upload",
            Some(Phase::Approved) => "Start approved upload",
            Some(Phase::CheckingCaptions) => "Check existing captions",
            Some(Phase::Verified | Phase::Failed | Phase::Processing) => "Check existing video",
            Some(_) => "Resume or reconcile",
        };
        if ui.button(label).clicked() {
            let version = self.draft.version();
            let Some(revision) = self.draft.reviewed().map(str::to_owned) else {
                return;
            };
            let state = self.progress.clone();
            let ctx = ui.ctx().clone();

            self.job(runtime, binding, move |b, m, r| {
                let result = if let Some(expected) = job {
                    b.run_private(m, r, &api, &expected, |p| {
                        if let Ok(mut s) = state.lock() {
                            *s = Some(p.clone());
                        }
                        ctx.request_repaint();
                    })
                } else {
                    b.approve_private(
                        m,
                        r,
                        &api,
                        Approval {
                            channel: &channel,
                            revision: &revision,
                            version,
                        },
                    )
                };
                if let Ok(progress) = &result
                    && let Ok(mut slot) = state.lock()
                {
                    *slot = Some(progress.clone());
                }
                ctx.request_repaint();
                Ok(Update::Transfer(result))
            });
        }
    }

    fn save(
        &mut self,
        runtime: &Runtime,
        binding: &Binding,
        p: Arc<Prepared>,
        review: Option<String>,
    ) {
        let draft = self.draft.clone();
        self.job(runtime, binding, move |b, m, r| {
            Ok(Update::Saved(Box::new(b.save(
                m,
                r,
                &p,
                draft,
                review.as_deref(),
            )?)))
        });
    }

    fn transcript(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding, p: Arc<Prepared>) {
        if self.thumbnail_choices(ui, runtime, binding, &p) {
            return;
        }
        ui.strong("Inspect the cut");
        let mut capture = None;
        if p.thumbnail_hash().is_some() && ui.button("Preview thumbnail").clicked() {
            capture = Some((None, "Thumbnail".to_owned()));
        }
        if let Some((texture, title)) = &self.frame {
            let width = ui.available_width().min(480.);
            ui.image((texture.id(), egui::vec2(width, width * 9. / 16.)));
            ui.weak(title);
        }
        egui::ScrollArea::vertical()
            .id_salt("publisher-cues")
            .max_height(175.)
            .show_rows(ui, 24., p.transcript().cues().len(), |ui, range| {
                for i in range {
                    let cue = &p.transcript().cues()[i];
                    let stamp = format!(
                        "{:02}:{:02}.{:03}",
                        cue.start_ms / 60000,
                        cue.start_ms / 1000 % 60,
                        cue.start_ms % 1000
                    );
                    ui.horizontal(|ui| {
                        if ui.small_button(&stamp).clicked() {
                            capture = Some((Some(i), stamp));
                        }
                        ui.add(egui::Label::new(cue.text.replace('\n', " ")).truncate())
                            .on_hover_text(&cue.text);
                    });
                }
            });
        if let Some((cue, title)) = capture {
            let p = p.clone();
            self.job(runtime, binding, move |b, m, r| {
                Ok(Update::Frame(b.preview(m, r, &p, cue)?, title))
            });
        }
        ui.separator();
        ui.strong("Local transcript assistant");
        ui.weak("Built-in template · works offline");
        ui.collapsing("Exact transcript", |ui| {
            egui::ScrollArea::vertical()
                .max_height(200.)
                .show(ui, |ui| {
                    ui.monospace(p.text());
                });
        });
        ui.checkbox(&mut self.consent, "Use this transcript for suggestions");
        if ui
            .add_enabled(self.consent, egui::Button::new("Draft suggestions"))
            .clicked()
        {
            self.draft.suggestion = Some(p.suggest());
            self.consent = false;
            self.tab = Tab::Metadata;
        }
        if ui.button("Edit metadata manually").clicked() {
            self.tab = Tab::Metadata;
        }
    }
}

fn metadata(ui: &mut Ui, draft: &mut Record, p: &Prepared) {
    if let Some(template) = draft.template() {
        templates::guidance(ui, template);
        if ui.small_button("Remove guidance and keep copy").clicked() {
            draft.detach_template();
        }
    }
    let fill = draft.template().is_some();
    let meta = &mut draft.metadata;
    if let Some(proposal) = &draft.suggestion {
        ui.group(|ui| {
            ui.strong("Transcript suggestion");
            ui.label(&proposal.title);
            ui.collapsing("Sources and chapters", |ui| {
                ui.weak("Title from cue 1 · description from the first three cues");
                ui.label(&proposal.description);
                for c in &proposal.chapters {
                    ui.label(format!("Cue {} · {}", c.cue + 1, c.title));
                }
            });
            if ui
                .button(if fill {
                    "Fill missing copy from transcript"
                } else {
                    "Use suggested title, description and chapters"
                })
                .clicked()
            {
                if !fill {
                    meta.copy = proposal.clone();
                } else {
                    if meta.copy.title.is_empty() {
                        meta.copy.title.clone_from(&proposal.title);
                    }
                    if meta.copy.description.is_empty() {
                        meta.copy.description.clone_from(&proposal.description);
                    }
                    if meta.copy.chapters.is_empty() {
                        meta.copy.chapters.clone_from(&proposal.chapters);
                    }
                }
            }
        });
    }
    field(ui, "Title", &mut meta.copy.title, "Video title");
    ui.label("Description");
    ui.add(
        TextEdit::multiline(&mut meta.copy.description)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal_wrapped(|ui| {
        ui.strong("Chapters");
        if ui.button("Add chapter").clicked() {
            let cue = meta
                .copy
                .chapters
                .last()
                .map_or(0, |c| c.cue.saturating_add(1));
            if cue < p.transcript().cues().len() {
                meta.copy.chapters.push(Chapter {
                    cue,
                    title: String::new(),
                });
            }
        }
    });
    let mut remove = None;
    for (i, ch) in meta.copy.chapters.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                let mut n = ch.cue.saturating_add(1);
                ui.add(
                    egui::DragValue::new(&mut n)
                        .prefix("Cue ")
                        .range(1..=p.transcript().cues().len()),
                );
                ch.cue = n - 1;
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
                ui.add(TextEdit::singleline(&mut ch.title).desired_width(f32::INFINITY));
            });
            if let Some(cue) = p.transcript().cues().get(ch.cue) {
                ui.add(
                    egui::Label::new(format!(
                        "{} s · {}",
                        cue.start_ms / 1000,
                        cue.text.replace('\n', " ")
                    ))
                    .truncate(),
                )
                .on_hover_text(&cue.text);
            }
        });
    }
    if let Some(i) = remove {
        meta.copy.chapters.remove(i);
    }
    field(ui, "Credits", &mut meta.credits, "Optional");
    field(
        ui,
        "Target channel ID",
        &mut meta.channel,
        "Channel ID for local review",
    );
    field(ui, "Video language", &mut meta.language, "en");
    ui.checkbox(&mut meta.captions, "Include timed captions");
    if meta.captions {
        field(ui, "Caption language", &mut meta.caption_language, "en");
    }
    decision(ui, "Made for kids?", &mut meta.made_for_kids);
    decision(ui, "Realistic altered content?", &mut meta.altered);
    ui.separator();
}

fn review(ui: &mut Ui, p: &Prepared, draft: &Record, episode: &str) {
    let meta = &draft.metadata;
    if let Some(template) = draft.template() {
        templates::guidance(ui, template);
    }
    ui.strong("Private release");
    ui.label(format!("Target channel · {}", meta.channel));
    ui.heading(&meta.copy.title);
    match p.description(meta) {
        Ok(text) => {
            ui.label(text);
        }
        Err(e) => {
            ui.label(format!("{e:#}"));
        }
    }
    ui.separator();
    let choice = |v| match v {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unspecified",
    };
    ui.label(format!(
        "Video language · {}\nMade for kids · {}\nRealistic altered content · {}",
        meta.language,
        choice(meta.made_for_kids),
        choice(meta.altered)
    ));
    ui.label(format!("Video · {}", p.sources().video));
    ui.label(if meta.captions {
        format!(
            "Captions · {} ({})",
            p.sources().transcript,
            meta.caption_language
        )
    } else {
        "Captions excluded".into()
    });
    ui.label(if p.thumbnail_hash().is_some() {
        format!("Thumbnail · {}", p.sources().thumbnail)
    } else {
        "Thumbnail excluded".into()
    });
    ui.collapsing("Source revisions", |ui| {
        for (label, value) in [
            ("Episode", episode),
            ("Video", p.video_hash()),
            ("Transcript", p.transcript().revision()),
        ] {
            ui.weak(label);
            ui.label(value);
        }
        if let Some(hash) = p.thumbnail_hash() {
            ui.weak("Thumbnail");
            ui.label(hash);
        }
    });
}
