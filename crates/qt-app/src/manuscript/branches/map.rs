//! A view of the loaded branch revision. Following a link never changes book order.
mod arrange;

use super::{Book, StoryStructure};
use egui::{Button, Pos2, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::BTreeMap;

pub(super) enum Action {
    Open(usize),
    Edit(usize, usize),
}

const WIDTH: f32 = 250.;
const GAP: f32 = 72.;
const HEADER: f32 = 78.;
const ROW: f32 = 50.;

pub(super) fn show(
    ctx: &egui::Context,
    open: &mut bool,
    book: &Book,
    graph: &StoryStructure,
    current: Option<&str>,
    diagnostics: &BTreeMap<String, Vec<String>>,
) -> Option<Action> {
    let mut action = None;
    egui::Window::new("Branch map")
        .open(open)
        .collapsible(false)
        .default_size(ctx.content_rect().size() * 0.78)
        .show(ctx, |ui| {
            ui.strong(&book.title);
            ui.weak("Open a scene by title. Choose a link to follow it, or Edit to change its destination.");
            ui.separator();
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                action = canvas(ui, book, graph, current, diagnostics);
            });
        });
    action
}

fn canvas(
    ui: &mut Ui,
    book: &Book,
    graph: &StoryStructure,
    current: Option<&str>,
    diagnostics: &BTreeMap<String, Vec<String>>,
) -> Option<Action> {
    let columns = arrange::columns(book, graph);
    let mut cards = vec![Rect::NOTHING; book.scenes.len()];
    let mut targets = BTreeMap::new();
    let origin = ui.cursor().min;
    let mut bottom = 0_f32;
    for (column, rows) in columns.iter().enumerate() {
        let x = 20. + column as f32 * (WIDTH + GAP);
        let mut y = 32.;
        for &index in rows {
            let id = book.scenes[index].id.as_str();
            let count = graph.choices.get(id).map_or(0, Vec::len);
            let height = HEADER + ROW * count as f32;
            cards[index] = Rect::from_min_size(origin + vec2(x, y), vec2(WIDTH, height));
            targets.insert(id, index);
            y += height + 36.;
        }
        bottom = bottom.max(y);
    }
    ui.allocate_space(vec2(columns.len() as f32 * (WIDTH + GAP), bottom));
    let accent = ui.visuals().hyperlink_color;
    for (index, scene) in book.scenes.iter().enumerate() {
        let card = cards[index];
        for (row, choice) in graph
            .choices
            .get(&scene.id)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(&target) = targets.get(choice.to.as_str()) else {
                continue;
            };
            let start = pos2(card.right(), card.top() + HEADER + ROW * row as f32 + 16.);
            let ink = if Some(scene.id.as_str()) == current {
                accent
            } else {
                ui.visuals().weak_text_color()
            };
            connect(ui, start, cards[target], Stroke::new(1.6, ink));
        }
    }
    let mut action = None;
    for (index, scene) in book.scenes.iter().enumerate() {
        let card = cards[index];
        if !ui.is_rect_visible(card) {
            continue;
        }
        let selected = current == Some(scene.id.as_str());
        let stroke = if selected {
            Stroke::new(2., accent)
        } else {
            ui.visuals().window_stroke
        };
        ui.painter().rect(
            card,
            10.,
            ui.visuals().panel_fill,
            stroke,
            StrokeKind::Inside,
        );
        let cell =
            |x, y, width, height| Rect::from_min_size(card.min + vec2(x, y), vec2(width, height));
        ui.push_id(("branch", &scene.id), |ui| {
            let title = if scene.title.is_empty() {
                &scene.id
            } else {
                &scene.title
            };
            if ui
                .put(
                    cell(10., 7., WIDTH - 20., 24.),
                    Button::new(RichText::new(title).strong()).truncate(),
                )
                .on_hover_text(super::scene_label(book, &scene.id))
                .clicked()
            {
                action = Some(Action::Open(index));
            }
            let mut labels = vec![];
            if graph.entry.as_ref() == Some(&scene.id) {
                labels.push("Start");
            }
            if graph.endings.contains(&scene.id) {
                labels.push("Ending");
            }
            if !scene.chapter.is_empty() {
                labels.push(&scene.chapter);
            }
            if labels.is_empty() {
                labels.push(&scene.id);
            }
            let subtitle = labels.join("  ·  ");
            ui.put(
                cell(12., 32., WIDTH - 24., 18.),
                egui::Label::new(RichText::new(&subtitle).color(accent)).truncate(),
            )
            .on_hover_text(subtitle);
            if let Some(messages) = diagnostics.get(&scene.id) {
                let detail = messages.join("\n");
                ui.put(
                    cell(12., 51., WIDTH - 24., 18.),
                    egui::Label::new(RichText::new(&detail).color(ui.visuals().warn_fg_color))
                        .truncate(),
                )
                .on_hover_text(detail);
            } else {
                ui.put(
                    cell(12., 51., WIDTH - 24., 18.),
                    egui::Label::new(RichText::new(&scene.status).weak()).truncate(),
                );
            }
            for (row, choice) in graph
                .choices
                .get(&scene.id)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let y = HEADER + ROW * row as f32;
                let target = targets.get(choice.to.as_str()).copied();
                let destination = target
                    .map(|i| &book.scenes[i].title)
                    .filter(|title| !title.is_empty())
                    .cloned()
                    .unwrap_or_else(|| super::scene_label(book, &choice.to));
                ui.push_id(row, |ui| {
                    let follow = ui
                        .add_enabled_ui(target.is_some(), |ui| {
                            ui.put(
                                cell(10., y, WIDTH - 76., 24.),
                                Button::new(&choice.label).truncate(),
                            )
                        })
                        .inner;
                    if follow
                        .on_hover_text(format!("{} → {destination}", choice.label))
                        .clicked()
                        && let Some(target) = target
                    {
                        action = Some(Action::Open(target));
                    }
                    if ui
                        .put(cell(WIDTH - 58., y, 48., 24.), Button::new("Edit"))
                        .on_hover_text(format!("Edit {}", choice.label))
                        .clicked()
                    {
                        action = Some(Action::Edit(index, row));
                    }
                    ui.put(
                        cell(12., y + 24., WIDTH - 24., 18.),
                        egui::Label::new(RichText::new(format!("→ {destination}")).weak())
                            .truncate(),
                    );
                });
            }
        });
    }
    action
}

fn connect(ui: &Ui, start: Pos2, card: Rect, stroke: Stroke) {
    let painter = ui.painter();
    if card.left() > start.x {
        // Distinct curves keep converging paths separate until the arrowhead.
        let end = card.left_top() + vec2(0., 20.);
        let tip = end - vec2(12., 0.);
        let control = vec2((tip.x - start.x) * 0.6, 0.);
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [start, start + control, tip - control, tip],
            false,
            egui::Color32::TRANSPARENT,
            stroke,
        ));
        painter.arrow(tip, end - tip, stroke);
    } else {
        // Return paths and self loops enter above the title.
        let end = card.center_top();
        let out = start + vec2(22., 0.);
        let tip = end - vec2(0., 16.);
        painter.add(egui::Shape::line(
            vec![start, out, pos2(out.x, tip.y), tip],
            stroke,
        ));
        painter.arrow(tip, end - tip, stroke);
    }
}
