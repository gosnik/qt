//! Move a whole Markdown section, including its children, after a local review.
use super::*;
use qt_novel::outline::{SectionMove, move_section};

pub(super) struct Review {
    heading: Heading,
    down: bool,
    disk: ContentRevision,
    plan: SectionMove,
}

pub(super) struct Check {
    text: String,
    baseline: Option<ContentRevision>,
    heading: Heading,
    down: bool,
    approved: Option<Box<Review>>,
}

impl Check {
    pub(super) fn run(self, source: &Source) -> anyhow::Result<Response> {
        let files = EditorFiles::open(&source.root)?;
        let plan =
            move_section(&self.text, &self.heading, self.down).map_err(anyhow::Error::msg)?;
        let disk = source.verify_disk(&files, self.baseline)?;
        if let Some(review) = self.approved {
            anyhow::ensure!(
                review.disk == disk && review.plan == plan,
                "This section changed. Preview the move again."
            );
            Ok(Response::Apply(plan.text, plan.selection))
        } else {
            Ok(Response::PreviewMove(Box::new(Review {
                heading: self.heading,
                down: self.down,
                disk,
                plan,
            })))
        }
    }
}

impl Outline {
    pub(super) fn section_controls(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        source: &Source,
        active: Option<usize>,
    ) {
        let Some(doc) = files.active() else { return };
        let ready = self.pending.is_none() && !doc.saving() && !doc.conflict();
        let request = if let Some(review) = &self.movement {
            let [first, last] = review.plan.lines;
            let target = &review.plan.destination;
            ui.strong("Review section move");
            ui.label(format!("{} · lines {first}–{last}", review.heading.title));
            let side = if review.down { "after" } else { "before" };
            ui.label(format!(
                "Move with all subsections {side} {} (line {}).",
                target.title, target.line
            ));
            if ui.button("Cancel").clicked() {
                self.movement = None;
                return;
            }
            if !ui
                .add_enabled(ready, egui::Button::new("Apply to draft"))
                .clicked()
            {
                return;
            }
            Check {
                text: doc.text().to_owned(),
                baseline: doc.baseline().cloned(),
                heading: review.heading.clone(),
                down: review.down,
                approved: self.movement.take(),
            }
        } else {
            let Some(i) = active else { return };
            let heading = &self.rows[i];
            let sibling = |other: &&Heading| other.depth <= heading.depth;
            let up = self.rows[..i]
                .iter()
                .rev()
                .find(sibling)
                .is_some_and(|h| h.depth == heading.depth);
            let down = self.rows[i + 1..]
                .iter()
                .find(sibling)
                .is_some_and(|h| h.depth == heading.depth);
            if !up && !down {
                return;
            }
            ui.add(egui::Label::new(format!("Move section · {}", heading.title)).truncate());
            let direction = ui
                .horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(ready && up, egui::Button::new("Move up"))
                        .clicked()
                    {
                        Some(false)
                    } else if ui
                        .add_enabled(ready && down, egui::Button::new("Move down"))
                        .clicked()
                    {
                        Some(true)
                    } else {
                        None
                    }
                })
                .inner;
            let Some(down) = direction else { return };
            Check {
                text: doc.text().to_owned(),
                baseline: doc.baseline().cloned(),
                heading: heading.clone(),
                down,
                approved: None,
            }
        };
        self.start(ui, files, source.clone(), Request::Move(Box::new(request)));
    }
}
