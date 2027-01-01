use super::*;
use crate::sessions::{TreeFilter, tree_rows};
use history::HistoryStep;
use qt_core::NavigateOptions;
mod chooser;

#[derive(Default)]
pub(super) struct Branches {
    filter: TreeFilter,
    query: String,
    label: String,
    summary: bool,
    instructions: String,
    selected: Option<String>,
}
pub(super) enum Dialog {
    File(chooser::Picker),
    Rename(String),
    Context {
        section: String,
        body: String,
    },
    Tree(Branches),
    Fork(Vec<(String, String)>),
    Missing {
        path: PathBuf,
        cwd: String,
        fallback: PathBuf,
    },
}
pub(super) enum Response {
    Context(String, String),
    Command(SlashOutcome),
    NamedCommand(String, anyhow::Result<SlashOutcome>),
    Prepared(qt_core::harness::hooks::InputOutcome),
    Fork(Conversation, Option<String>),
    Navigated(Option<String>),
    Message(String),
}
impl Chat {
    pub(super) fn session_control(&mut self, input: &str) -> bool {
        let (command, args) = input
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((input.trim(), ""));
        let args = args.trim();
        match command {
            "/import" | "/export" | "/name" if args.is_empty() => {
                if self.busy() || self.pending.is_some() {
                    self.notice = Some("Wait for the current action to finish.".into());
                } else if command == "/name" {
                    self.dialog =
                        Some(Dialog::Rename(self.conversation.name().unwrap_or_default()));
                } else {
                    self.dialog = Some(Dialog::File(chooser::Picker::new(
                        command == "/import",
                        self.conversation.engine().cwd().to_owned(),
                    )));
                }
                true
            }
            "/context"
                if args.is_empty()
                    || args == "all"
                    || qt_core::slash::CONTEXT_SECTIONS.contains(&args) =>
            {
                self.inspect_context(if args.is_empty() { "all" } else { args });
                true
            }
            _ => false,
        }
    }

    fn inspect_context(&mut self, section: &str) {
        let section = section.to_owned();
        self.task(move |c| {
            let body = qt_core::slash::context_lines(&c, &section).join("\n");
            Ok(Response::Context(section, body))
        });
    }

    pub(super) fn session_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Tools", |ui| {
            if ui
                .add_enabled(
                    self.external_editor_available(),
                    egui::Button::new("External editor…").shortcut_text("Ctrl+G"),
                )
                .clicked()
            {
                self.start_external_editor();
                ui.close();
            }
            if ui.button("Tool settings").clicked() {
                self.requested = Some(Pane::Settings);
                ui.close();
            }
            ui.separator();
            for (label, command) in [
                ("Import session…", "/import"),
                ("Export session…", "/export"),
                ("Rename session…", "/name"),
                ("Inspect context…", "/context"),
            ] {
                if ui.button(label).clicked() {
                    self.session_control(command);
                    ui.close();
                }
            }
        });
    }

    pub(super) fn task(
        &mut self,
        f: impl FnOnce(Arc<Conversation>) -> anyhow::Result<Response> + Send + 'static,
    ) {
        if self.pending.is_some() {
            self.notice = Some("Please wait for the current action to finish.".into());
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx.into());
        let c = self.conversation.clone();
        std::thread::spawn(move || {
            let _ = tx.send_blocking(f(c));
        });
    }
    pub(super) fn poll_action(&mut self, wake: &std::task::Waker) {
        let Some(rx) = &mut self.pending else { return };
        let result = match rx.poll(wake) {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Action stopped")),
        };
        self.pending = None;
        match result {
            Ok(Response::Context(section, body)) => {
                self.dialog = Some(Dialog::Context { section, body })
            }
            Ok(Response::Prepared(value)) => self.finish_input(Ok(value)),
            Err(error) if self.preparing.is_some() => self.finish_input(Err(error)),
            Ok(Response::Command(outcome)) => self.dispatched("Command", outcome),
            Ok(Response::NamedCommand(title, outcome)) => match outcome {
                Ok(outcome) => self.dispatched(&title, outcome),
                Err(error) => self.commands.record(&title, format!("{error:#}")),
            },
            Ok(Response::Message(msg)) => self.notice = Some(msg),
            Ok(Response::Fork(c, text)) => {
                self.seed = text;
                self.switch = Some((c, "Forked to new session.".into()));
            }
            Ok(Response::Navigated(text)) => {
                self.pages = Default::default();
                if self.draft.is_empty() {
                    self.draft = text.unwrap_or_default();
                }
                self.notice = Some("Moved to selected branch.".into());
            }
            Err(error) => self.notice = Some(format!("{error:#}")),
        }
    }
    pub(super) fn dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut open = true;
        let mut done = false;
        egui::Window::new("Session")
            .id(egui::Id::new(("branches", self.conversation.session_id())))
            .default_width(550.)
            .open(&mut open)
            .show(ctx, |ui| match &mut dialog {
                Dialog::File(picker) => {
                    if let Some(path) = picker.ui(ui) {
                        let import = picker.import;
                        self.task(move |c| {
                            if import {
                                if let Some(issue) = c.engine().session_cwd_issue(&path) {
                                    return Ok(Response::Command(SlashOutcome::Action(
                                        SlashAction::ImportMissingCwd {
                                            path,
                                            session_cwd: issue.session_cwd,
                                            fallback_cwd: issue.fallback_cwd,
                                        },
                                    )));
                                }
                                Ok(Response::Command(SlashOutcome::SwitchConversation {
                                    conversation: c.engine().import_session(&path, None)?,
                                    message: "Session imported.".into(),
                                }))
                            } else {
                                anyhow::ensure!(
                                    c.is_persisted(),
                                    "Cannot export an in-memory session"
                                );
                                let parent = path
                                    .parent()
                                    .ok_or_else(|| anyhow::anyhow!("Choose an export folder"))?;
                                let temp =
                                    tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
                                match path.extension().and_then(|s| s.to_str()) {
                                    Some("html") => {
                                        c.export_html(Some(&temp))?;
                                    }
                                    Some("jsonl") => c.export_jsonl(&temp)?,
                                    _ => anyhow::bail!("Choose an .html or .jsonl file"),
                                }
                                temp.persist_noclobber(&path).map_err(|e| {
                                    anyhow::anyhow!("Could not create {}: {e}", path.display())
                                })?;
                                Ok(Response::Message(format!("Exported {}", path.display())))
                            }
                        });
                        done = true;
                    }
                }
                Dialog::Rename(name) => {
                    ui.label("Thread name");
                    ui.text_edit_singleline(name);
                    if ui.button("Save name").clicked() {
                        let name = name.clone();
                        self.task(move |c| {
                            c.set_name(&name)?;
                            Ok(Response::Message("Thread renamed.".into()))
                        });
                        done = true;
                    }
                }
                Dialog::Context { section, body } => {
                    ui.horizontal_wrapped(|ui| {
                        for &item in
                            std::iter::once(&"all").chain(qt_core::slash::CONTEXT_SECTIONS.iter())
                        {
                            if ui.selectable_label(section == item, item).clicked()
                                && section != item
                            {
                                self.inspect_context(item);
                                done = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Refresh").clicked() {
                            self.inspect_context(section);
                            done = true;
                        }
                        if ui.button("Copy").clicked() {
                            ctx.copy_text(body.clone());
                        }
                    });
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.monospace(body.as_str());
                    });
                }
                Dialog::Missing {
                    path,
                    cwd,
                    fallback,
                } => {
                    ui.label(format!("The original folder {cwd} is unavailable."));
                    if ui
                        .button(format!("Import into {}", fallback.display()))
                        .clicked()
                    {
                        let (path, fallback) = (path.clone(), fallback.clone());
                        self.task(move |c| {
                            Ok(Response::Command(SlashOutcome::SwitchConversation {
                                conversation: c.engine().import_session(&path, Some(&fallback))?,
                                message: "Session imported.".into(),
                            }))
                        });
                        done = true;
                    }
                }
                Dialog::Fork(messages) => {
                    ui.heading("Fork from a message");
                    egui::ScrollArea::vertical()
                        .max_height(390.)
                        .show(ui, |ui| {
                            for (id, text) in messages.iter() {
                                if ui
                                    .button(crate::sessions::first_line_truncated(text, 84))
                                    .on_hover_text(text)
                                    .clicked()
                                {
                                    let id = id.clone();
                                    self.task(move |c| {
                                        let fork = c.fork(&id, false)?;
                                        Ok(Response::Fork(fork.conversation, fork.selected_text))
                                    });
                                    done = true;
                                }
                            }
                        });
                }
                Dialog::Tree(b) => {
                    ui.horizontal_wrapped(|ui| {
                        for mode in TreeFilter::ALL {
                            ui.selectable_value(&mut b.filter, mode, mode.label());
                        }
                    });
                    ui.add(egui::TextEdit::singleline(&mut b.query).hint_text("Search branches"));
                    let rows = tree_rows(
                        &self.conversation.tree(),
                        self.conversation.leaf_id().as_deref(),
                        b.filter,
                        &b.query,
                    );
                    egui::ScrollArea::vertical()
                        .max_height(310.)
                        .show(ui, |ui| {
                            for row in rows {
                                ui.horizontal(|ui| {
                                    ui.add_space((row.depth.min(12) * 12) as f32);
                                    let title = format!(
                                        "{} {} {}",
                                        if row.is_leaf {
                                            "●"
                                        } else if row.on_active_path {
                                            "•"
                                        } else {
                                            " "
                                        },
                                        row.summary,
                                        row.label.as_deref().unwrap_or_default()
                                    );
                                    if ui
                                        .selectable_label(
                                            b.selected.as_ref() == Some(&row.id),
                                            title,
                                        )
                                        .clicked()
                                    {
                                        b.selected = Some(row.id);
                                        b.label = row.label.unwrap_or_default();
                                    }
                                });
                            }
                        });
                    if let Some(id) = b.selected.clone() {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut b.label).hint_text("Label"));
                            if ui.button("Save label").clicked() {
                                let (id, label) = (id.clone(), b.label.trim().to_owned());
                                self.task(move |c| {
                                    c.set_label(
                                        &id,
                                        (!label.is_empty()).then_some(label.as_str()),
                                    )?;
                                    Ok(Response::Message("Label saved.".into()))
                                });
                                done = true;
                            }
                        });
                        ui.checkbox(&mut b.summary, "Summarize the branch being left");
                        if b.summary {
                            ui.add(
                                egui::TextEdit::multiline(&mut b.instructions)
                                    .hint_text("Optional summary instructions"),
                            );
                        }
                        if ui.button("Navigate").clicked() {
                            let opts = NavigateOptions {
                                summarize: b.summary,
                                custom_instructions: (b.summary
                                    && !b.instructions.trim().is_empty())
                                .then(|| b.instructions.clone()),
                                ..Default::default()
                            };
                            let (tx, rx) = async_channel::bounded(1);
                            let task = self.conversation.navigate_tree(&id, opts);
                            self.pending = Some(rx.into());
                            self.conversation.engine().spawn(async move {
                                let result =
                                    task.await.map_err(anyhow::Error::from).and_then(|r| r).map(
                                        |nav| {
                                            if nav.cancelled {
                                                Response::Message("Navigation cancelled.".into())
                                            } else {
                                                Response::Navigated(nav.editor_text)
                                            }
                                        },
                                    );
                                let _ = tx.send(result).await;
                            });
                            done = true;
                        }
                    }
                }
            });
        if open && !done {
            self.dialog = Some(dialog);
        }
    }
    pub(super) fn composer_history(&mut self, ui: &mut egui::Ui, id: egui::Id) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let offset = state
            .cursor
            .char_range()
            .map(|r| r.primary.index.0)
            .unwrap_or(0);
        let byte = self
            .draft
            .char_indices()
            .nth(offset)
            .map_or(self.draft.len(), |(n, _)| n);
        let (first, last) = history::cursor_lines(&self.draft, byte);
        for key in [egui::Key::ArrowUp, egui::Key::ArrowDown] {
            if ui.input(|i| i.modifiers.is_none() && i.key_pressed(key)) {
                let step = if key == egui::Key::ArrowUp {
                    self.history.up(&self.draft, first)
                } else {
                    self.history.down(last)
                };
                if let HistoryStep::Show(text) = step {
                    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
                    self.draft = text;
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(
                            egui::text::CCursor::new(self.draft.chars().count()),
                        )));
                    state.store(ui.ctx(), id);
                    break;
                }
            }
        }
    }
}
impl Branches {
    pub(super) fn new(hint: Option<String>) -> Self {
        Self {
            query: hint.unwrap_or_default(),
            ..Default::default()
        }
    }
}
