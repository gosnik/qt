//! Author-approved alias replacements over explicit, revision-bound drafts.
use super::*;
use anyhow::{Context, ensure};
use qt_core::documents::DraftChange;
use qt_novel::{Bible, symbols::AliasPreview, writer_profile::digest};

#[derive(Default)]
pub(super) struct Names {
    from: usize,
    to: Option<usize>,
    extra: BTreeSet<PathBuf>,
    pub(super) preview: Option<Preview>,
}

#[derive(PartialEq, Eq)]
struct Target {
    path: PathBuf,
    version: DocumentVersion,
    plan: AliasPreview,
    disk: ContentRevision,
}

#[derive(PartialEq, Eq)]
pub(super) struct Preview(Vec<Target>);

pub(super) struct Check {
    id: String,
    from: String,
    to: String,
    drafts: Vec<(DraftChange, Option<ContentRevision>)>,
    approved: Option<Preview>,
}

impl Check {
    pub(super) fn run(self, source: &Source, pin: &story::Pin) -> anyhow::Result<Response> {
        let files = EditorFiles::open(&source.root)?;
        let notebook = files.load("story/notes.json")?.contents;
        ensure!(
            digest(&notebook) == pin.notebook,
            "The notebook changed. Refresh the outline."
        );
        let bible = Bible::parse(notebook)?;
        let mut targets = Vec::new();
        for (draft, baseline) in self.drafts {
            let disk = ContentRevision::from_contents(&files.load(&draft.path)?.contents);
            ensure!(
                baseline.as_ref() == Some(&disk),
                "{} changed on disk. Review it first.",
                draft.path.display()
            );
            let plan = bible
                .alias_preview(&draft.text, &self.id, &self.from, &self.to)
                .with_context(|| draft.path.display().to_string())?;
            targets.push(Target {
                path: draft.path,
                version: draft.version,
                plan,
                disk,
            });
        }
        let Some(approved) = self.approved else {
            return Ok(Response::PreviewAlias(Preview(targets)));
        };
        ensure!(approved.0 == targets, "The proposed change is out of date.");
        if targets.len() == 1 {
            let plan = targets.remove(0).plan;
            return Ok(Response::Apply(plan.text, plan.first));
        }
        let (changes, baselines) = targets
            .into_iter()
            .map(|target| {
                (
                    DraftChange {
                        path: target.path,
                        version: target.version,
                        text: target.plan.text,
                    },
                    target.disk,
                )
            })
            .unzip();
        Ok(group::Exchange::apply(changes, pin, baselines))
    }
}

impl Names {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        doc: &Document,
        files: &Files,
        id: &str,
        names: &[String],
        ready: bool,
    ) -> Option<Check> {
        if names.len() < 2 {
            ui.weak("Confirm two names in Edit profile to switch between them.");
            return None;
        }
        let to = self.to.get_or_insert(1);
        let mut approved = None;
        let mut selected = vec![doc];
        if let Some(review) = &self.preview {
            ui.strong("Review name change");
            ui.label(format!("{} → {}", names[self.from], names[*to]));
            let count = review.0.len();
            if count == 1 {
                ui.weak(format!(
                    "{} replacements in this draft only",
                    review.0[0].plan.lines.len()
                ));
            } else {
                ui.weak(format!("{count} drafts · files save separately"));
            }
            egui::ScrollArea::vertical()
                .id_salt("alias-locations")
                .max_height(152.)
                .show(ui, |ui| {
                    for target in &review.0 {
                        if count > 1 {
                            ui.strong(target.path.display().to_string());
                        }
                        for line in &target.plan.lines {
                            ui.label(format!(
                                "Line {line} · {} → {}",
                                names[self.from], names[*to]
                            ));
                        }
                    }
                });
            if ui.add_enabled(ready, egui::Button::new("Cancel")).clicked() {
                self.preview = None;
                return None;
            }
            selected.clear();
            for target in &review.0 {
                let Some(current) = files.documents.get(&target.path).filter(|d| {
                    d.version() == target.version
                        && !d.conflict()
                        && d.baseline() == Some(&target.disk)
                }) else {
                    ui.weak("A draft changed. Cancel and preview again.");
                    return None;
                };
                selected.push(current);
            }
            let apply = if count == 1 {
                "Apply to draft".into()
            } else {
                format!("Apply to {count} drafts")
            };
            if !ui
                .add_enabled(
                    ready && selected.iter().all(|d| !d.saving()),
                    egui::Button::new(apply),
                )
                .clicked()
            {
                return None;
            }
            approved = self.preview.take();
        } else {
            let mut preview = false;
            ui.add_enabled_ui(ready, |ui| {
                for (label, index) in [("From", &mut self.from), ("To", &mut *to)] {
                    egui::ComboBox::from_label(label)
                        .selected_text(&names[*index])
                        .show_ui(ui, |ui| {
                            for (i, name) in names.iter().enumerate() {
                                ui.selectable_value(index, i, name);
                            }
                        });
                }
                let candidates = files
                    .documents
                    .iter()
                    .filter(|d| d.path() != doc.path() && is_markdown(d.path()))
                    .collect::<Vec<_>>();
                self.extra
                    .retain(|p| candidates.iter().any(|d| d.path() == p));
                if !candidates.is_empty() {
                    ui.collapsing("Include open drafts", |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("alias-drafts")
                            .max_height(108.)
                            .show(ui, |ui| {
                                for other in &candidates {
                                    let mut included = self.extra.contains(other.path());
                                    if ui
                                        .checkbox(&mut included, other.path().display().to_string())
                                        .changed()
                                    {
                                        if included {
                                            self.extra.insert(other.path().to_owned());
                                        } else {
                                            self.extra.remove(other.path());
                                        }
                                    }
                                }
                            });
                    });
                    selected.extend(
                        candidates
                            .into_iter()
                            .filter(|d| self.extra.contains(d.path())),
                    );
                }
                let bounded = selected.len() == 1
                    || (selected.len() <= 16
                        && selected.iter().map(|d| d.text().len()).sum::<usize>()
                            <= 4 * 1024 * 1024);
                if !bounded {
                    ui.weak("Select up to 16 drafts totaling at most 4 MiB.");
                }
                preview = ui
                    .add_enabled(
                        bounded
                            && self.from != *to
                            && selected.iter().all(|d| !d.saving() && !d.conflict()),
                        egui::Button::new("Preview name change"),
                    )
                    .clicked();
            });
            if !preview {
                return None;
            }
        }
        Some(Check {
            id: id.to_owned(),
            from: names[self.from].clone(),
            to: names[*to].clone(),
            drafts: selected
                .into_iter()
                .map(|d| {
                    (
                        DraftChange {
                            path: d.path().to_owned(),
                            version: d.version(),
                            text: d.text().to_owned(),
                        },
                        d.baseline().cloned(),
                    )
                })
                .collect(),
            approved,
        })
    }
}
