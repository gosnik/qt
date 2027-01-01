//! Local author inspection. The inspector owns its visit cursor separately
//! from the reader's route, checkpoint name and isolated model review.
mod motifs;
use super::*;
use qt_novel::{PlayPolicy, PlayReport, PlayStop};

pub(super) struct Panel {
    motif: motifs::Search,
    limit: usize,
    results: Option<Box<PlayReport>>,
    gap: usize,
    arrival: usize,
    policy: usize,
    visit: usize,
    page: usize,
    choice_page: usize,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            motif: Default::default(),
            limit: 64,
            results: None,
            gap: 0,
            arrival: 0,
            policy: 0,
            visit: 0,
            page: 0,
            choice_page: 0,
        }
    }
}

fn failed(visit: &qt_novel::PlayVisit) -> bool {
    visit.contract.as_ref().is_some_and(|c| !c.satisfied())
}

impl Panel {
    pub(super) fn show(&mut self, runs: Box<PlayReport>) {
        self.results = Some(runs);
        self.gap = 0;
        self.arrival = 0;
        self.select(0);
    }
    fn select(&mut self, policy: usize) {
        self.motif = Default::default();
        self.policy = policy;
        self.visit = self.results.as_ref().map_or(0, |r| {
            let visits = &r.runs[policy].visits;
            visits
                .iter()
                .position(failed)
                .unwrap_or_else(|| visits.len().saturating_sub(1))
        });
        self.page = 0;
        self.choice_page = 0;
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        reader: &Arc<Reader>,
        notice: &str,
    ) -> Option<Request> {
        let mut request = None;
        ui.collapsing("Playtests · author", |ui| {
            ui.weak("Three local runs from the start using saved prose and contracts. Your route stays open.");
            ui.horizontal_wrapped(|ui| {
                ui.label("Visit limit");
                ui.add(egui::DragValue::new(&mut self.limit).range(1..=512));
                if ui.button("Run playtests").clicked() {
                    self.results = None;
                    self.motif = Default::default();
                    request = Some(Request::Playtest(reader.clone(), self.limit));
                }
            });
            if !notice.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            let Some(runs) = &self.results else { return };
            ui.weak(format!(
                "Saved preview · up to {} visits each",
                runs.runs[0].limit
            ));
            coverage_ui(ui,&runs.coverage,&mut self.gap);
            arrival_ui(ui, &runs.audit, &mut self.arrival);
            let mut selected = None;
            for (i, run) in runs.runs.iter().enumerate() {
                let name = match run.policy {
                    PlayPolicy::First => "First",
                    PlayPolicy::Last => "Last",
                    PlayPolicy::Explore => "Explore",
                };
                let status = match run.stop {
                    PlayStop::Ending => "Ending",
                    PlayStop::Blocked => "All locked",
                    PlayStop::DeadEnd => "Dead end",
                    PlayStop::MissingScene(_) => "Broken link",
                    PlayStop::StalePassage(_) => "Stale prose",
                    PlayStop::Loop { .. } => "Loop",
                    PlayStop::VisitLimit => "Visit limit",
                    PlayStop::WorkLimit => "Work limit",
                };
                let count = run.visits.iter().filter(|v| failed(v)).count();
                let suffix = if count == 0 {
                    String::new()
                } else {
                    format!(" · {count} flagged")
                };
                if ui
                    .selectable_label(
                        i == self.policy,
                        format!("{name} · {status} · {} visits{suffix}", run.visits.len()),
                    )
                    .clicked()
                {
                    selected = Some(i);
                }
            }
            if let Some(i) = selected {
                self.select(i);
            }
            let Some(runs) = &self.results else { return };
            let run = &runs.runs[self.policy];
            ui.weak(match run.policy {
                PlayPolicy::First => "Takes the first available choice.",
                PlayPolicy::Last => "Takes the last available choice.",
                PlayPolicy::Explore => {
                    "Prefers an unvisited scene, then the first available choice."
                }
            });
            ui.separator();
            let warning = match &run.stop {
                PlayStop::Loop { first_visit } => Some(format!(
                    "Visit {} repeats the state at visit {first_visit}.",
                    run.visits.len()
                )),
                PlayStop::Blocked => Some("No choices unlocked on this path.".into()),
                PlayStop::DeadEnd => Some("No choices or ending here.".into()),
                PlayStop::MissingScene(id) => Some(format!("Missing destination · {id}")),
                PlayStop::StalePassage(id) => Some(format!(
                    "Review conditional prose in {id} before continuing."
                )),
                PlayStop::WorkLimit => Some("Incomplete · rule or evidence budget reached.".into()),
                PlayStop::VisitLimit => {
                    Some("Incomplete · increase the visit limit to continue.".into())
                }
                PlayStop::Ending => None,
            };
            if let Some(message) = warning {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
            if !run.visits.is_empty() {
                let jump = self.motif.ui(ui, run);
                if let Some((visit, page)) = jump {
                    self.visit = visit;
                    self.page = page;
                    self.choice_page = 0;
                }
                let before = self.visit;
                let last = run.visits.len() - 1;
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.visit > 0, egui::Button::new("Earlier"))
                        .clicked()
                    {
                        self.visit -= 1;
                    }
                    ui.strong(format!("{} / {}", self.visit + 1, last + 1));
                    if ui
                        .add_enabled(self.visit < last, egui::Button::new("Later"))
                        .clicked()
                    {
                        self.visit += 1;
                    }
                });
                let flagged = run.visits.iter().filter(|v| failed(v)).count();
                if flagged > 0
                    && (flagged > 1 || !failed(&run.visits[self.visit]))
                    && ui
                        .small_button(if flagged == 1 {
                            "Go to flagged visit"
                        } else {
                            "Next flagged visit"
                        })
                        .clicked()
                {
                    let total = run.visits.len();
                    if let Some(next) = (1..=total)
                        .map(|i| (self.visit + i) % total)
                        .find(|&i| failed(&run.visits[i]))
                    {
                        self.visit = next;
                    }
                }
                if before != self.visit {
                    self.page = 0;
                    self.choice_page = 0;
                }
                let visit = &run.visits[self.visit];
                let heading = ui.strong(short(&visit.title));
                if jump.is_some() {
                    heading.scroll_to_me(Some(egui::Align::Min));
                }
                ui.weak(&visit.scene);
                if let Some(prev) = self.visit.checked_sub(1).map(|i| &run.visits[i])
                    && let Some(i) = prev.chosen
                {
                    ui.label(format!("Via {}", short(&prev.offered[i])));
                }
                if !visit.items_gained.is_empty() {
                    ui.label(format!("Picked up · {}", visit.items_gained.join(" · ")));
                }
                if !visit.items_lost.is_empty() {
                    ui.label(format!("Lost · {}", visit.items_lost.join(" · ")));
                }
                if let Some(first) = visit.repeated_from {
                    ui.weak(format!("Same passage as visit {first} · check whether the repetition is intentional."));
                }
                if let Some(previous) = self.visit.checked_sub(1).map(|i| &run.visits[i])
                    && previous.day > visit.day {
                    ui.weak(format!("Story day {} at visit {} → {} here. Check for a flashback or unset day (0).", previous.day, self.visit, visit.day));
                }
                // Bound layout work even for long unbroken Unicode passages.
                let text = &visit.markdown;
                let start = text.floor_char_boundary(self.page * 2048);
                let end = text.floor_char_boundary(((self.page + 1) * 2048).min(text.len()));
                egui::ScrollArea::vertical()
                    .id_salt(("witness", self.policy, self.visit, self.page))
                    .max_height(144.)
                    .show(ui, |ui| {
                        ui.label(&text[start..end]);
                    });
                if start > 0 || end < text.len() {
                    ui.horizontal_wrapped(|ui| {
                        if start > 0 && ui.small_button("Previous text").clicked() {
                            self.page -= 1;
                        }
                        if end < text.len() && ui.small_button("More text").clicked() {
                            self.page += 1;
                        }
                    });
                }
                if let Some(i) = visit.chosen {
                    ui.strong(format!(
                        "Chose {} → {}",
                        short(&visit.offered[i]),
                        visit.destinations[i]
                    ));
                }
                if let Some(check) = &visit.contract {
                    contract::show_check(ui, "Contract", check);
                }
                if visit.blocked > 0 {
                    ui.weak(format!("Locked choices · {}", visit.blocked));
                }
                if !visit.offered.is_empty() {
                    ui.collapsing(
                        format!("Available choices · {}", visit.offered.len()),
                        |ui| {
                            let offset = self.choice_page * 8;
                            for (label, to) in visit
                                .offered
                                .iter()
                                .zip(&visit.destinations)
                                .skip(offset)
                                .take(8)
                            {
                                ui.label(format!("{} → {to}", short(label)));
                            }
                            ui.horizontal_wrapped(|ui| {
                                if offset > 0 && ui.small_button("Previous choices").clicked() {
                                    self.choice_page -= 1;
                                }
                                if offset + 8 < visit.offered.len()
                                    && ui.small_button("More choices").clicked()
                                {
                                    self.choice_page += 1;
                                }
                            });
                        },
                    );
                }
            }
            if ui.small_button("Clear results").clicked() {
                self.motif = Default::default();
                self.results = None;
            }
        });
        request
    }
}

fn short(text: &str) -> std::borrow::Cow<'_, str> {
    if text.len() <= 256 {
        text.into()
    } else {
        format!("{}…", &text[..text.floor_char_boundary(256)]).into()
    }
}

fn coverage_ui(ui: &mut egui::Ui, report: &qt_novel::PlayCoverage, index: &mut usize) {
    ui.collapsing("Path coverage", |ui| {
        for (label, count) in [
            ("Scenes visited", &report.scenes),
            ("Choices taken", &report.choices),
            ("Endings reached", &report.endings),
        ] {
            ui.label(format!("{label} · {} / {}", count.hit, count.total));
        }
        if let Some(reason) = &report.incomplete {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Reachability unknown. {reason}"),
            );
        }
        if report.omitted > 0 {
            ui.weak(format!(
                "{} more gaps omitted at the report limit.",
                report.omitted
            ));
        }
        if report.gaps.is_empty() {
            if report.omitted == 0 {
                ui.weak("All listed items sampled. Other paths may exist.");
            }
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*index > 0, egui::Button::new("Previous"))
                .clicked()
            {
                *index -= 1;
            }
            ui.label(format!("Gap {} / {}", *index + 1, report.gaps.len()));
            if ui
                .add_enabled(*index + 1 < report.gaps.len(), egui::Button::new("Next"))
                .clicked()
            {
                *index += 1;
            }
        });
        let gap = &report.gaps[*index];
        let target = if let Some(slot) = gap.choice {
            format!(
                "Choice #{} · {}",
                slot + 1,
                short(gap.label.as_deref().unwrap_or_default())
            )
        } else if gap.ending {
            "Ending".into()
        } else {
            "Scene".into()
        };
        if let Some(title) = &gap.title {
            ui.strong(short(title));
        }
        ui.label(format!("{} · {target}", short(&gap.scene)));
        match gap.reachable {
            Some(true) => {
                ui.label("Reachable · missed by these runs");
                if let Some(path) = &gap.witness {
                    egui::ScrollArea::vertical()
                        .id_salt(("coverage_path", *index))
                        .max_height(96.)
                        .show(ui, |ui| {
                            ui.label(path);
                        });
                } else {
                    ui.weak("Route omitted at the report limit.");
                }
            }
            Some(false) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Unreachable under current rules",
                );
            }
            None => {
                ui.weak("Unsampled · reachability unknown");
            }
        }
    });
}

fn arrival_ui(ui: &mut egui::Ui, audit: &qt_novel::ArrivalAudit, index: &mut usize) {
    let total = audit.findings.len() + audit.omitted;
    let label = if audit.incomplete.is_some() {
        "Scene arrivals · incomplete".into()
    } else if total == 0 {
        format!("Scene arrivals · {} checked", audit.checked)
    } else {
        format!("Scene arrivals · {total} to review")
    };
    ui.collapsing(label, |ui| {
        ui.weak(format!("{} arrivals checked across reachable choices, including paths outside the three runs.", audit.checked));
        if let Some(reason) = &audit.incomplete {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Check incomplete. {reason}"));
        }
        if audit.omitted > 0 {
            ui.weak(format!("{} more arrivals omitted at the report limit.", audit.omitted));
        }
        if !audit.findings.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(*index > 0, egui::Button::new("Previous")).clicked() {
                    *index -= 1;
                }
                ui.label(format!("{} / {}", *index + 1, audit.findings.len()));
                if ui.add_enabled(*index + 1 < audit.findings.len(), egui::Button::new("Next")).clicked() {
                    *index += 1;
                }
            });
            let finding = &audit.findings[*index];
            ui.strong(short(&finding.title)).on_hover_text(&finding.scene);
            if finding.alternate {
                ui.weak("Alternate passage");
            }
            for concern in &finding.concerns {
                ui.colored_label(ui.visuals().warn_fg_color, concern);
            }
            if let Some((from, to)) = finding.flashback {
                ui.label(format!("Day {from} → day {to} · intended flashback?"));
            }
            ui.strong("How to reach it");
            egui::ScrollArea::vertical()
                .id_salt(("arrival_path", *index))
                .max_height(112.)
                .show(ui, |ui| { ui.label(&finding.witness); });
        }
        ui.weak("Checks passage rules and changes of day. Review the prose and character knowledge separately.");
    });
}
