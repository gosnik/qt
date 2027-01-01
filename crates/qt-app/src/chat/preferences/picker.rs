//! A conversation-specific view of the project catalog. Display paths are never parsed
//! back into IDs, including when two providers offer the same model.
use super::Preferences;
use egui::{Key, Modifiers, Popup, RichText, Ui};
use qt_core::{Conversation, ModelInfo, ModelRef};
use std::collections::{HashMap, HashSet};

struct Entry {
    id: ModelRef,
    name: String,
    path: Vec<String>,
    terms: String,
    scoped: bool,
    available: bool,
}

fn groups(model: &ModelRef) -> Vec<String> {
    let mut path = vec![model.provider.clone()];
    let mut slug = model.id.as_str();
    if model.provider.eq_ignore_ascii_case("openrouter") {
        if let Some((publisher, rest)) = slug.split_once('/')
            && !publisher.is_empty()
            && !rest.is_empty()
        {
            path.push(publisher.to_owned());
            slug = rest;
        }
    } else if !matches!(
        model.provider.as_str(),
        "openai" | "openai-codex" | "anthropic" | "google" | "google-gemini-cli"
    ) {
        return path;
    }
    // Dated snapshots and terminal dotted versions only. Never split
    // parameter sizes, quantization tags, arbitrary suffixes or route IDs.
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some((base, suffix)) = slug.rsplit_once('-') {
        let date = slug
            .len()
            .checked_sub(11)
            .and_then(|i| slug.get(i..))
            .filter(|s| {
                s.as_bytes()[0] == b'-'
                    && s.as_bytes()[5] == b'-'
                    && s.as_bytes()[8] == b'-'
                    && s[1..].split('-').all(numeric)
            });
        if let Some(date) = date.filter(|d| d.len() < slug.len()) {
            path.push(slug[..slug.len() - date.len()].to_owned());
        } else if !base.is_empty()
            && ((suffix.len() == 8 && numeric(suffix))
                || (suffix.contains('.') && suffix.split('.').all(numeric)))
        {
            path.push(base.to_owned());
        }
    }
    path
}

#[derive(Default)]
pub(super) struct Picker {
    pub(super) request: Option<String>,
    entries: Vec<Entry>,
    expanded: HashSet<Vec<String>>,
    query: String,
    status: String,
    scoped: bool,
    has_scope: bool,
    current: Option<ModelRef>,
    enabled_models: Vec<String>,
    settings_revision: u64,
    focus: bool,
    reveal: bool,
    cursor: usize,
}

enum Row<'a> {
    Group(&'a [String], bool),
    Leaf(&'a Entry),
}

impl Picker {
    pub(super) fn projection_changed(&mut self, conversation: &Conversation) -> bool {
        let engine = conversation.engine();
        if self.settings_revision != engine.settings_revision() {
            self.settings_revision = engine.settings_revision();
            if self.enabled_models != engine.settings().enabled_models() {
                return true;
            }
        }
        self.current != conversation.model()
    }

    pub(super) fn catalog(
        &mut self,
        models: &[ModelInfo],
        conversation: &Conversation,
        status: String,
    ) {
        let current = conversation.model();
        let engine = conversation.engine();
        self.current = current.clone();
        self.settings_revision = engine.settings_revision();
        self.enabled_models = engine.settings().enabled_models();
        self.has_scope = !self.enabled_models.is_empty();
        let scope = engine.scoped_models(models);
        self.status = status;
        self.entries.clear();
        let mut seen = HashSet::new();
        let mut counts = HashMap::new();
        for m in models {
            let id = m.model_ref();
            if !seen.insert(id.clone()) {
                continue;
            }
            let path = groups(&id);
            *counts.entry(path.clone()).or_insert(0usize) += 1;
            let scoped = scope.contains(&id) || Some(&id) == current.as_ref();
            self.entries.push(Entry {
                terms: format!("{} {} {}", id, m.name, path.join(" ")).to_lowercase(),
                id,
                name: m.name.clone(),
                path,
                scoped,
                available: true,
            });
        }
        for e in &mut self.entries {
            let depth = if e.id.provider.eq_ignore_ascii_case("openrouter") && e.id.id.contains('/')
            {
                2
            } else {
                1
            };
            if e.path.len() > depth && counts[&e.path] == 1 {
                e.path.pop();
            }
        }
        if let Some(id) = &current
            && !seen.contains(id)
        {
            self.entries.push(Entry {
                id: id.clone(),
                name: "Current · unavailable".into(),
                path: vec![id.provider.clone()],
                terms: id.to_string().to_lowercase(),
                scoped: true,
                available: false,
            });
        }
        self.entries
            .sort_by(|a, b| a.path.cmp(&b.path).then(a.id.id.cmp(&b.id.id)));
        if let Some(e) = self
            .entries
            .iter()
            .find(|e| Some(&e.id) == current.as_ref())
        {
            for i in 1..=e.path.len() {
                self.expanded.insert(e.path[..i].to_vec());
            }
        }
        self.reveal = true;
    }

    fn list(&mut self, ui: &mut Ui, current: Option<&ModelRef>, loading: bool) -> Option<ModelRef> {
        let mut key = ui.input_mut(|i| {
            [
                Key::ArrowDown,
                Key::ArrowUp,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::Enter,
            ]
            .into_iter()
            .find(|key| {
                (!matches!(key, Key::ArrowLeft | Key::ArrowRight) || self.query.is_empty())
                    && i.consume_key(Modifiers::NONE, *key)
            })
        });
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search models or providers")
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.focus) {
            search.request_focus();
        }
        if search.changed() {
            self.reveal = true;
        }
        if loading {
            ui.spinner();
            if self.entries.is_empty() {
                return None;
            }
        }
        let query = self.query.to_lowercase();
        let filtering = !query.trim().is_empty();
        let mut rows = Vec::new();
        let mut previous: &[String] = &[];
        for e in &self.entries {
            if (self.has_scope && self.scoped && !e.scoped)
                || !query.split_whitespace().all(|word| e.terms.contains(word))
            {
                continue;
            }
            let mut visible = true;
            for depth in 1..=e.path.len() {
                let group = &e.path[..depth];
                let open = filtering || self.expanded.contains(group);
                if !previous.starts_with(group) {
                    rows.push(Row::Group(group, open));
                }
                if !open {
                    visible = false;
                    break;
                }
            }
            previous = &e.path;
            if visible {
                rows.push(Row::Leaf(e));
            }
        }
        if rows.is_empty() {
            ui.weak("No matching models");
            return None;
        }
        let mut scroll = std::mem::take(&mut self.reveal);
        if scroll {
            self.cursor = rows
                .iter()
                .position(|row| match row {
                    Row::Leaf(e) if filtering => e.available,
                    Row::Leaf(e) => Some(&e.id) == current,
                    Row::Group(..) => false,
                })
                .unwrap_or(0);
        }
        self.cursor = self.cursor.min(rows.len() - 1);
        if let Some(k) = key {
            scroll = true;
            match k {
                Key::ArrowDown => self.cursor = (self.cursor + 1).min(rows.len() - 1),
                Key::ArrowUp => self.cursor = self.cursor.saturating_sub(1),
                Key::ArrowLeft if !matches!(rows[self.cursor], Row::Group(_, true)) => {
                    let depth = match rows[self.cursor] {
                        Row::Group(g, _) => g.len() - 1,
                        Row::Leaf(e) => e.path.len(),
                    };
                    if let Some(i) = rows[..self.cursor]
                        .iter()
                        .rposition(|row| matches!(row,Row::Group(g,_) if g.len()==depth))
                    {
                        self.cursor = i;
                        key = None;
                    }
                }
                Key::ArrowRight if matches!(rows[self.cursor], Row::Group(_, true)) => {
                    self.cursor = (self.cursor + 1).min(rows.len() - 1);
                    key = None;
                }
                _ => {}
            }
        }
        let mut pick = None;
        let height = (ui.ctx().content_rect().height() - 210.).clamp(110., 360.);
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .animated(false)
            .show(ui, |ui| {
                for (i, row) in rows.iter().enumerate() {
                    let focused = i == self.cursor;
                    let (depth, text, help) = match row {
                        Row::Group(g, open) => (
                            g.len() - 1,
                            RichText::new(format!(
                                "{}  {}",
                                if *open { "▾" } else { "▸" },
                                g[g.len() - 1]
                            ))
                            .strong(),
                            g.join(" / "),
                        ),
                        Row::Leaf(e) => {
                            let active = Some(&e.id) == current;
                            let title = if !e.available {
                                format!("{}  ·  Unavailable", e.id.id)
                            } else if !e.name.is_empty()
                                && e.name != e.id.id
                                && !e.name.ends_with(&e.id.id)
                            {
                                format!("{}  ·  {}", e.name, e.id.id)
                            } else {
                                e.id.id.clone()
                            };
                            let title = if active {
                                format!("✓  {title}")
                            } else {
                                title
                            };
                            let mut text = RichText::new(title);
                            if active {
                                text = text.color(ui.visuals().hyperlink_color);
                            }
                            if !e.available {
                                text = text.weak();
                            }
                            (e.path.len(), text, format!("{}\n{}", e.name, e.id))
                        }
                    };
                    let response = ui
                        .horizontal(|ui| {
                            ui.add_space(depth as f32 * 14.);
                            ui.add(
                                egui::Button::selectable(focused, text)
                                    .right_text("")
                                    .truncate()
                                    .min_size(egui::vec2(ui.available_width(), 24.)),
                            )
                        })
                        .inner
                        .on_hover_text(help);
                    if focused && scroll {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    let activate = response.clicked() || (focused && key == Some(Key::Enter));
                    match row {
                        Row::Group(g, open) if !filtering => {
                            if activate
                                || (focused
                                    && matches!(
                                        (key, *open),
                                        (Some(Key::ArrowRight), false)
                                            | (Some(Key::ArrowLeft), true)
                                    ))
                            {
                                if *open {
                                    self.expanded.remove(*g);
                                } else {
                                    self.expanded.insert(g.to_vec());
                                }
                                self.cursor = i;
                                search.request_focus();
                            }
                        }
                        Row::Leaf(e) if activate && e.available => pick = Some(e.id.clone()),
                        _ => {}
                    }
                }
            });
        pick
    }
}

impl Preferences {
    pub(in crate::chat) fn model_button(&mut self, ui: &mut Ui, enabled: bool) -> Option<ModelRef> {
        let current = self.conversation.model();
        let label = current.as_ref().map_or("Model", |m| m.id.as_str());
        let width = (ui.available_width() - 252.).clamp(110., 166.);
        let button = ui
            .add_enabled_ui(enabled, |ui| {
                ui.add_sized(
                    [width, 24.],
                    egui::Button::new(format!("▾  {label}")).truncate(),
                )
            })
            .inner
            .on_hover_text(
                current
                    .as_ref()
                    .map_or_else(|| "Choose model".into(), ToString::to_string),
            );
        let id = ui.make_persistent_id(("model-picker", self.conversation.session_id()));
        let requested = self.picker.request.take();
        if button.clicked() && Popup::is_id_open(ui.ctx(), id) {
            Popup::close_id(ui.ctx(), id);
        } else if button.clicked() || requested.is_some() {
            self.picker.scoped = requested.is_none();
            self.picker.query = requested.unwrap_or_default();
            self.picker.focus = true;
            self.picker.reveal = true;
            Popup::open_id(ui.ctx(), id);
        }
        let mut pick = None;
        Popup::from_response(&button)
            .id(id)
            .open_memory(None)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(404.)
            .show(|ui| {
                ui.set_width(388.);
                self.poll();
                self.sync_models(false);
                ui.horizontal(|ui| {
                    ui.strong("Choose model");
                    if self.picker.has_scope
                        && ui.checkbox(&mut self.picker.scoped, "In scope").changed()
                    {
                        self.picker.reveal = true;
                    }
                    if ui
                        .add_enabled(!self.discovering, egui::Button::new("Refresh"))
                        .clicked()
                    {
                        self.picker.focus = true;
                        self.sync_models(true);
                    }
                });
                if let Some(m) = &current {
                    ui.add(egui::Label::new(format!("Current · {m}")).truncate())
                        .on_hover_text(m.to_string());
                }
                pick = self.picker.list(ui, current.as_ref(), self.discovering);
                if !self.discovering {
                    ui.add(egui::Label::new(&self.picker.status).truncate())
                        .on_hover_text(&self.picker.status);
                }
                if pick.is_some() {
                    ui.close();
                }
            });
        pick
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_keep_namespaces_and_ambiguous_local_names() {
        for (provider, id, expected) in [
            (
                "openrouter",
                "harbour/beacon-2.0",
                vec!["openrouter", "harbour", "beacon"],
            ),
            (
                "openrouter",
                "coast/beacon-2026-01-30",
                vec!["openrouter", "coast", "beacon"],
            ),
            (
                "openrouter",
                "coast/beacon:free",
                vec!["openrouter", "coast"],
            ),
            ("openai", "beacon-20260130", vec!["openai", "beacon"]),
            (
                "openai-compatible:local",
                "coast/beacon-2.0",
                vec!["openai-compatible:local"],
            ),
            ("ollama:studio", "light:7b", vec!["ollama:studio"]),
            ("direct", "beacon-2.0", vec!["direct"]),
        ] {
            assert_eq!(groups(&ModelRef::new(provider, id)), expected);
        }
    }
}
