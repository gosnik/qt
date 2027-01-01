use super::*;
use qt_novel::story_ledger::{Drift, RevisionImpact};

pub(super) struct History {
    from: usize,
    to: usize,
    report: Option<RevisionImpact>,
    pages: [usize; 4],
    stale: Vec<usize>,
}

impl History {
    pub(super) fn new(head: usize) -> Self {
        Self {
            from: head.saturating_sub(5),
            to: head,
            report: None,
            pages: [0; 4],
            stale: Vec::new(),
        }
    }
    pub(super) fn show(&mut self, report: RevisionImpact, review: &Review) {
        self.report = Some(report);
        self.pages = [0; 4];
        self.stale = review
            .items()
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                (item.stale && item.status != Status::Dismissed).then_some(index)
            })
            .collect();
    }
}

fn page<'a, T>(ui: &mut egui::Ui, position: &mut usize, rows: &'a [T]) -> &'a [T] {
    const SIZE: usize = 5;
    let pages = rows.len().div_ceil(SIZE);
    *position = (*position).min(pages.saturating_sub(1));
    if pages > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*position > 0, egui::Button::new("Previous"))
                .clicked()
            {
                *position -= 1;
            }
            ui.label(format!("{} / {pages}", *position + 1));
            if ui
                .add_enabled(*position + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                *position += 1;
            }
        });
    }
    let start = *position * SIZE;
    &rows[start..(start + SIZE).min(rows.len())]
}

fn change_name(before: Option<Status>, after: Status) -> &'static str {
    match (before, after) {
        (None, _) => "Staged",
        (Some(Status::Approved), Status::Pending) => "Approval undone",
        (_, Status::Pending) => "Dismissal undone",
        (_, Status::Approved) => "Approved",
        (_, Status::Dismissed) => "Dismissed",
    }
}

fn number(id: Option<usize>) -> String {
    id.map_or_else(|| "none".into(), |id| format!("#{id}"))
}

pub(super) fn reasons(item: &story_ledger::Item, review: &Review, book: &qt_novel::Book) -> String {
    let c = &item.proposal.change;
    item.drift
        .iter()
        .map(|cause| match cause {
            Drift::Source => format!("Source changed · {}", title(book, &c.scene)),
            Drift::Reveal => format!("Reveal changed · {}", title(book, &c.reveal)),
            Drift::Notebook => review.changed_reference(item).map_or_else(
                || "Story bible changed".to_owned(),
                |r| format!("Story bible changed · {}", r.label()),
            ),
            Drift::Predecessor { expected, current } => format!(
                "Prior decision changed · {} → {}",
                number(*expected),
                number(*current)
            ),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn title(book: &qt_novel::Book, scene: &str) -> String {
    book.scenes
        .iter()
        .find(|s| s.id == scene)
        .map_or_else(|| scene.to_owned(), |s| s.title.clone())
}

impl LedgerPanel {
    pub(super) fn history_ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        book: &qt_novel::Book,
        review: &Review,
    ) {
        if ui.small_button("Back to decisions").clicked() {
            self.history = None;
            self.notice.clear();
            return;
        }
        let Some(view) = &mut self.history else {
            return;
        };
        ui.strong("Compare revisions");
        ui.horizontal_wrapped(|ui| {
            ui.label("From");
            ui.add(egui::DragValue::new(&mut view.from).range(0..=review.revision() - 1));
            ui.label("To");
            ui.add(egui::DragValue::new(&mut view.to).range(1..=review.revision()));
        });
        if view.from >= view.to {
            ui.weak("Choose an earlier starting revision.");
            return;
        }
        if ui.button("Compare saved state").clicked() {
            view.report = None;
            let job = Job::History(view.from, view.to);
            self.run(files, job);
            return;
        }
        let Some(report) = view
            .report
            .as_ref()
            .filter(|r| (r.from, r.to) == (view.from, view.to))
        else {
            return;
        };
        ui.separator();
        ui.strong(format!(
            "Recorded changes · {} → {}",
            report.from, report.to
        ));
        for e in page(ui, &mut view.pages[0], &report.events) {
            let Ok(i) = review
                .items()
                .binary_search_by_key(&e.proposal, |item| item.id)
            else {
                continue;
            };
            let c = &review.items()[i].proposal.change;
            ui.label(format!(
                "{} · {} #{}",
                e.revision,
                change_name(e.before, e.after),
                e.proposal
            ))
            .on_hover_text(&e.time);
            ui.weak(format!(
                "{} · {} · {} = {}",
                title(book, &c.scene),
                audience_label(&c.audience),
                c.property,
                c.value
            ));
        }
        ui.separator();
        ui.strong(format!("Evidence now · revision {}", review.revision()));
        ui.weak("Checked against saved files at comparison time.");
        for &index in page(ui, &mut view.pages[1], &view.stale) {
            let item = &review.items()[index];
            let c = &item.proposal.change;
            ui.label(format!(
                "#{} · {} · {}",
                item.id,
                title(book, &c.scene),
                c.property
            ));
            ui.colored_label(ui.visuals().warn_fg_color, reasons(item, review, book));
        }
        if view.stale.is_empty() {
            ui.weak("No stale pending or approved decisions.");
        }
        ui.strong(format!(
            "Library evidence · revision {}",
            report.library_revision
        ));
        if report.affected.is_empty() {
            ui.weak("All sources and decision links are current.");
        }
        for entry in page(ui, &mut view.pages[2], &report.affected) {
            ui.label(format!("{:?} · {}", entry.kind, entry.label));
            if entry.invalid_sources.is_empty() {
                ui.weak(
                    entry
                        .scenes
                        .iter()
                        .map(|id| title(book, id))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            } else {
                let names = entry
                    .invalid_sources
                    .iter()
                    .map(|id| title(book, id))
                    .collect::<Vec<_>>()
                    .join(", ");
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Source changed or unavailable · {names}"),
                );
            }
            if !entry.invalid.is_empty() {
                let ids = entry
                    .invalid
                    .iter()
                    .map(|id| format!("#{id}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Excluded · review {ids}"),
                );
            }
        }
        if files.binding.as_ref().is_some_and(|b| {
            [
                ActionKind::Preview,
                ActionKind::Branches,
                ActionKind::StoryBible,
                ActionKind::StoryContext,
            ]
            .into_iter()
            .all(|kind| b.has_action(kind))
        }) && let Some(threads) = &report.threads
            && !threads.is_empty()
        {
            ui.strong("Threads with changed decisions");
            for thread in page(ui, &mut view.pages[3], threads) {
                ui.label(format!("{} · {}", thread.title, title(book, &thread.scene)));
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Historical only · review #{}", thread.decision),
                );
            }
        }
    }
}
