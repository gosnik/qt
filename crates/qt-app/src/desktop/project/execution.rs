//! Inspect recorded activity without changing the selected thread. Only the
//! explicit Open thread action hands a destination to desktop navigation.
use chrono::{DateTime, Utc};
use egui::{Color32, Ui};
use qt_core::activity::{ActivitySpan, RunOutcome};

#[derive(Default, PartialEq, Copy, Clone)]
enum Filter {
    #[default]
    All,
    Live,
    Reviews,
    Issues,
}

impl Filter {
    fn accepts(self, span: &ActivitySpan) -> bool {
        match self {
            Self::All => true,
            Self::Live => span.outcome.is_none(),
            Self::Reviews => span.parent.is_some(),
            Self::Issues => matches!(
                span.outcome,
                Some(RunOutcome::Failed | RunOutcome::Interrupted)
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    selected: Option<String>,
    filter: Filter,
    window: Option<Window>,
    reveal: bool,
}

#[derive(Clone, Copy)]
struct Window {
    left: i64,
    right: i64,
}

impl Window {
    fn extent(self) -> i64 {
        self.right - self.left
    }
    fn within(self, bounds: Self) -> Self {
        let width = self.extent().clamp(100, bounds.extent());
        let left = self.left.clamp(bounds.left, bounds.right - width);
        Self {
            left,
            right: left + width,
        }
    }
    fn scale(self, bounds: Self, center: i64, factor: f64) -> Self {
        let width = ((self.extent() as f64 * factor) as i64).clamp(100, bounds.extent());
        let left = center - width / 2;
        Self {
            left,
            right: left + width,
        }
        .within(bounds)
    }
    fn shift(self, bounds: Self, direction: i64) -> Self {
        let offset = direction * self.extent() / 2;
        Self {
            left: self.left + offset,
            right: self.right + offset,
        }
        .within(bounds)
    }
    fn x(self, time: i64, rect: egui::Rect) -> f32 {
        rect.left()
            + rect.width() * ((time - self.left) as f64 / self.extent() as f64).clamp(0., 1.) as f32
    }
}

fn time(ms: i64, detailed: bool) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|dt| {
            dt.format(if detailed {
                "%Y-%m-%d %H:%M:%S%.3f"
            } else {
                "%H:%M:%S%.3f"
            })
            .to_string()
        })
        .unwrap_or_default()
}

fn status(span: &ActivitySpan) -> &'static str {
    match span.outcome {
        None if span.parent.is_some() => "Pending",
        None => "Running",
        Some(RunOutcome::Completed) if span.parent.is_some() => "Closed",
        Some(RunOutcome::Completed) => "Completed",
        Some(RunOutcome::Cancelled) => "Cancelled",
        Some(RunOutcome::Failed) => "Failed",
        Some(RunOutcome::Interrupted) => "Interrupted",
    }
}

fn tint(span: &ActivitySpan, ui: &Ui) -> Color32 {
    match span.outcome {
        Some(RunOutcome::Cancelled) => ui.visuals().weak_text_color(),
        Some(RunOutcome::Failed | RunOutcome::Interrupted) => ui.visuals().error_fg_color,
        None => ui.visuals().warn_fg_color,
        _ => ui.visuals().hyperlink_color,
    }
}

fn duration(ms: i64) -> String {
    match ms {
        ..0 => "Clock changed".into(),
        0..1000 => format!("{ms} ms"),
        1000..60000 => format!("{:.1} s", ms as f64 / 1000.),
        _ => format!("{}m {}s", ms / 60000, ms / 1000 % 60),
    }
}

fn label(span: &ActivitySpan, now: i64) -> String {
    let elapsed = span
        .started_ms
        .map(|s| duration(span.ended_ms.unwrap_or(now) - s))
        .unwrap_or_else(|| "Start unavailable".into());
    format!(
        "{} {} · {} · {}",
        if span.parent.is_some() {
            "Review"
        } else {
            "Run"
        },
        span.id.get(..6).unwrap_or_default(),
        status(span),
        elapsed
    )
}

impl Panel {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        project: &str,
        history: &[ActivitySpan],
        threads: &[(String, String)],
    ) -> Option<String> {
        let spans: Vec<_> = history.iter().filter(|s| s.project_id == project).collect();
        if spans.is_empty() {
            ui.strong("Execution timeline");
            ui.weak("No retained runs or reviews for this project.");
            return None;
        }
        let now = Utc::now().timestamp_millis();
        ui.horizontal_wrapped(|ui| {
            for (name, filter) in [
                ("All", Filter::All),
                ("Live", Filter::Live),
                ("Reviews", Filter::Reviews),
                ("Issues", Filter::Issues),
            ] {
                if ui
                    .selectable_value(&mut self.filter, filter, name)
                    .changed()
                {
                    self.window = None;
                }
            }
        });
        let visible: Vec<_> = spans
            .iter()
            .copied()
            .filter(|s| self.filter.accepts(s))
            .collect();
        if visible.is_empty() {
            ui.weak("No matching activity.");
            return None;
        }
        if visible
            .iter()
            .any(|s| s.outcome.is_none() && s.started_ms.is_some())
        {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        let first = visible
            .iter()
            .filter_map(|s| s.started_ms.or(s.ended_ms))
            .min();
        let end = visible
            .iter()
            .map(|s| s.ended_ms.unwrap_or(now))
            .max()
            .unwrap_or(now);
        let dated = first.is_some();
        let first = first.unwrap_or(now);
        let bounds = Window {
            left: first,
            right: end.max(first + 100),
        };
        let mut window = self.window.unwrap_or(bounds).within(bounds);
        if dated {
            ui.horizontal_wrapped(|ui| {
                for (text, desc, direction) in [("<", "Earlier", -1), (">", "Later", 1)] {
                    if ui.small_button(text).on_hover_text(desc).clicked() {
                        window = window.shift(bounds, direction);
                        self.window = Some(window);
                    }
                }
                for (text, desc, factor) in [("−", "Zoom out", 2.), ("+", "Zoom in", 0.5)] {
                    if ui.small_button(text).on_hover_text(desc).clicked() {
                        let center = visible
                            .iter()
                            .find(|s| Some(&s.id) == self.selected.as_ref())
                            .and_then(|s| s.started_ms.or(s.ended_ms))
                            .filter(|t| (window.left..=window.right).contains(t))
                            .unwrap_or(window.left + window.extent() / 2);
                        window = window.scale(bounds, center, factor);
                        self.window = Some(window);
                    }
                }
                if ui.small_button("Fit").clicked() {
                    self.window = None;
                    window = bounds;
                }
                ui.weak(format!("{} · UTC", duration(window.extent())));
            });
            ui.horizontal_wrapped(|ui| {
                let dates =
                    window.left.div_euclid(86_400_000) != window.right.div_euclid(86_400_000);
                ui.label(time(window.left, dates));
                ui.weak("to");
                ui.label(time(window.right, dates));
            });
        }
        // Explicit keyboard-focusable navigation also reaches events outside
        // a zoomed range. Selecting a step never opens its conversation.
        let index = visible
            .iter()
            .position(|s| Some(&s.id) == self.selected.as_ref());
        ui.horizontal_wrapped(|ui| {
            for (title, target) in [
                ("Newer", index.and_then(|i| i.checked_sub(1))),
                (
                    if index.is_none() {
                        "Inspect latest"
                    } else {
                        "Older"
                    },
                    Some(index.map_or(0, |i| i + 1)).filter(|i| *i < visible.len()),
                ),
            ] {
                if ui
                    .add_enabled(target.is_some(), egui::Button::new(title).small())
                    .clicked()
                    && let Some(i) = target
                {
                    self.selected = Some(visible[i].id.clone());
                    self.reveal = true;
                    self.window = None;
                }
            }
            ui.weak(format!("{} recorded", visible.len()));
        });
        let selected = visible
            .iter()
            .copied()
            .find(|s| Some(&s.id) == self.selected.as_ref());
        let mut jump = None;
        let mut tracks = egui::ScrollArea::vertical().id_salt("execution-tracks");
        if std::mem::take(&mut self.reveal) {
            tracks = tracks.vertical_scroll_offset(0.);
        }
        tracks.show(ui, |ui| {
            if let Some(s) = selected {
                ui.group(|ui| {
                    ui.strong(label(s, now));
                    if let Some(start) = s.started_ms {
                        ui.label(format!("Start  {}", time(start, true)));
                    }
                    if let Some(end) = s.ended_ms {
                        ui.label(format!("End    {}", time(end, true)));
                    }
                    if let Some(session) = &s.session {
                        let title = threads
                            .iter()
                            .find(|(id, _)| id == session)
                            .map(|(_, name)| name)
                            .filter(|name| !name.is_empty())
                            .unwrap_or(session);
                        ui.add(egui::Label::new(title).truncate())
                            .on_hover_text(format!("Activity {}", s.id));
                        if ui.button("Open thread").on_hover_text(session).clicked() {
                            jump = Some(session.clone());
                        }
                    } else {
                        ui.weak("Thread unavailable");
                    }
                    if let Some(parent) = &s.parent {
                        if let Some(run) =
                            spans.iter().find(|r| r.parent.is_none() && &r.id == parent)
                        {
                            if ui.link(format!("Parent · {}", label(run, now))).clicked() {
                                self.filter = Filter::All;
                                self.selected = Some(run.id.clone());
                                self.window = None;
                            }
                        } else {
                            ui.weak("Parent run unavailable");
                        }
                    } else {
                        for review in spans.iter().filter(|r| r.parent.as_ref() == Some(&s.id)) {
                            if ui.link(label(review, now)).clicked() {
                                self.filter = Filter::All;
                                self.selected = Some(review.id.clone());
                                self.window = None;
                            }
                        }
                    }
                });
            }
            for s in visible {
                let Some(start) = s.started_ms.or(s.ended_ms) else {
                    if ui
                        .selectable_label(Some(&s.id) == self.selected.as_ref(), label(s, now))
                        .clicked()
                    {
                        self.selected = Some(s.id.clone());
                        self.reveal = true;
                    }
                    continue;
                };
                let end = s.ended_ms.unwrap_or(now).max(start);
                if start > window.right || end < window.left {
                    continue;
                }
                ui.push_id(&s.id, |ui| {
                    let name = label(s, now);
                    let row = ui.add_sized(
                        [ui.available_width(), 23.],
                        egui::Button::selectable(Some(&s.id) == self.selected.as_ref(), &name)
                            .truncate(),
                    );
                    if row.clicked() {
                        self.selected = Some(s.id.clone());
                        self.reveal = true;
                    }
                    row.on_hover_text(format!("{name}\n{} UTC", time(start, true)));
                    let (track, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 7.),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(track, 3., ui.visuals().extreme_bg_color);
                    let left = window
                        .x(start, track)
                        .min(track.right() - 3.)
                        .max(track.left());
                    let right = window.x(end, track).max(left + 3.).min(track.right());
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(left, track.top()),
                            egui::pos2(right, track.bottom()),
                        ),
                        3.,
                        tint(s, ui),
                    );
                });
            }
        });
        jump
    }
}
