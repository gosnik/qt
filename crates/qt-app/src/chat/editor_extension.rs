//! A script-backed composer. Script callbacks run on a worker, never in egui.
use qt_runtime::qt_extensions::{ExtensionUi, ui::ScriptComponent};
use std::sync::{Arc, mpsc};

#[derive(Default)]
pub(super) struct EditorExtension {
    session: Option<Session>,
}

struct Session {
    component: ScriptComponent,
    input: mpsc::Sender<String>,
    output: mpsc::Receiver<Result<Frame, String>>,
    lines: Vec<String>,
    failed: bool,
}

struct Frame {
    lines: Vec<String>,
    done: Option<serde_json::Value>,
}

impl Session {
    fn new(component: ScriptComponent, width: u32, height: u32) -> Self {
        let (input, events) = mpsc::channel::<String>();
        let (results, output) = mpsc::channel();
        let worker = component.clone();
        std::thread::spawn(move || {
            let render = || {
                worker
                    .render(width, height)
                    .map(|lines| Frame { lines, done: None })
            };
            if results.send(render()).is_err() {
                return;
            }
            while let Ok(data) = events.recv() {
                let result = worker.input(&data).and_then(|response| {
                    if response.done {
                        Ok(Frame {
                            lines: Vec::new(),
                            done: Some(response.value),
                        })
                    } else {
                        render()
                    }
                });
                let finished = result.as_ref().map_or(true, |frame| frame.done.is_some());
                if results.send(result).is_err() || finished {
                    break;
                }
            }
        });
        Self {
            component,
            input,
            output,
            lines: Vec::new(),
            failed: false,
        }
    }
}

impl EditorExtension {
    /// Returns true while the component owns the composer.
    pub(super) fn show(&mut self, ui: &mut egui::Ui, presenter: &dyn ExtensionUi) -> bool {
        let Some(component) = presenter.editor_component_view() else {
            self.session = None;
            return false;
        };
        if self
            .session
            .as_ref()
            .is_none_or(|s| !Arc::ptr_eq(&s.component.call, &component.call))
        {
            self.session = Some(Session::new(
                component.clone(),
                (ui.available_width() / 8.).max(1.) as u32,
                12,
            ));
        }
        let session = self.session.as_mut().expect("component session");
        while let Ok(result) = session.output.try_recv() {
            match result {
                Ok(frame) => {
                    if let Some(value) = frame.done {
                        if let Some(text) = value.as_str() {
                            presenter.set_editor_text(text);
                        }
                        presenter.set_editor_component(None);
                        self.session = None;
                        return false;
                    }
                    session.lines = frame.lines;
                }
                Err(error) => {
                    session.lines = vec![format!("Extension editor: {error}")];
                    session.failed = true;
                }
            }
        }
        let text = if session.lines.is_empty() {
            "Extension editor · click to focus".to_string()
        } else {
            session.lines.join("\n")
        };
        let response = ui.add(egui::Button::new(egui::RichText::new(text).monospace()));
        if response.clicked() {
            response.request_focus();
        }
        if response.has_focus() && !session.failed {
            let events = ui.input(|input| input.events.clone());
            for event in events {
                let data = match event {
                    egui::Event::Text(text) | egui::Event::Paste(text) => Some(text),
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => terminal_key(key, modifiers),
                    _ => None,
                };
                if let Some(data) = data {
                    let _ = session.input.send(data);
                }
            }
        }
        if session.failed && ui.button("Restore standard editor").clicked() {
            presenter.set_editor_component(None);
            self.session = None;
            return false;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
        true
    }
}

fn terminal_key(key: egui::Key, modifiers: egui::Modifiers) -> Option<String> {
    use egui::Key::*;
    let sequence = match key {
        Enter => "\r",
        Backspace => "\x7f",
        Tab if modifiers.shift => "\x1b[Z",
        Tab => "\t",
        Escape => "\x1b",
        ArrowUp => "\x1b[A",
        ArrowDown => "\x1b[B",
        ArrowRight => "\x1b[C",
        ArrowLeft => "\x1b[D",
        Home => "\x1b[H",
        End => "\x1b[F",
        Delete => "\x1b[3~",
        PageUp => "\x1b[5~",
        PageDown => "\x1b[6~",
        _ if modifiers.ctrl && !modifiers.alt => {
            let name = key.name().as_bytes();
            if name.len() == 1 && name[0].is_ascii_alphabetic() {
                return Some(((name[0].to_ascii_lowercase() - b'a' + 1) as char).to_string());
            }
            return None;
        }
        _ => return None,
    };
    Some(sequence.into())
}
