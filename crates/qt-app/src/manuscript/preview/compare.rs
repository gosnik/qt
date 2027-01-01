//! Counterfactuals never enter Review or its send action.
use super::*;
use qt_novel::{Arrival, RouteConvergence, RouteFinding};

#[derive(Default)]
pub(super) struct Comparison {
    character: String,
    discovery: Option<String>,
    pages: [usize; 4],
    memory_page: usize,
    branch_memory_page: usize,
    visits: [usize; 2],
    result: Option<(String, Box<RouteConvergence>)>,
}

impl Comparison {
    pub(super) fn includes_memory(&self) -> bool {
        self.result
            .as_ref()
            .is_some_and(|(_, report)| report.ledger.is_some())
    }
    pub(super) fn clear(&mut self) {
        self.memory_page = 0;
        self.branch_memory_page = 0;
        self.pages = [0; 4];
        self.result = None;
        self.discovery = None;
    }
    pub(super) fn show_discovery(&mut self, text: String) {
        self.clear();
        self.discovery = Some(text);
    }
    pub(super) fn show(&mut self, name: String, report: Box<RouteConvergence>) {
        self.visits = report.contract.as_ref().map_or([0; 2], |pair| {
            std::array::from_fn(|i| pair[i].len().saturating_sub(1))
        });
        self.result = Some((name, report));
    }
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        journey: &Journey,
        names: &[String],
        can_inspect_memory: bool,
    ) -> Option<Request> {
        let mut request = None;
        ui.collapsing("Compare paths · author", |ui| {
            ui.weak("Author only · includes spoilers. These reports stay out of model requests.");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.character)
                        .hint_text("Facts for reader or @character"),
                )
                .changed()
            {
                self.clear();
            }
            let who = match self.character.trim() {
                "" => Viewpoint::Reader,
                id => Viewpoint::Character(id.to_owned()),
            };
            if ui.button("Discovery across all paths").clicked() {
                self.clear();
                request = Some(Request::Discovery(journey.route.clone(), Some(who.clone())));
            }
            if ui
                .button("Current route evidence")
                .on_hover_text(
                    "All approved author evidence on this route, including undiscovered claims.",
                )
                .clicked()
            {
                self.clear();
                request = Some(Request::Discovery(journey.route.clone(), None));
            }
            if let Some(report) = &self.discovery {
                ui.separator();
                ui.label(report);
                if ui.small_button("Clear report").clicked() {
                    self.clear();
                }
            }
            ui.separator();
            ui.weak("Compare with a saved route ending here.");
            if names.is_empty() && ui.button("List saved routes").clicked() {
                request = Some(Request::List);
            }
            for name in names {
                if ui.button(format!("Compare with {name}")).clicked() {
                    self.clear();
                    request = Some(Request::Compare(
                        journey.reader.clone(),
                        journey.route.clone(),
                        name.clone(),
                        who.clone(),
                    ));
                }
            }
            if can_inspect_memory && self.character.trim().is_empty() && !names.is_empty() {
                ui.collapsing("Story Memory · reader", |ui| {
                    ui.weak("Compare earlier manuscript decisions and changes approved on each path. Only supported facts are shown.");
                    for name in names {
                        if ui.button(format!("Check memory with {name}")).clicked() {
                            self.clear();
                            request = Some(Request::CompareMemory(
                                journey.reader.clone(),
                                journey.route.clone(),
                                name.clone(),
                            ));
                        }
                    }
                });
            }
            if let Some((name, report)) = &self.result {
                ui.separator();
                ui.strong(report.title(journey.route.current()));
                let who = self.character.trim();
                ui.weak(format!(
                    "Author state · facts for {}",
                    if who.is_empty() { "the reader" } else { who }
                ));
                if let Some(pair) = &report.ledger {
                    memory(ui, name, pair, &mut self.memory_page);
                }
                if let Some(pair) = &report.branch_decisions {
                    branch_memory(ui, name, pair, &mut self.branch_memory_page);
                }
                ui.push_id("current", |ui| {
                    paths(ui, "Current path", &report.current, report)
                });
                ui.push_id("checkpoint", |ui| paths(ui, name, &report.saved, report));
                if let Some([a, b]) = &report.contract {
                    ui.separator();
                    ui.strong("Saved contract");
                    contract::checks(ui, "Current", a, &mut self.visits[0]);
                    contract::checks(ui, name, b, &mut self.visits[1]);
                }
                if !report.conflicts.is_empty() {
                    ui.separator();
                    ui.colored_label(ui.visuals().warn_fg_color, "Conflicting relationships");
                    for conflict in page(ui, &report.conflicts, &mut self.pages[0]) {
                        ui.label(conflict.pair.replace('>', " → "));
                        ui.label(format!(
                            "Current · {}\n{name} · {}",
                            conflict.current, conflict.saved
                        ));
                    }
                }
                findings(ui, "Both paths", &report.common, report, &mut self.pages[1]);
                findings(
                    ui,
                    "Current only",
                    &report.current_only,
                    report,
                    &mut self.pages[2],
                );
                findings(
                    ui,
                    &format!("{name} only"),
                    &report.saved_only,
                    report,
                    &mut self.pages[3],
                );
                if ui.small_button("Clear comparison").clicked() {
                    self.clear();
                }
            }
        });
        request
    }
}

fn paths(ui: &mut egui::Ui, name: &str, visits: &[Arrival], report: &RouteConvergence) {
    ui.collapsing(format!("{name} · {} visits", visits.len()), |ui| {
        egui::ScrollArea::vertical().max_height(150.).show_rows(
            ui,
            ui.text_style_height(&egui::TextStyle::Body),
            visits.len(),
            |ui, range| {
                for i in range {
                    let visit = &visits[i];
                    let text = format!(
                        "{} · {} → {}",
                        i + 1,
                        visit.via.as_deref().unwrap_or("Start"),
                        report.title(&visit.scene)
                    );
                    ui.add(egui::Label::new(&text).truncate())
                        .on_hover_text(text);
                }
            },
        );
    });
}

pub(super) fn page<'a, T>(ui: &mut egui::Ui, items: &'a [T], index: &mut usize) -> &'a [T] {
    const SIZE: usize = 8;
    let count = items.len().div_ceil(SIZE);
    if count <= 1 {
        return items;
    }
    *index = (*index).min(count - 1);
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(*index > 0, egui::Button::new("Previous"))
            .clicked()
        {
            *index -= 1;
        }
        ui.weak(format!("{} / {count}", *index + 1));
        if ui
            .add_enabled(*index + 1 < count, egui::Button::new("Next"))
            .clicked()
        {
            *index += 1;
        }
    });
    &items[*index * SIZE..items.len().min((*index + 1) * SIZE)]
}

fn findings(
    ui: &mut egui::Ui,
    title: &str,
    items: &[RouteFinding],
    report: &RouteConvergence,
    index: &mut usize,
) {
    ui.separator();
    ui.colored_label(
        ui.visuals().hyperlink_color,
        format!("{title} · {}", items.len()),
    );
    for item in page(ui, items, index) {
        match item {
            RouteFinding::Item { id, name } => {
                ui.label(format!("Carrying · {name}")).on_hover_text(id);
            }
            RouteFinding::Counter { id, value } => {
                ui.label(format!("{id} · {value}"));
            }
            RouteFinding::Discovery(id) => {
                ui.label(format!("Flag · {id}"));
            }
            RouteFinding::Relationship { pair, value } => {
                ui.label(format!("{} · {value}", pair.replace('>', " → ")));
            }
            RouteFinding::Knowledge { claim, scenes } => {
                ui.label(claim);
                ui.weak(format!(
                    "Source · {}",
                    scenes
                        .iter()
                        .map(|s| report.title(s))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .on_hover_text(scenes.join(", "));
            }
        }
    }
}

fn memory(
    ui: &mut egui::Ui,
    saved: &str,
    paths: &[Vec<qt_novel::story_ledger::RouteDecision>; 2],
    index: &mut usize,
) {
    use std::collections::BTreeMap;
    let mut grouped = BTreeMap::new();
    for (side, path) in paths.iter().enumerate() {
        for fact in path {
            grouped.entry(&fact.reference).or_insert([None, None])[side] = Some(fact);
        }
    }
    ui.strong("Reader memory · saved snapshot");
    if grouped.is_empty() {
        ui.weak("No approved reader facts verified on these paths.");
        return;
    }
    let rows = grouped.into_values().collect::<Vec<_>>();
    for pair in page(ui, &rows, index) {
        let (scope, fact) = match pair {
            [Some(fact), Some(_)] => ("Both paths", fact),
            [Some(fact), None] => ("Current only", fact),
            [None, Some(fact)] => (saved, fact),
            _ => continue,
        };
        ui.strong(format!("{scope} · day {}", fact.day));
        ui.label(format!("{} · {}", fact.property, fact.value));
        for (name, item) in ["Current", saved].into_iter().zip(pair) {
            if let Some(item) = item {
                ui.weak(format!(
                    "{name} · source visit {} · revealed at {}",
                    item.source_visit, item.reveal_visit
                ));
            }
        }
    }
    ui.weak(
        "Run the check again after edits. A missing fact may have stale or incomplete evidence.",
    );
}

fn branch_memory(
    ui: &mut egui::Ui,
    saved: &str,
    paths: &[Vec<qt_novel::story_ledger::ArrivalItem>; 2],
    index: &mut usize,
) {
    use std::collections::BTreeMap;
    let mut grouped = BTreeMap::new();
    for (side, path) in paths.iter().enumerate() {
        for item in path.iter().filter(|item| item.current) {
            grouped
                .entry(item.property.as_str())
                .or_insert([None, None])[side] = Some(item);
        }
    }
    ui.strong("Reader memory · branch approvals");
    if grouped.is_empty() {
        ui.weak("No current approved branch decisions on these paths.");
        return;
    }
    let rows = grouped.into_iter().collect::<Vec<_>>();
    for (property, pair) in page(ui, &rows, index) {
        let label = match pair {
            [Some(a), Some(b)] if a.id == b.id => "Both paths · same approval",
            [Some(a), Some(b)] if a.value != b.value => "Conflicting values",
            [Some(_), Some(_)] => "Both paths · separate approvals",
            [Some(_), None] => "Current only",
            [None, Some(_)] => saved,
            _ => continue,
        };
        ui.strong(format!("{property} · {label}"));
        for (name, item) in ["Current", saved].into_iter().zip(pair) {
            if let Some(item) = item {
                ui.label(format!("{name} · {}", item.value));
                ui.weak(format!(
                    "Visit {} · day {} · approval {}",
                    item.visit, item.day, item.id
                ))
                .on_hover_text(&item.quote);
            }
        }
    }
    ui.weak("Private author comparison. Review source evidence again after edits.");
}
