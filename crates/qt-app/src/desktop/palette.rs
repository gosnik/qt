//! Keyboard-first navigation over the same project, file and layout handles
//! used by the workspace. Search never opens a file or starts a runtime.
use super::*;

#[derive(Default)]
pub(super) struct Palette {
    open: bool,
    scope: Option<ProjectSearch>,
    pub(super) excluded_file: Option<PathBuf>,
    query: String,
    selected: usize,
    origin: Option<egui::Id>,
    focus_search: bool,
    deferred: Vec<egui::Event>,
    commands: Vec<qt_core::slash::SlashCommand>,
    command_rx: Option<async_channel::Receiver<Vec<qt_core::slash::SlashCommand>>>,
    command_thread: Option<(PathBuf, String)>,
}

#[derive(Clone, Copy, PartialEq)]
enum ProjectSearch {
    Files,
    Symbols,
}

impl Palette {
    pub(super) fn project_search(&mut self, symbols: bool) {
        self.scope = Some(if symbols {
            ProjectSearch::Symbols
        } else {
            ProjectSearch::Files
        });
    }
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    // Finish edits preceding the shortcut in their original field. Keep
    // the suffix for the palette, even before its window has been painted.
    pub(super) fn take_shortcut(
        ctx: &egui::Context,
        workspace: bool,
    ) -> Option<(Key, Vec<egui::Event>)> {
        ctx.input_mut(|i| {
            let (index, key) = i.events.iter().enumerate().find_map(|(index, event)| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return None;
                };
                let binding = match key {
                    Key::K => Modifiers::COMMAND,
                    Key::P if workspace => Modifiers::COMMAND,
                    Key::O if workspace => Modifiers::COMMAND | Modifiers::SHIFT,
                    _ => return None,
                };
                modifiers
                    .matches_logically(binding)
                    .then_some((index, *key))
            })?;
            let after = i.events.split_off(index + 1);
            i.events.pop();
            Some((key, after))
        })
    }

    pub(super) fn defer_search(&mut self, events: Vec<egui::Event>) {
        self.deferred = events;
    }

    fn search_id(&mut self, ui: &egui::Ui) -> egui::Id {
        let id = ui.make_persistent_id("palette-search");
        if self.focus_search {
            ui.memory_mut(|m| m.request_focus(id));
        }
        id
    }

    // A single frame can span both sides of a focus change. Let the
    // search field see only input through the dismissing key or click.
    fn split_input(&mut self, ctx: &egui::Context) {
        ctx.input_mut(|i| {
            if !self.deferred.is_empty() {
                self.deferred.append(&mut i.events);
                i.events = std::mem::take(&mut self.deferred);
            }
            if let Some(index) = i.events.iter().position(|event| match event {
                egui::Event::Key {
                    key: Key::Enter | Key::Escape,
                    pressed: true,
                    modifiers,
                    ..
                } => modifiers.matches_logically(Modifiers::NONE),
                egui::Event::Key {
                    key: Key::K,
                    pressed: true,
                    modifiers,
                    ..
                } => modifiers.matches_logically(Modifiers::COMMAND),
                egui::Event::PointerButton {
                    pressed: false,
                    button: egui::PointerButton::Primary,
                    ..
                } => true,
                _ => false,
            }) {
                self.deferred = i.events.split_off(index + 1);
            }
        });
        if !self.deferred.is_empty() {
            ctx.request_repaint();
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        self.open = false;
        // TextEdit reads events without removing them. The palette paints before
        // the workspace, so restoring focus in this frame can replay the tail
        // of a search (or a paste) into the selected draft or chat composer.
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                !matches!(
                    event,
                    egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::Ime(_)
                        | egui::Event::Key { pressed: true, .. }
                )
            });
            input.events.append(&mut self.deferred);
        });
        if let Some(id) = self.origin.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }
}

#[derive(Clone)]
enum Command {
    Project(PathBuf),
    File(PathBuf),
    Scene(PathBuf),
    Symbol(PathBuf, usize, String),
    Activity(usize),
    Preset(Preset),
    ToggleFocus,
    Separate(Pane),
    Redock,
    Twine,
    StoryMemory,
    Outline,
    Combined,
    Theme,
    Draft,
    Editor,
    Portfolio,
    Back,
    Forward,
    Folder,
    Companion(usize),
    PrepareSlash(PathBuf, String, String),
}

struct Entry {
    group: &'static str,
    title: String,
    command: Command,
    unavailable: Option<&'static str>,
}

impl Desktop {
    pub(super) fn toggle_palette(&mut self, ctx: &egui::Context) {
        if self.palette.is_open() {
            self.palette.close(ctx);
        } else {
            let w = &self.work[self.current];
            let thread = &w.threads[w.selected];
            let engine = thread.chat.conversation().engine().clone();
            let (tx, rx) = async_channel::bounded(1);
            engine.clone().spawn(async move {
                let commands =
                    tokio::task::spawn_blocking(move || engine.slash_commands().commands)
                        .await
                        .unwrap_or_default();
                let _ = tx.send(commands).await;
            });
            self.palette = Palette {
                open: true,
                origin: ctx.memory(|m| m.focused()),
                focus_search: true,
                command_rx: Some(rx),
                command_thread: Some((w.root.clone(), thread.id.clone())),
                ..Default::default()
            };
            ctx.request_repaint();
        }
    }

    fn palette_entries(&self, query: &str) -> Vec<Entry> {
        let w = &self.work[self.current];
        let mut entries = Vec::new();
        let mut add = |group, title: String, command, unavailable| {
            entries.push(Entry {
                group,
                title,
                command,
                unavailable,
            });
        };
        if let Some(scope) = self.palette.scope {
            let service = w.runtime.index_service();
            let local = !w.runtime.engine().is_ssh_project()
                && service.project_root() == w.runtime.engine().cwd();
            match scope {
                ProjectSearch::Files => {
                    let mut paths = std::collections::BTreeSet::new();
                    paths.extend(w.files.atlas_paths().iter().cloned());
                    if local {
                        paths.extend(service.project_scan().files.iter().map(|f| f.path.clone()));
                    }
                    // The index can still contain a file that failed to reopen.
                    if let Some(excluded) = &self.palette.excluded_file {
                        paths.remove(excluded);
                    }
                    for path in paths {
                        add(
                            "Document",
                            path.display().to_string(),
                            Command::File(path),
                            None,
                        );
                    }
                }
                ProjectSearch::Symbols if local => {
                    let index = service.code_index();
                    let stamps = service.fingerprints();
                    let items = index
                        .classes
                        .iter()
                        .map(|c| (&c.name, &c.qualified_name, &c.file, c.line))
                        .chain(
                            index
                                .functions
                                .iter()
                                .map(|f| (&f.name, &f.qualified_name, &f.file, f.line)),
                        );
                    for (name, qualified, path, line) in items {
                        let key = path.to_string_lossy().replace('\\', "/");
                        let Some(stamp) = stamps.get(&key).filter(|s| s.starts_with("fnv1a64:"))
                        else {
                            continue;
                        };
                        let label = if qualified.is_empty() {
                            name
                        } else {
                            qualified
                        };
                        add(
                            "Symbol",
                            format!("{label} · {}:{line}", path.display()),
                            Command::Symbol(path.clone(), line, stamp.clone()),
                            None,
                        );
                    }
                }
                ProjectSearch::Symbols => {}
            }
        } else {
            for project in &self.projects.rows {
                add(
                    "Project",
                    format!("{} · {}", project.name, project.path.display()),
                    Command::Project(project.path.clone()),
                    None,
                );
            }
            let mut scenes = std::collections::HashSet::new();
            if !w.runtime.engine().is_ssh_project() {
                for scene in w.files.searchable_scenes() {
                    let path = scene.path();
                    scenes.insert(path.clone());
                    let chapter = scene.chapter.trim();
                    let title = if chapter.is_empty() {
                        format!("{} · {}", scene.title, scene.id)
                    } else {
                        format!("{} · {chapter} · {}", scene.title, scene.id)
                    };
                    add("Scene", title, Command::Scene(path), None);
                }
            }
            for path in w.files.atlas_paths() {
                if scenes.contains(path) {
                    continue;
                }
                add(
                    "Document",
                    path.display().to_string(),
                    Command::File(path.clone()),
                    None,
                );
            }
            for (index, item) in w.activities.items.iter().enumerate() {
                add(
                    "Activity",
                    item.title.clone(),
                    Command::Activity(index),
                    None,
                );
            }
            add(
                "Writing",
                if w.files.twine_tab().is_some() {
                    "Twine · Passage map"
                } else {
                    "Twine · Add writing tools…"
                }
                .into(),
                Command::Twine,
                w.runtime
                    .engine()
                    .is_ssh_project()
                    .then_some("Twine requires a local project"),
            );
            if !w.runtime.engine().is_ssh_project() {
                use qt_runtime::qt_extensions::workbench::script::SurfaceKind;
                for (kind, command) in [
                    (SurfaceKind::StoryMemory, Command::StoryMemory),
                    (SurfaceKind::Outline, Command::Outline),
                ] {
                    if let Some(view) = w
                        .workbench
                        .registration
                        .surfaces
                        .iter()
                        .find(|s| s.kind == kind)
                    {
                        add("Writing", view.title.clone(), command, None);
                    }
                }
            }
            if matches!(self.history.current(), Page::Thread(..)) {
                if let Some(pane) = self.detached.pane() {
                    add(
                        "Layout",
                        format!("Dock {} back", pane.title()),
                        Command::Redock,
                        None,
                    );
                } else {
                    for pane in detached::Detached::PANELS {
                        if w.layouts.current_contains(&pane) {
                            add(
                                "Layout",
                                format!("Open {} in separate window", pane.title()),
                                Command::Separate(pane),
                                None,
                            );
                        }
                    }
                }
            }
            for preset in Preset::ALL {
                add(
                    "Layout",
                    preset.label().to_owned(),
                    Command::Preset(preset),
                    None,
                );
            }
            add(
                "Layout",
                "Toggle Focus layout".to_owned(),
                Command::ToggleFocus,
                None,
            );
            add(
                "Layout",
                "Combined".to_owned(),
                Command::Combined,
                w.runtime
                    .engine()
                    .is_ssh_project()
                    .then_some("Combined requires a local project"),
            );
            add(
                "Appearance",
                if self
                    .themes
                    .theme
                    .as_ref()
                    .map(themes::is_light)
                    .unwrap_or(w.layouts.light)
                {
                    "Switch to dark theme"
                } else {
                    "Switch to light theme"
                }
                .into(),
                Command::Theme,
                self.themes
                    .project_override
                    .then_some("Theme set by project settings"),
            );
            add("Command", "New draft".into(), Command::Draft, None);
            add("Command", "Focus editor".into(), Command::Editor, None);
            for (index, title) in [
                (0, "Companion · Context"),
                (1, "Companion · Chat (focus composer)"),
                (2, "Companion · Review"),
            ] {
                add("Panel", title.into(), Command::Companion(index), None);
            }
            let thread = &w.threads[w.selected];
            if self
                .palette
                .command_thread
                .as_ref()
                .is_some_and(|(root, id)| root == &w.root && id == &thread.id)
            {
                for command in &self.palette.commands {
                    let group = match command.source {
                        qt_core::slash::SlashCommandSource::Builtin => "Slash command",
                        qt_core::slash::SlashCommandSource::Extension => "Extension command",
                        qt_core::slash::SlashCommandSource::Prompt => "Prompt template",
                        qt_core::slash::SlashCommandSource::Skill => "Skill command",
                    };
                    let title = if command.description.is_empty() {
                        format!("Prepare /{} in Chat", command.name)
                    } else {
                        format!(
                            "Prepare /{} in Chat · {}",
                            command.name, command.description
                        )
                    };
                    add(
                        group,
                        title,
                        Command::PrepareSlash(
                            w.root.clone(),
                            thread.id.clone(),
                            command.name.clone(),
                        ),
                        (!thread.chat.can_prepare_command())
                            .then_some("Chat already has an unsent draft or attachment"),
                    );
                }
            }
            add("Navigation", "Portfolio".into(), Command::Portfolio, None);
            add(
                "Navigation",
                "Back".into(),
                Command::Back,
                (!self.history.can_back()).then_some("No previous location"),
            );
            add(
                "Navigation",
                "Forward".into(),
                Command::Forward,
                (!self.history.can_forward()).then_some("No next location"),
            );
            add("Command", "Open folder…".into(), Command::Folder, None);
        }
        let query = query.trim().to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        let mut ranked: Vec<_> = entries
            .into_iter()
            .filter_map(|entry| {
                let title = entry.title.to_lowercase();
                let mut searchable = format!("{} {}", entry.group.to_lowercase(), title);
                match &entry.command {
                    Command::Twine => searchable.push_str(
                        " branching story nodes editor passage map sugarcube harlowe twee",
                    ),
                    Command::Scene(path) => {
                        searchable.push_str(" document ");
                        searchable.push_str(&path.to_string_lossy().to_lowercase());
                    }
                    _ => {}
                }
                if !words.iter().all(|word| searchable.contains(word)) {
                    return None;
                }
                let rank = if query.is_empty() || title == query {
                    0
                } else if title.starts_with(&query) {
                    1
                } else {
                    2
                };
                Some((rank, entry))
            })
            .collect();
        ranked.sort_by_key(|(rank, entry)| {
            let group = match entry.group {
                "Command" | "Navigation" => 0,
                "Layout" | "Appearance" => 1,
                "Project" => 2,
                _ => 3,
            };
            (*rank, group)
        });
        ranked.truncate(200);
        ranked.into_iter().map(|(_, entry)| entry).collect()
    }

    fn run_palette_command(&mut self, command: Command, action: &mut Option<Action>) {
        match command {
            Command::Project(path) => *action = Some(Action::Open(path)),
            Command::Symbol(path, line, stamp) => {
                let w = &mut self.work[self.current];
                w.files.open_index_line(path, line, stamp);
                w.layouts.show(Pane::Editor);
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::File(path) | Command::Scene(path) => {
                let w = &mut self.work[self.current];
                w.files.revisit(&path);
                w.files.request_focus(true);
                w.layouts.show(Pane::Editor);
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Activity(index) => {
                let w = &mut self.work[self.current];
                w.activities.choose(index);
                w.layouts.show(Pane::Explorer);
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Preset(preset) => {
                let w = &mut self.work[self.current];
                w.layouts.select_preset(preset);
                w.schedule_layout();
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Separate(pane) => {
                let w = &self.work[self.current];
                if w.layouts.current_contains(&pane) {
                    self.detached.owner(w);
                    self.detached.open(pane);
                }
            }
            Command::Redock => self.reattach(),
            Command::ToggleFocus => {
                let w = &mut self.work[self.current];
                w.layouts.toggle_focus();
                w.schedule_layout();
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Outline => {
                let w = &mut self.work[self.current];
                if !w.runtime.engine().is_ssh_project() {
                    w.files.open_outline();
                    w.layouts.show_outline(&w.workbench.registration.surfaces);
                    w.schedule_layout();
                    *action = Some(Action::Open(w.root.clone()));
                }
            }
            Command::StoryMemory => {
                let w = &mut self.work[self.current];
                if !w.runtime.engine().is_ssh_project() {
                    w.files.check_story_context();
                    w.layouts
                        .show_story_memory(&w.workbench.registration.surfaces);
                    w.schedule_layout();
                    *action = Some(Action::Open(w.root.clone()));
                }
            }
            Command::Twine => {
                let w = &mut self.work[self.current];
                if w.files.twine_tab().is_some() {
                    w.files.request_twine = true;
                } else {
                    w.files.manage_packages = true;
                }
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Combined => {
                let w = &mut self.work[self.current];
                w.layouts.combine(&w.workbench.registration);
                w.schedule_layout();
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Theme => {
                let w = &mut self.work[self.current];
                let engine = w.runtime.engine();
                if engine.project_settings_layer().contains_key("theme") {
                    return;
                }
                w.layouts.light = !self
                    .themes
                    .theme
                    .as_ref()
                    .map(themes::is_light)
                    .unwrap_or(w.layouts.light);
                if engine.settings().raw().contains_key("theme")
                    && let Some(tx) = &self.writer
                {
                    let _ = tx.send(Write::Theme(engine.clone(), None));
                }
                w.schedule_layout();
            }
            Command::Draft => {
                let w = &mut self.work[self.current];
                w.files.create_draft();
                w.layouts.show(Pane::Editor);
                w.files.request_focus(true);
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Editor => {
                let w = &mut self.work[self.current];
                w.layouts.show(Pane::Editor);
                w.files.request_focus(true);
                *action = Some(Action::Open(w.root.clone()));
            }
            Command::Portfolio => *action = Some(Action::Visit(Page::Portfolio)),
            Command::Back => *action = Some(Action::Back),
            Command::Forward => *action = Some(Action::Forward),
            Command::Folder => self.folder = Some(String::new()),
            Command::Companion(index) => {
                let w = &mut self.work[self.current];
                w.activities.companion = index;
                w.layouts.show(Pane::Assistant);
                if index == 1 {
                    w.threads[w.selected].chat.focus_composer();
                }
            }
            Command::PrepareSlash(root, id, name) => {
                let w = &mut self.work[self.current];
                if w.root != root {
                    return;
                }
                let thread = &mut w.threads[w.selected];
                if thread.id == id && thread.chat.prepare_command(&name) {
                    w.activities.companion = 1;
                    w.layouts.show(Pane::Assistant);
                }
            }
        }
    }

    pub(super) fn palette_ui(&mut self, ctx: &egui::Context, action: &mut Option<Action>) {
        if !self.palette.is_open() {
            return;
        }
        if let Some(rx) = &self.palette.command_rx {
            match rx.try_recv() {
                Ok(commands) => {
                    self.palette.commands = commands;
                    self.palette.command_rx = None;
                }
                Err(async_channel::TryRecvError::Closed) => self.palette.command_rx = None,
                Err(async_channel::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
            }
        }
        self.palette.split_input(ctx);
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            self.palette.close(ctx);
            return;
        }
        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if escape {
            self.palette.close(ctx);
            return;
        }
        let mut open = true;
        let mut execute = None;
        egui::Window::new(match self.palette.scope {
            Some(ProjectSearch::Files) => "Open project file",
            Some(ProjectSearch::Symbols) => "Go to project symbol",
            None => "Search or command",
        })
        .id(egui::Id::new("workspace-command-palette"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0., 76.))
        .default_width(520.)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            let id = self.palette.search_id(ui);
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.palette.query)
                    .id(id)
                    .hint_text(match self.palette.scope {
                        Some(ProjectSearch::Files) => "File name or path",
                        Some(ProjectSearch::Symbols) => "Symbol name or path",
                        None => "Search projects, documents, commands or panels",
                    })
                    .desired_width(f32::INFINITY),
            );
            if self.palette.focus_search {
                if field.has_focus() {
                    self.palette.focus_search = false;
                } else {
                    field.request_focus();
                }
            }
            if field.changed() {
                self.palette.selected = 0;
            }
            let entries = self.palette_entries(&self.palette.query);
            let len = entries.len();
            if len == 0 {
                self.palette.selected = 0;
            } else {
                self.palette.selected = self.palette.selected.min(len - 1);
                if up {
                    self.palette.selected = (self.palette.selected + len - 1) % len;
                }
                if down {
                    self.palette.selected = (self.palette.selected + 1) % len;
                }
                if enter && entries[self.palette.selected].unavailable.is_none() {
                    execute = Some(entries[self.palette.selected].command.clone());
                }
            }
            ui.weak("↑ ↓ Select   ·   Enter Open   ·   Esc Close");
            ui.separator();
            if len == 0 {
                ui.weak(match self.palette.scope {
                    Some(ProjectSearch::Files) => "No matching files.",
                    Some(ProjectSearch::Symbols)
                        if self.work[self.current].runtime.engine().is_ssh_project() =>
                    {
                        "Project symbols are unavailable over SSH."
                    }
                    Some(ProjectSearch::Symbols) => {
                        "No matching indexed symbols. Check Index for scan status."
                    }
                    None => "No matching projects, documents or commands.",
                });
            }
            egui::ScrollArea::vertical()
                .max_height(360.)
                .show(ui, |ui| {
                    for (i, entry) in entries.iter().enumerate() {
                        let selected = self.palette.selected == i;
                        let title = match entry.unavailable {
                            Some(reason) => {
                                format!("{}  ·  {}  ({reason})", entry.group, entry.title)
                            }
                            None => format!("{}  ·  {}", entry.group, entry.title),
                        };
                        let response = ui.add_enabled(
                            entry.unavailable.is_none(),
                            egui::Button::new(title).selected(selected).frame(false),
                        );
                        if selected && (up || down) {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        let response = if let Some(reason) = entry.unavailable {
                            response.on_disabled_hover_text(reason)
                        } else {
                            response
                        };
                        if response.clicked() {
                            execute = Some(entry.command.clone());
                        }
                    }
                });
        });
        if let Some(command) = execute {
            self.palette.close(ctx);
            self.run_palette_command(command, action);
        } else if !open {
            self.palette.close(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_search_does_not_replay_the_last_character_into_the_document() {
        for open in [Key::K, Key::P, Key::O] {
            check_input(open, Key::Enter);
            check_input(open, Key::Escape);
            check_input(open, Key::K);
        }
    }

    fn check_input(open: Key, key: Key) {
        let ctx = egui::Context::default();
        let editor = egui::Id::new("manuscript");
        let modifiers = if key == Key::K {
            Modifiers::COMMAND
        } else {
            Modifiers::NONE
        };
        let mut draft = "x".to_owned();
        let mut palette = Palette {
            open: true,
            origin: Some(editor),
            focus_search: true,
            ..Default::default()
        };
        ctx.run_ui(Default::default(), |ui| {
            ui.add(egui::TextEdit::multiline(&mut draft).id(editor))
                .request_focus();
        })
        .textures_delta
        .clear();
        ctx.run_ui(
            egui::RawInput {
                events: vec![
                    egui::Event::Text("a".into()),
                    egui::Event::Key {
                        key: open,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: if open == Key::O {
                            Modifiers::COMMAND | Modifiers::SHIFT
                        } else {
                            Modifiers::COMMAND
                        },
                    },
                    egui::Event::Paste("secon".into()),
                ],
                ..Default::default()
            },
            |ui| {
                let (shortcut, after) = Palette::take_shortcut(&ctx, true).unwrap();
                assert_eq!(shortcut, open);
                palette.defer_search(after);
                ui.add(egui::TextEdit::multiline(&mut draft).id(editor));
            },
        )
        .textures_delta
        .clear();
        ctx.run_ui(Default::default(), |ui| {
            palette.split_input(&ctx);
            let id = palette.search_id(ui);
            ui.add(egui::TextEdit::singleline(&mut palette.query).id(id));
            ui.add(egui::TextEdit::multiline(&mut draft).id(editor));
            assert_eq!(palette.query, "secon");
            assert_eq!(draft, "xa");
            palette.focus_search = false;
        })
        .textures_delta
        .clear();
        ctx.run_ui(
            egui::RawInput {
                events: vec![
                    egui::Event::Text("d".into()),
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    },
                    egui::Event::Text("y".into()),
                    egui::Event::Paste("z".into()),
                ],
                ..Default::default()
            },
            |ui| {
                palette.split_input(&ctx);
                let enter = ui.input_mut(|i| i.consume_key(modifiers, key));
                let search = palette.search_id(ui);
                ui.add(egui::TextEdit::singleline(&mut palette.query).id(search));
                if enter {
                    palette.close(&ctx);
                }
                ui.add(egui::TextEdit::multiline(&mut draft).id(editor));
            },
        )
        .textures_delta
        .clear();
        if key == Key::Enter {
            assert_eq!(palette.query, "second");
        }
        assert!(!palette.open);
        assert_eq!(draft, "xayz");
    }
}
