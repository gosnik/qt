//! An `ExtensionUi` presenter which turns blocking extension questions into
//! egui overlays. Extension threads wait on a one-shot channel; egui only
//! dequeues and paints requests, so it never waits for extension work.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use qt_runtime::qt_extensions::ExtensionUi;
use qt_runtime::qt_extensions::ui::NotifyKind;
use qt_runtime::qt_extensions::ui::{ScriptComponent, WorkingLine};

#[derive(Clone, Default)]
struct Presentation {
    status: BTreeMap<String, String>,
    working_message: Option<String>,
    working_hidden: bool,
    animation: Option<(Instant, Duration, Vec<String>)>,
    hidden_thinking: Option<String>,
    widgets: BTreeMap<String, Vec<String>>,
    header: Vec<String>,
    footer: Vec<String>,
    editor: String,
    editor_update: Option<String>,
    component: Option<ScriptComponent>,
}

#[derive(Clone)]
enum Kind {
    Select(Vec<String>),
    Confirm(String),
    Custom {
        events: mpsc::Sender<Option<String>>,
        lines: Arc<Mutex<Vec<String>>>,
    },
    Input {
        placeholder: String,
        prefill: String,
        multiline: bool,
    },
}

enum Answer {
    Text(String),
    Confirmed(bool),
}

static NEXT_DIALOG: AtomicU64 = AtomicU64::new(1);

struct Request {
    id: u64,
    title: String,
    kind: Kind,
    deadline: Option<Instant>,
    reply: mpsc::SyncSender<Option<Answer>>,
    expired: Arc<AtomicBool>,
}

/// Thread-safe bridge installed in the runtime.
pub(super) struct EguiExtensionUi {
    sessions: Mutex<BTreeMap<String, Arc<Self>>>,
    tx: async_channel::Sender<Request>,
    rx: async_channel::Receiver<Request>,
    current: Mutex<Option<Request>>,
    text: Mutex<String>,
    selection: Mutex<usize>,
    notices: Mutex<VecDeque<(String, NotifyKind)>>,
    ui_thread: ThreadId,
    autocomplete: Mutex<Vec<qt_runtime::qt_extensions::ui::AutocompleteProvider>>,
    presentation: Mutex<Presentation>,
    context: Arc<std::sync::OnceLock<egui::Context>>,
}

impl EguiExtensionUi {
    pub(super) fn new(ui_thread: ThreadId) -> Self {
        let (tx, rx) = async_channel::unbounded();
        Self {
            sessions: Default::default(),
            tx,
            rx,
            current: Mutex::new(None),
            text: Mutex::new(String::new()),
            selection: Mutex::new(0),
            notices: Mutex::new(VecDeque::new()),
            ui_thread,
            autocomplete: Mutex::new(Vec::new()),
            presentation: Mutex::new(Presentation::default()),
            context: Default::default(),
        }
    }

    pub(super) fn session(&self, id: &str) -> Arc<Self> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        sessions
            .entry(id.to_owned())
            .or_insert_with(|| {
                let mut ui = Self::new(self.ui_thread);
                ui.presentation = Mutex::new(
                    self.presentation
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone(),
                );
                ui.autocomplete = Mutex::new(
                    self.autocomplete
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone(),
                );
                ui.context = self.context.clone();
                Arc::new(ui)
            })
            .clone()
    }

    pub(super) fn pending(&self, id: &str) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .is_some_and(|s| s.needs_input())
    }

    fn cancel(&self) {
        self.tx.close();
        self.clear_pending();
    }

    fn clear_pending(&self) {
        self.current
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        while self.rx.try_recv().is_ok() {}
    }

    fn wake(&self) {
        if let Some(ctx) = self.context.get() {
            ctx.request_repaint();
        }
    }

    pub(super) fn chrome(&self, ui: &mut egui::Ui) {
        let state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        for (key, text) in &state.status {
            ui.weak(text).on_hover_text(format!("Extension · {key}"));
        }
    }

    fn ask(&self, title: &str, kind: Kind, timeout: Option<Duration>) -> Option<Answer> {
        if timeout == Some(Duration::ZERO) {
            return None;
        }
        // An extension callback occasionally originates from the app event
        // loop. Waiting there would prevent the very overlay that must answer.
        if std::thread::current().id() == self.ui_thread {
            self.notify(
                "Extension dialog cancelled: it was requested on the UI thread.",
                NotifyKind::Warning,
            );
            return None;
        }
        let (reply, receive) = mpsc::sync_channel(1);
        let expired = Arc::new(AtomicBool::new(false));
        let request = Request {
            id: NEXT_DIALOG.fetch_add(1, Ordering::Relaxed),
            title: title.into(),
            kind,
            deadline: timeout.and_then(|time| Instant::now().checked_add(time)),
            reply,
            expired: expired.clone(),
        };
        if self.tx.send_blocking(request).is_err() {
            return None;
        }
        self.wake();
        let answer = match timeout {
            Some(time) => receive.recv_timeout(time).ok().flatten(),
            None => receive.recv().ok().flatten(),
        };
        if answer.is_none() {
            expired.store(true, Ordering::Release);
            self.wake();
        }
        answer
    }

    pub(super) fn needs_input(&self) -> bool {
        // A hidden thread may time out without ever painting a dialog.
        let mut current = self.current.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if let Some(request) = current.as_ref() {
                if !request.expired.load(Ordering::Acquire)
                    && request.deadline.is_none_or(|d| Instant::now() < d)
                {
                    return true;
                }
                let _ = request.reply.try_send(None);
                *current = None;
            }
            let Ok(request) = self.rx.try_recv() else {
                return false;
            };
            *self.text.lock().unwrap_or_else(|p| p.into_inner()) = match &request.kind {
                Kind::Input { prefill, .. } => prefill.clone(),
                _ => String::new(),
            };
            *self.selection.lock().unwrap_or_else(|p| p.into_inner()) = 0;
            *current = Some(request);
        }
    }

    pub(super) fn overlays(&self, ctx: &egui::Context) {
        self.context.get_or_init(|| ctx.clone());
        self.needs_input();
        self.draw_notices(ctx);
        self.draw_dialog(ctx);
    }

    fn draw_notices(&self, ctx: &egui::Context) {
        let notices: Vec<_> = self
            .notices
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .drain(..)
            .collect();
        for (message, kind) in notices {
            let color = match kind {
                NotifyKind::Error => egui::Color32::RED,
                NotifyKind::Warning => egui::Color32::YELLOW,
                NotifyKind::Success => egui::Color32::GREEN,
                _ => egui::Color32::WHITE,
            };
            egui::Window::new("Extension notification")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.colored_label(color, message);
                });
        }
    }

    fn draw_dialog(&self, ctx: &egui::Context) {
        let mut answer = None;
        let mut cancel = false;
        let mut current = self.current.lock().unwrap_or_else(|p| p.into_inner());
        let Some(request) = current.as_ref() else {
            return;
        };
        let title = request.title.clone();
        let kind = request.kind.clone();
        egui::Window::new(title)
            // TextEdit undo and focus must never cross dialogs with the same title.
            .id(egui::Id::new(("extension-dialog", request.id)))
            .collapsible(false)
            .resizable(matches!(
                &kind,
                Kind::Input {
                    multiline: true,
                    ..
                }
            ))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                match &kind {
                    Kind::Custom { events, lines } => {
                        let text = lines.lock().unwrap_or_else(|p| p.into_inner()).join("\n");
                        let text = if text.is_empty() {
                            "Extension component"
                        } else {
                            &text
                        };
                        let response =
                            ui.add(egui::Button::new(egui::RichText::new(text).monospace()));
                        response.request_focus();
                        if response.has_focus() {
                            for event in ui.input(|input| input.events.clone()) {
                                let data = match event {
                                    egui::Event::Text(text) | egui::Event::Paste(text) => {
                                        Some(text)
                                    }
                                    egui::Event::Key {
                                        key,
                                        pressed: true,
                                        modifiers,
                                        ..
                                    } => match key {
                                        egui::Key::Enter => Some("\r".into()),
                                        egui::Key::Backspace => Some("\x7f".into()),
                                        egui::Key::ArrowUp => Some("\x1b[A".into()),
                                        egui::Key::ArrowDown => Some("\x1b[B".into()),
                                        egui::Key::ArrowRight => Some("\x1b[C".into()),
                                        egui::Key::ArrowLeft => Some("\x1b[D".into()),
                                        egui::Key::Home => Some("\x1b[H".into()),
                                        egui::Key::End => Some("\x1b[F".into()),
                                        egui::Key::Delete => Some("\x1b[3~".into()),
                                        egui::Key::PageUp => Some("\x1b[5~".into()),
                                        egui::Key::PageDown => Some("\x1b[6~".into()),
                                        egui::Key::Tab if modifiers.shift => Some("\x1b[Z".into()),
                                        egui::Key::Tab => Some("\t".into()),
                                        _ if modifiers.ctrl && !modifiers.alt => {
                                            let name = key.name().as_bytes();
                                            (name.len() == 1 && name[0].is_ascii_alphabetic()).then(
                                                || {
                                                    ((name[0].to_ascii_lowercase() - b'a' + 1)
                                                        as char)
                                                        .to_string()
                                                },
                                            )
                                        }
                                        _ => None,
                                    },
                                    _ => None,
                                };
                                if let Some(data) = data {
                                    let _ = events.send(Some(data));
                                }
                            }
                        }
                    }
                    Kind::Select(options) => {
                        let mut selected =
                            *self.selection.lock().unwrap_or_else(|p| p.into_inner());
                        for (index, option) in options.iter().enumerate() {
                            ui.selectable_value(&mut selected, index, option);
                        }
                        *self.selection.lock().unwrap_or_else(|p| p.into_inner()) = selected;
                        if ui.button("Choose").clicked() {
                            answer = options.get(selected).cloned().map(Answer::Text);
                        }
                    }
                    Kind::Confirm(message) => {
                        ui.label(message);
                        ui.horizontal(|ui| {
                            if ui.button("Yes").clicked() {
                                answer = Some(Answer::Confirmed(true));
                            }
                            if ui.button("No").clicked() {
                                answer = Some(Answer::Confirmed(false));
                            }
                        });
                    }
                    Kind::Input {
                        placeholder,
                        multiline,
                        ..
                    } => {
                        let mut text = self.text.lock().unwrap_or_else(|p| p.into_inner());
                        let response = if *multiline {
                            ui.add(
                                egui::TextEdit::multiline(&mut *text)
                                    .hint_text(placeholder)
                                    .desired_rows(8),
                            )
                        } else {
                            ui.add(egui::TextEdit::singleline(&mut *text).hint_text(placeholder))
                        };
                        let submit = ui.button("Submit").clicked()
                            || (!*multiline
                                && response.lost_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                        if submit {
                            answer = Some(Answer::Text(text.clone()));
                        }
                    }
                }
                if !matches!(&kind, Kind::Confirm(_)) && ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if cancel || answer.is_some() {
            let request = current.take().expect("current extension dialog");
            if let Kind::Custom { events, .. } = &request.kind {
                let _ = events.send(None);
            }
            let _ = request.reply.try_send(if cancel { None } else { answer });
        }
    }
}

impl ExtensionUi for EguiExtensionUi {
    fn for_session(&self, id: &str) -> Option<Arc<dyn ExtensionUi>> {
        Some(self.session(id))
    }

    fn release_session(&self, id: &str) {
        if let Some(session) = self
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id)
        {
            session.cancel();
        }
    }
    fn widget_lines(&self) -> Vec<String> {
        let state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        state
            .header
            .iter()
            .chain(state.widgets.values().flatten())
            .chain(&state.footer)
            .cloned()
            .collect()
    }
    fn reset(&self) {
        self.reset_with_defaults(&mut || {});
    }

    fn reset_with_defaults(&self, install: &mut dyn FnMut()) {
        self.clear_pending();
        let mut sessions = self.sessions.lock().unwrap_or_else(|p| p.into_inner());
        for session in std::mem::take(&mut *sessions).into_values() {
            session.cancel();
        }
        self.autocomplete
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self.presentation.lock().unwrap_or_else(|p| p.into_inner()) = Presentation::default();
        install();
        drop(sessions);
        self.wake();
    }

    fn set_status(&self, key: &str, text: Option<&str>) {
        let mut state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(text) = text {
            state.status.insert(key.into(), text.into());
        } else {
            state.status.remove(key);
        }
        drop(state);
        self.wake();
    }

    fn set_working_message(&self, message: Option<&str>) {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .working_message = message.map(str::to_owned);
        self.wake();
    }
    fn set_working_visible(&self, visible: bool) {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .working_hidden = !visible;
        self.wake();
    }
    fn set_working_indicator(&self, frames: Option<&[String]>, interval_ms: u64) {
        let animation = frames.map(|frames| {
            (
                Instant::now(),
                Duration::from_millis(interval_ms.clamp(16, 86_400_000)),
                frames.to_vec(),
            )
        });
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .animation = animation;
        self.wake();
    }
    fn working_line(&self) -> Option<WorkingLine> {
        let reduced = self
            .context
            .get()
            .is_some_and(|ctx| ctx.global_style().animation_time == 0.);
        let state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        if state.working_hidden {
            return None;
        }
        let mut line = WorkingLine {
            message: state
                .working_message
                .clone()
                .unwrap_or_else(|| "Working…".into()),
            frame: None,
            repaint_after: None,
        };
        if let Some((start, interval, frames)) = &state.animation {
            let elapsed = start.elapsed().as_millis();
            let step = interval.as_millis();
            line.frame = Some(match frames.len() {
                0 => String::new(),
                1 => frames[0].clone(),
                _ if reduced => frames[0].clone(),
                count => {
                    line.repaint_after =
                        Some(Duration::from_millis((step - elapsed % step) as u64));
                    frames[((elapsed / step) % count as u128) as usize].clone()
                }
            });
        }
        Some(line)
    }
    fn set_hidden_thinking_label(&self, label: Option<&str>) {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .hidden_thinking = label.map(str::to_owned);
        self.wake();
    }
    fn hidden_thinking_label(&self) -> Option<String> {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .hidden_thinking
            .clone()
    }

    fn set_widget(&self, key: &str, lines: Option<&[String]>) {
        let mut state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(lines) = lines {
            state.widgets.insert(key.into(), lines.to_vec());
        } else {
            state.widgets.remove(key);
        }
        drop(state);
        self.wake();
    }

    fn set_header(&self, lines: Option<&[String]>) {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .header = lines.unwrap_or_default().to_vec();
        self.wake();
    }

    fn set_footer(&self, lines: Option<&[String]>) {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .footer = lines.unwrap_or_default().to_vec();
        self.wake();
    }

    fn editor_text(&self) -> String {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .editor
            .clone()
    }

    fn set_editor_text(&self, text: &str) {
        let mut state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        state.editor = text.into();
        state.editor_update = Some(text.into());
        drop(state);
        self.wake();
    }

    fn paste_to_editor(&self, text: &str) {
        let mut state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        state.editor.push_str(text);
        state.editor_update = Some(state.editor.clone());
        drop(state);
        self.wake();
    }

    fn sync_editor(&self, text: &str) -> Option<String> {
        let mut state = self.presentation.lock().unwrap_or_else(|p| p.into_inner());
        let update = state.editor_update.take();
        state.editor = update.as_deref().unwrap_or(text).into();
        update
    }

    fn custom(&self, component: ScriptComponent) -> Result<serde_json::Value, String> {
        if std::thread::current().id() == self.ui_thread {
            return Err("Custom dialog cannot run on the UI thread".into());
        }
        let lines = Arc::new(Mutex::new(component.render(80, 20)?));
        let (events, receive) = mpsc::channel();
        let (reply, _unused) = mpsc::sync_channel(1);
        let expired = Arc::new(AtomicBool::new(false));
        let request = Request {
            id: NEXT_DIALOG.fetch_add(1, Ordering::Relaxed),
            title: "Extension dialog".into(),
            kind: Kind::Custom {
                events,
                lines: lines.clone(),
            },
            deadline: None,
            reply,
            expired: expired.clone(),
        };
        if self.tx.send_blocking(request).is_err() {
            return Ok(serde_json::Value::Null);
        }
        self.wake();
        let result = (|| {
            while let Ok(Some(data)) = receive.recv() {
                let response = component.input(&data)?;
                if response.done {
                    return Ok(response.value);
                }
                *lines.lock().unwrap_or_else(|p| p.into_inner()) = component.render(80, 20)?;
                self.wake();
            }
            Ok(serde_json::Value::Null)
        })();
        expired.store(true, Ordering::Release);
        self.wake();
        result
    }

    fn set_editor_component(&self, component: Option<ScriptComponent>) {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .component = component;
        self.wake();
    }

    fn editor_component(&self) -> Option<String> {
        self.editor_component_view().map(|c| c.handler)
    }

    fn editor_component_view(&self) -> Option<ScriptComponent> {
        self.presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .component
            .clone()
    }
    fn add_autocomplete_provider(
        &self,
        provider: qt_runtime::qt_extensions::ui::AutocompleteProvider,
    ) {
        if let Ok(mut providers) = self.autocomplete.lock() {
            providers.retain(|p| p.handler != provider.handler);
            providers.push(provider);
        }
    }

    fn autocomplete_providers(&self) -> Vec<qt_runtime::qt_extensions::ui::AutocompleteProvider> {
        self.autocomplete
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default()
    }
    fn select(&self, title: &str, options: &[String], timeout: Option<Duration>) -> Option<String> {
        match self.ask(title, Kind::Select(options.to_vec()), timeout) {
            Some(Answer::Text(text)) if options.contains(&text) => Some(text),
            _ => None,
        }
    }
    fn confirm(&self, title: &str, message: &str, timeout: Option<Duration>) -> bool {
        matches!(
            self.ask(title, Kind::Confirm(message.into()), timeout),
            Some(Answer::Confirmed(true))
        )
    }
    fn input(&self, title: &str, placeholder: &str, timeout: Option<Duration>) -> Option<String> {
        match self.ask(
            title,
            Kind::Input {
                placeholder: placeholder.into(),
                prefill: String::new(),
                multiline: false,
            },
            timeout,
        ) {
            Some(Answer::Text(text)) => Some(text),
            _ => None,
        }
    }
    fn editor(&self, title: &str, prefill: &str, timeout: Option<Duration>) -> Option<String> {
        match self.ask(
            title,
            Kind::Input {
                placeholder: String::new(),
                prefill: prefill.into(),
                multiline: true,
            },
            timeout,
        ) {
            Some(Answer::Text(text)) => Some(text),
            _ => None,
        }
    }
    fn notify(&self, message: &str, kind: NotifyKind) {
        self.notices
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back((message.into(), kind));
        self.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_component_runs_callbacks_on_caller_and_cancels_on_release() {
        use serde_json::json;
        let root = EguiExtensionUi::new(std::thread::current().id());
        let session = root.session("custom");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let component = ScriptComponent {
            handler: "fixture".into(),
            call: Arc::new(move |event| {
                seen.lock()
                    .unwrap()
                    .push((std::thread::current().id(), event.clone()));
                Ok(if event["type"] == "render" {
                    json!({"lines":["Ready"]})
                } else {
                    json!({"done":true,"value":"complete"})
                })
            }),
        };
        let worker_ui = session.clone();
        let worker_component = component.clone();
        let worker = std::thread::spawn(move || worker_ui.custom(worker_component));
        let start = Instant::now();
        while !session.needs_input() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        {
            let request = session.current.lock().unwrap();
            let Kind::Custom { events, lines } = &request.as_ref().unwrap().kind else {
                panic!("wrong request")
            };
            assert_eq!(*lines.lock().unwrap(), vec!["Ready"]);
            events.send(Some("\r".into())).unwrap();
        }
        assert_eq!(worker.join().unwrap().unwrap(), json!("complete"));
        assert!(
            calls
                .lock()
                .unwrap()
                .iter()
                .all(|(id, _)| *id != std::thread::current().id())
        );
        assert!(!session.needs_input());
        for reload in [false, true] {
            let session = root.session("custom");
            let worker_ui = session.clone();
            let component = component.clone();
            let worker = std::thread::spawn(move || worker_ui.custom(component));
            let start = Instant::now();
            while !session.needs_input() {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
            if reload {
                root.reset();
            } else {
                root.release_session("custom");
            }
            assert_eq!(worker.join().unwrap().unwrap(), serde_json::Value::Null);
            assert!(!session.needs_input());
        }
    }

    #[test]
    fn hidden_prompt_expires_and_reload_releases_waiters_without_crossing_drafts() {
        let root = EguiExtensionUi::new(std::thread::current().id());
        root.set_working_message(Some("First"));
        let a = root.session("a");
        let b = root.session("b");
        a.set_editor_text("private");
        assert_eq!(b.sync_editor("draft"), None);
        assert_eq!(a.sync_editor(""), Some("private".into()));
        let asking = a.clone();
        let timed = std::thread::spawn(move || {
            asking.confirm("Hidden", "", Some(Duration::from_millis(20)))
        });
        assert!(!timed.join().unwrap());
        assert!(!root.pending("a"));
        let asking = a.clone();
        let waiting = std::thread::spawn(move || asking.confirm("Still hidden", "", None));
        let started = Instant::now();
        while !root.pending("a") {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert!(!root.pending("b"));
        root.reset_with_defaults(&mut || root.set_working_message(Some("Second")));
        assert!(!waiting.join().unwrap());
        assert!(
            !std::thread::spawn(move || a.confirm("Revoked", "", Some(Duration::from_secs(1))))
                .join()
                .unwrap()
        );
        assert!(!root.pending("a"));
        assert_eq!(root.session("a").working_line().unwrap().message, "Second");
        assert_eq!(root.session("b").working_line().unwrap().message, "Second");
        assert_eq!(root.session("a").editor_text(), "");
    }
}
