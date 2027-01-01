//! Slash suggestions are computed off the desktop thread.
use qt_core::slash::CompletionItem;
mod paths;
type Inventory = Vec<std::path::PathBuf>;

#[derive(Default)]
pub(super) struct Completion {
    query: String,
    mention: Option<paths::Mention>,
    inventory: Option<std::sync::Arc<std::sync::OnceLock<Inventory>>>,
    dismissed: Option<String>,
    pending: Option<async_channel::Receiver<Vec<CompletionItem>>>,
    items: Vec<CompletionItem>,
    selected: usize,
}

impl Completion {
    pub(super) fn height(&self) -> f32 {
        if self.items.is_empty() || self.dismissed.as_ref() == Some(&self.query) {
            0.
        } else {
            (24. * self.items.len() as f32).min(144.)
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        draft: &mut String,
        conversation: &qt_core::Conversation,
        runtime: &qt_runtime::Runtime,
        focused: bool,
        composer_id: egui::Id,
    ) -> bool {
        let mention =
            if draft.contains('@') && super::input::Submission::local(conversation.engine()) {
                let caret = egui::TextEdit::load_state(ui.ctx(), composer_id)
                    .and_then(|state| state.cursor.char_range());
                caret
                    .filter(|range| range.is_empty())
                    .and_then(|range| paths::Mention::at(draft, range.primary.index.0))
            } else {
                None
            };
        let query = if mention.is_some() || draft.starts_with('/') && !draft.contains('\n') {
            draft.clone()
        } else {
            String::new()
        };
        if query != self.query || self.mention != mention {
            self.mention = mention.clone();
            if mention.is_none() {
                self.inventory = None;
            }
            self.query = query.clone();
            self.dismissed = None;
            self.items.clear();
            self.pending = None;
            self.selected = 0;
            if !query.is_empty() {
                let inventory = mention.map(|m| {
                    (
                        m,
                        self.inventory.get_or_insert_with(Default::default).clone(),
                    )
                });
                let engine = conversation.engine().clone();
                let model = conversation.model();
                let providers = runtime.autocomplete_providers();
                let (tx, rx) = async_channel::bounded(1);
                self.pending = Some(rx);
                engine.clone().spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        if let Some((mention, files)) = inventory {
                            if !super::input::Submission::local(&engine) {
                                return Vec::new();
                            }
                            let paths = files.get_or_init(|| {
                                qt_core::editor_files::EditorFiles::open(engine.cwd())
                                    .and_then(|editor| editor.find_files())
                                    .unwrap_or_default()
                            });
                            return mention.suggestions(paths);
                        }
                        let mut items = if let Some((command, args)) =
                            query[1..].split_once(char::is_whitespace)
                        {
                            qt_core::slash::argument_completions(
                                &engine,
                                model.as_ref(),
                                command,
                                args.trim_start(),
                            )
                        } else {
                            engine.slash_commands().command_completions(&query)
                        };
                        let column = query.chars().count();
                        let results = providers.iter().filter_map(|provider| {
                            provider.complete(std::slice::from_ref(&query), 0, column, false)
                        });
                        if let Some(suggestions) =
                            qt_runtime::qt_extensions::ui::merge_autocomplete(results.collect())
                            && query.ends_with(&suggestions.prefix)
                        {
                            let prefix = &query[..query.len() - suggestions.prefix.len()];
                            let command_prefix =
                                query.split_whitespace().next().unwrap_or_default();
                            let base = if query.contains(char::is_whitespace) {
                                format!("{command_prefix} ")
                            } else {
                                "/".into()
                            };
                            for item in suggestions.items {
                                let replacement = format!("{prefix}{}", item.value);
                                if let Some(value) = replacement.strip_prefix(&base)
                                    && !items.iter().any(|i| i.value == value)
                                {
                                    items.push(CompletionItem {
                                        value: value.into(),
                                        label: item.label,
                                        description: item.description,
                                    });
                                }
                            }
                        }
                        items
                    })
                    .await
                    .unwrap_or_default();
                    let _ = tx.send(result).await;
                });
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(items) => {
                    self.items = items;
                    if let Some(mention) = &self.mention
                        && self.items.iter().any(|item| mention.exact(draft, item))
                    {
                        // A fully typed mention should leave Send and Follow up in place.
                        self.items.clear();
                    }
                    self.items.truncate(50);
                    self.pending = None;
                }
                Err(async_channel::TryRecvError::Closed) => self.pending = None,
                Err(async_channel::TryRecvError::Empty) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50)),
            }
        }
        if self.items.is_empty() || self.dismissed.as_ref() == Some(draft) {
            return false;
        }
        let mut commit = false;
        let mut consumed = false;
        let mut scroll_selected = false;
        let slash = self.query.strip_prefix('/').unwrap_or_default();
        let (command, args) = slash.split_once(char::is_whitespace).unwrap_or((slash, ""));
        let exact = if let Some(mention) = &self.mention {
            self.items.iter().any(|item| mention.exact(draft, item))
        } else if command == "model"
            && (args.trim().is_empty() || args.trim().eq_ignore_ascii_case("refresh"))
        {
            true
        } else if self.query.contains(char::is_whitespace) {
            !args.is_empty() && self.items.iter().any(|item| item.value == args.trim())
        } else {
            self.items.iter().any(|item| item.value == command) || self.query == "/model"
        };
        if focused {
            ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                    self.dismissed = Some(draft.clone());
                    consumed = true;
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    self.selected = (self.selected + 1) % self.items.len();
                    scroll_selected = true;
                    consumed = true;
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    self.selected = (self.selected + self.items.len() - 1) % self.items.len();
                    scroll_selected = true;
                    consumed = true;
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                    || (!exact && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                {
                    commit = true;
                    consumed = true;
                }
            });
            if consumed {
                ui.memory_mut(|memory| memory.request_focus(composer_id));
            }
        }
        if self.dismissed.as_ref() == Some(draft) {
            return consumed;
        }
        egui::ScrollArea::vertical()
            .id_salt("slash-arguments")
            .max_height(140.)
            .show(ui, |ui| {
                for (index, item) in self.items.iter().take(50).enumerate() {
                    let response = ui.selectable_label(index == self.selected, &item.label);
                    if scroll_selected && index == self.selected {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    if let Some(description) = &item.description {
                        response.clone().on_hover_text(description);
                    }
                    if response.clicked() {
                        self.selected = index;
                        commit = true;
                    }
                }
            });
        if commit && let Some(item) = self.items.get(self.selected) {
            let caret = if let Some(mention) = &self.mention {
                let caret = mention.apply(draft, &item.value);
                self.query.clear();
                caret
            } else {
                let command = self.query[1..]
                    .split_whitespace()
                    .next()
                    .unwrap_or_default();
                *draft = if self.query.chars().any(char::is_whitespace) {
                    format!("/{command} {}", item.value)
                } else {
                    format!("/{} ", item.value)
                };
                if self.query.chars().any(char::is_whitespace) {
                    self.dismissed = Some(draft.clone());
                    self.query = draft.clone();
                } else {
                    self.query.clear();
                }
                draft.chars().count()
            };
            self.items.clear();
            ui.memory_mut(|m| m.request_focus(composer_id));
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), composer_id) {
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(caret),
                    )));
                state.store(ui.ctx(), composer_id);
            }
        }
        consumed
    }
}
