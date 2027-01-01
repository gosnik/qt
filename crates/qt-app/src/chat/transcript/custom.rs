//! Cache extension output for this page only. Run at most one callback at a time and never wait in egui.
use egui::Ui;
use qt_core::message::{AgentMessage, CustomMessage};
use qt_runtime::qt_extensions::{Extensions, LoadResult};
use std::{
    collections::HashMap,
    sync::{Arc, Weak, mpsc},
};

#[derive(Default)]
pub(super) struct Renderers {
    owner: String,
    generation: Weak<LoadResult>,
    types: Vec<String>,
    rows: HashMap<String, Row>,
    pending: Option<mpsc::Receiver<Rendered>>,
}

struct Row {
    message: CustomMessage,
    expanded: bool,
    width: u32,
    lines: Option<Result<Vec<String>, String>>,
}

struct Rendered {
    id: String,
    message: CustomMessage,
    expanded: bool,
    width: u32,
    lines: Result<Vec<String>, String>,
}

impl Renderers {
    pub fn prepare(
        &mut self,
        extensions: &Extensions,
        owner: String,
        messages: &[(String, AgentMessage)],
    ) {
        let generation = Arc::downgrade(&extensions.snapshot());
        if owner != self.owner || !generation.ptr_eq(&self.generation) {
            *self = Self {
                generation,
                owner,
                types: extensions.renderer_types(),
                ..Default::default()
            };
        }
        if self.types.is_empty() {
            return;
        }
        if !self.rows.is_empty() {
            let active: HashMap<_, _> = messages
                .iter()
                .filter_map(|(id, m)| match m {
                    AgentMessage::Custom(c) if c.display => Some((id.as_str(), c)),
                    _ => None,
                })
                .collect();
            self.rows
                .retain(|id, row| active.get(id.as_str()) == Some(&&row.message));
        }
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    if let Some(row) = self.rows.get_mut(&result.id)
                        && row.message == result.message
                        && row.width == result.width
                        && row.expanded == result.expanded
                    {
                        row.lines = Some(result.lines);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        extensions: &Extensions,
        id: &str,
        message: &CustomMessage,
    ) -> bool {
        if !self.types.contains(&message.custom_type) {
            return false;
        }
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cell = ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(1.);
        let width = (ui.available_width() / cell).clamp(1., 512.) as u32;
        let row = self.rows.entry(id.into()).or_insert_with(|| Row {
            message: message.clone(),
            expanded: false,
            width,
            lines: None,
        });
        if row.width != width {
            row.width = width;
            row.lines = None;
        }
        if let Some(lines) = &row.lines {
            let lines = match lines {
                Ok(lines) => lines,
                Err(error) => {
                    ui.weak("Using original message").on_hover_text(error);
                    return false;
                }
            };
            if lines.is_empty() {
                return false;
            }
            for line in lines {
                super::selectable(ui, egui::RichText::new(line).monospace());
            }
            if ui
                .small_button(if row.expanded {
                    "Show less"
                } else {
                    "Show details"
                })
                .clicked()
            {
                row.expanded = !row.expanded;
                row.lines = None;
                ui.ctx().request_repaint();
            }
            return true;
        }
        if self.pending.is_none()
            && let Some(generation) = self.generation.upgrade()
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let ctx = ui.ctx().clone();
            let host = extensions.clone();
            let owner = self.owner.clone();
            let id = id.to_owned();
            let message = message.clone();
            let expanded = row.expanded;
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let lines = qt_core::harness::hooks::with_hook_session(Some(&owner), || {
                    host.render_message_in(&generation, &message, width, expanded)
                })
                .unwrap_or_else(|| Ok(vec![]))
                .map_err(|error| error.chars().take(240).collect());
                let _ = tx.send(Rendered {
                    id,
                    message,
                    expanded,
                    width,
                    lines,
                });
                ctx.request_repaint();
            });
        }
        false
    }
}
