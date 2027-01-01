//! Presentation only. Calls and results come from the active branch. Live
//! progress is ephemeral and never authorizes an operation.
use egui::{Color32, RichText, Ui};
use qt_core::{
    AgentEvent,
    message::{AgentMessage, ContentBlock, Message, StopReason, ToolResultMessage, UserContent},
};
use std::collections::{HashMap, HashSet};
use std::time::Instant;
mod compaction;
mod custom;
mod media;
#[cfg(test)]
mod repaint;
mod reply;
pub(super) use media::take_attachment;

pub(super) use qt_core::engine::REASONING_LIMIT_WARNING;

#[derive(Default)]
pub(super) struct Transcript {
    cwd: std::path::PathBuf,
    pub(super) local: bool,
    pub(super) open: Option<(std::path::PathBuf, usize)>,
    progress: HashMap<String, String>,
    live_tools: HashMap<String, (String, String)>,
    live_status: Option<String>,
    live_since: Option<Instant>,
    hide_thinking: bool,
    pub(super) hidden_label: Option<String>,
    policy: compaction::Policy,
    custom: custom::Renderers,
    explicit: HashMap<String, HashMap<usize, bool>>,
    streaming: HashMap<usize, bool>,
    newest_thinking: Option<(usize, usize)>,
    replies: HashMap<(usize, usize), reply::Reply>,
    pending_reviews: HashSet<String>,
}

#[derive(Default)]
pub(super) struct History {
    page: qt_core::engine::TranscriptPage,
    leaf: Option<String>,
    // Cursor and rendered row count in the pages after it, plus whether
    // a newer page already contains a thinking block.
    cursors: Vec<(String, usize, bool)>,
    reading: bool,
    arrived: usize,
    arrived_thinking: bool,
    reload: bool,
    pub(super) generation: u64,
}

impl History {
    pub(super) fn presents_reasoning_limit(&self, conversation: &qt_core::Conversation) -> bool {
        self.cursors.is_empty()
            && !conversation.is_running()
            && self
                .page
                .rows
                .iter()
                .rposition(|(_, m)| !matches!(m.as_llm(), Some(Message::ToolResult(_))))
                .is_some_and(|index| {
                    self.page.rows[index].1.as_assistant().is_some_and(|a| {
                        a.stop_reason == StopReason::Length
                            && a.error_message.is_none()
                            && a.text().trim().is_empty()
                            && a.tool_calls().next().is_none()
                    })
                })
    }
    // Keep an anchored page still while newer activity moves the cutoff.
    // Paired tool results share the assistant call's row.
    pub(super) fn observe(&mut self, event: &AgentEvent) {
        if !self.reading && self.cursors.is_empty() {
            return;
        }
        match event {
            AgentEvent::MessageEnd(Message::Assistant(a)) => {
                for b in a.content.iter().filter(|b| compaction::visible(b)) {
                    self.arrived += 1;
                    self.arrived_thinking |= matches!(b, ContentBlock::Thinking { .. });
                }
                self.arrived += usize::from(a.error_message.is_some());
            }
            AgentEvent::MessageEnd(Message::User { .. }) => self.arrived += 1,
            AgentEvent::CustomMessageEnd(m) if !matches!(m,AgentMessage::Custom(c) if !c.display) => {
                self.arrived += 1
            }
            _ => {}
        }
    }

    pub(super) fn prepare(&mut self, c: &qt_core::Conversation) {
        let leaf = c.leaf_id();
        if !self.reload && (self.leaf == leaf || self.reading || !self.cursors.is_empty()) {
            return;
        }
        self.reload = false;
        self.leaf = leaf;
        self.page = c
            .transcript_page(self.cursors.last().map(|c| c.0.as_str()))
            .unwrap_or_else(|| {
                self.cursors.clear();
                c.transcript_page(None).unwrap_or_default()
            });
        if self.cursors.is_empty() {
            self.arrived = 0;
            self.arrived_thinking = false;
        }
    }

    pub(super) fn scroll(&mut self, output: &egui::scroll_area::ScrollAreaOutput<()>) {
        if !self.reload {
            self.reading =
                output.state.offset.y + output.inner_rect.height() + 2. < output.content_size.y;
        }
    }

    fn navigate(&mut self, ui: &Ui) {
        self.generation += 1;
        self.reload = true;
        self.reading = false;
        ui.ctx().request_repaint();
    }
}

fn speaker(ui: &Ui, label: &str) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(egui::accesskit::Role::Group);
        node.set_label(label);
    });
}

fn user(ui: &mut Ui, content: &UserContent) {
    match content {
        UserContent::Blocks(blocks) => plain(ui, blocks),
        UserContent::Text(text) => selectable(ui, text),
    }
}

fn harness(ui: &mut Ui, message: &AgentMessage) {
    match message {
        AgentMessage::BranchSummary(b) => {
            ui.collapsing("Branch summary", |ui| selectable(ui, &b.summary));
        }
        AgentMessage::CompactionSummary(c) => {
            ui.collapsing(
                format!("Compaction · {} tokens before", c.tokens_before),
                |ui| selectable(ui, &c.summary),
            );
        }
        AgentMessage::Custom(c) if c.display => {
            use qt_runtime::qt_subagents::delivery;
            if c.custom_type == delivery::EVENT_CUSTOM_TYPE
                && let Some(event) = c.details.as_ref().filter(|e| delivery::is_completion(e))
                && let Some(child) = event["child_id"].as_str()
            {
                let status = event["status"].as_str().unwrap_or("updated");
                let colour = if status == "completed" {
                    ui.visuals().weak_text_color()
                } else {
                    ui.visuals().warn_fg_color
                };
                let label = RichText::new(format!("Subagent {child} · {status}")).color(colour);
                ui.collapsing(label, |ui| {
                    if let Some(output) = event["output"].as_str().filter(|text| !text.is_empty()) {
                        selectable(ui, output);
                    }
                    ui.collapsing("Event details", |ui| user(ui, &c.content));
                });
            } else {
                ui.weak(&c.custom_type);
                user(ui, &c.content);
            }
        }
        AgentMessage::BashExecution(b) => {
            ui.collapsing(format!("Shell · {}", b.command), |ui| {
                selectable(ui, b.to_text())
            });
        }
        _ => {}
    }
}

// A provider may reuse a call ID in a later turn. Join only within the
// contiguous assistant + tool results block. Keep orphan results visible.
fn pairs<'a>(
    messages: impl Iterator<Item = Option<&'a Message>>,
) -> (HashMap<(usize, usize), usize>, HashSet<usize>) {
    let mut pending = HashMap::new();
    let mut joined = HashMap::new();
    let mut used = HashSet::new();
    for (index, msg) in messages.enumerate() {
        let Some(msg) = msg else {
            pending.clear();
            continue;
        };
        match msg {
            Message::Assistant(a) => {
                pending.clear();
                for (block, item) in a.content.iter().enumerate() {
                    if let ContentBlock::ToolCall { id, .. } = item {
                        pending.insert(id.as_str(), (index, block));
                    }
                }
            }
            Message::ToolResult(r) => {
                if let Some(key) = pending.remove(r.tool_call_id.as_str()) {
                    joined.insert(key, index);
                    used.insert(index);
                }
            }
            Message::User { .. } => pending.clear(),
        }
    }
    (joined, used)
}

impl Transcript {
    /// A projection of live events only. No session reads are needed to draw
    /// the thread list, and progress from completed calls is removed.
    pub(super) fn activity(
        &self,
    ) -> (
        Option<String>,
        Option<Instant>,
        Vec<qt_runtime::qt_subagents::SubagentProgress>,
    ) {
        let mut children = Vec::new();
        let mut tools: Vec<_> = self.live_tools.iter().collect();
        tools.sort_by_key(|(id, _)| *id);
        for (id, (name, _)) in &tools {
            if name == "subagent"
                && let Some(output) = self.progress.get(*id)
            {
                children.extend(qt_runtime::qt_subagents::parse_progress(output));
            }
        }
        let status = tools
            .first()
            .map(|(_, (_, label))| label.clone())
            .or_else(|| self.live_status.clone());
        (status, self.live_since, children)
    }

    pub(super) fn finish_thinking(
        &mut self,
        c: &qt_core::Conversation,
        message: &qt_core::message::AssistantMessage,
    ) {
        if !self.streaming.is_empty() {
            let choices = std::mem::take(&mut self.streaming);
            if let Some(id) = c.assistant_entry_id(message) {
                self.explicit.insert(id, choices);
            }
        }
    }

    pub(super) fn observe(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::AgentStart | AgentEvent::TurnStart => {
                self.live_since.get_or_insert_with(Instant::now);
                self.live_status = Some("Thinking".into());
                self.live_tools.clear();
            }
            AgentEvent::AssistantStart => self.live_status = Some("Thinking".into()),
            AgentEvent::CompactionStart { .. } => self.live_status = Some("Compacting".into()),
            AgentEvent::CompactionEnd { .. } => self.live_status = Some("Thinking".into()),
            AgentEvent::RetryStart {
                attempt,
                max_attempts,
                ..
            } => {
                self.live_status = Some(format!("Retrying ({attempt}/{max_attempts})"));
            }
            AgentEvent::ToolStart(tool) => {
                self.live_since.get_or_insert_with(Instant::now);
                let label = match tool.name.as_str() {
                    "bash" => tool
                        .args
                        .get("command")
                        .and_then(|v| v.as_str())
                        .map(|s| format!("Running $ {s}")),
                    "edit" | "write" => tool
                        .args
                        .get("path")
                        .and_then(|v| v.as_str())
                        .map(|s| format!("Editing {s}")),
                    "read" => tool
                        .args
                        .get("path")
                        .and_then(|v| v.as_str())
                        .map(|s| format!("Reading {s}")),
                    _ => None,
                }
                .unwrap_or_else(|| format!("Running {}", tool.name));
                self.live_tools
                    .insert(tool.id.clone(), (tool.name.clone(), label));
            }
            AgentEvent::MessageEnd(Message::ToolResult(r)) => {
                self.live_tools.remove(&r.tool_call_id);
                self.live_status = Some("Thinking".into());
            }
            AgentEvent::AgentEnd { .. } | AgentEvent::ActivityFinished(_) => {
                self.live_tools.clear();
                self.live_status = None;
                self.live_since = None;
            }
            _ => {}
        }
        match event {
            AgentEvent::AssistantStart => self.streaming.clear(),
            AgentEvent::AgentStart | AgentEvent::AgentEnd { .. } | AgentEvent::TurnStart => {
                self.progress.clear()
            }
            AgentEvent::ToolStart(tool) => {
                self.progress.insert(tool.id.clone(), String::new());
            }
            AgentEvent::ToolProgress { id, output } => {
                self.progress.insert(id.clone(), output.clone());
            }
            AgentEvent::MessageEnd(Message::ToolResult(r)) => {
                self.progress.remove(&r.tool_call_id);
            }
            _ => {}
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        history: &mut History,
        extensions: &qt_runtime::qt_extensions::Extensions,
        conversation: &qt_core::Conversation,
        streamed: Option<&[ContentBlock]>,
        live: bool,
    ) -> Option<String> {
        let mut fork = None;
        self.cwd = conversation.engine().cwd().into();
        let queue = conversation.engine().mutation_queue();
        self.pending_reviews = queue
            .review_items()
            .into_iter()
            .filter(|(id, _)| {
                queue
                    .session(id)
                    .is_none_or(|session| session == conversation.session_id())
            })
            .map(|(id, _)| id)
            .collect();
        media::scope(ui, conversation);
        let latest = history.cursors.is_empty();
        let live = live && latest;
        let visible_stream = streamed.filter(|_| latest);
        let (joined, used) = pairs(history.page.rows.iter().map(|(_, m)| m.as_llm()));
        let (_, after, has_thought) = history.cursors.last().cloned().unwrap_or_default();
        let rows = after + compaction::count(&history.page.rows, &used);
        let settings = conversation.engine().settings();
        self.policy.begin(
            &settings,
            rows + history.arrived
                + streamed
                    .unwrap_or_default()
                    .iter()
                    .filter(|b| compaction::visible(b))
                    .count(),
        );
        if history.page.older || !latest {
            ui.horizontal_wrapped(|ui| {
                if history.page.older && ui.small_button("Older").clicked() {
                    let thought = has_thought
                        || history.page.rows.iter().any(|(_, m)| {
                            m.as_assistant().is_some_and(|a| {
                                a.content.iter().any(|b| {
                                    matches!(b, ContentBlock::Thinking { .. })
                                        && compaction::visible(b)
                                })
                            })
                        });
                    history
                        .cursors
                        .push((history.page.rows[0].0.clone(), rows, thought));
                    history.navigate(ui);
                }
                if !latest && ui.small_button("Newer").clicked() {
                    history.cursors.pop();
                    history.navigate(ui);
                }
                if !latest && ui.small_button("Latest").clicked() {
                    history.cursors.clear();
                    history.navigate(ui);
                }
            });
        }
        let messages = &history.page.rows;
        if !conversation.is_running() && !live {
            self.progress.clear();
        }
        let last = messages.len();
        self.hide_thinking = settings
            .raw()
            .get("hideThinkingBlock")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let last_thought = |blocks: &[ContentBlock]| {
            blocks.iter().rposition(|block| {
            matches!(block, ContentBlock::Thinking { thinking, .. } if !thinking.trim().is_empty())
        })
        };
        self.newest_thinking = (!has_thought && !history.arrived_thinking)
            .then(|| {
                streamed
                    .and_then(last_thought)
                    .map(|i| (last, i))
                    .or_else(|| {
                        messages
                            .iter()
                            .enumerate()
                            .rev()
                            .find_map(|(index, (_, entry))| {
                                let Message::Assistant(reply) = entry.as_llm()? else {
                                    return None;
                                };
                                last_thought(&reply.content).map(|i| (index, i))
                            })
                    })
            })
            .flatten();
        let latest_turn = messages
            .iter()
            .rposition(|(_, msg)| !matches!(msg.as_llm(), Some(Message::ToolResult(_))));
        self.replies
            .retain(|(i, _), _| *i <= last && *i + 64 >= last);
        self.custom
            .prepare(extensions, conversation.session_id(), messages);
        for (index, (id, entry)) in messages.iter().enumerate() {
            if used.contains(&index) {
                continue;
            }
            if entry.as_assistant().is_none()
                && !matches!(entry.as_llm(), Some(Message::ToolResult(_)))
            {
                self.policy.advance();
            }
            let Some(msg) = entry.as_llm() else {
                ui.push_id(id, |ui| {
                    if let AgentMessage::Custom(c) = entry
                        && c.display
                        && c.custom_type != qt_runtime::qt_subagents::delivery::EVENT_CUSTOM_TYPE
                        && self.custom.show(ui, extensions, id, c)
                    {
                        return;
                    }
                    harness(ui, entry);
                });
                continue;
            };
            ui.push_id(id, |ui| match msg {
                Message::User { content, .. } => {
                    speaker(ui, "You");
                    ui.add_space(8.);
                    let width = ui.available_width() * 0.8;
                    ui.with_layout(egui::Layout::top_down(egui::Align::RIGHT), |ui| {
                        egui::Frame::new()
                            .fill(ui.visuals().selection.bg_fill.linear_multiply(0.78))
                            .corner_radius(10)
                            .inner_margin(9)
                            .show(ui, |ui| {
                                ui.set_max_width((width - 18.).max(1.));
                                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                    user(ui, content)
                                });
                            });
                        if ui
                            .add_enabled(
                                !conversation.is_running(),
                                egui::Button::new(RichText::new("Fork").weak()).frame(false),
                            )
                            .on_hover_text("Start a new thread before this prompt and edit a copy")
                            .clicked()
                        {
                            fork = Some(id.clone());
                        }
                    });
                }
                Message::Assistant(a) => {
                    speaker(ui, "Assistant");
                    ui.set_max_width(ui.available_width().min(680.));
                    for (block, item) in a.content.iter().enumerate() {
                        let result = joined.get(&(index, block)).and_then(|&i| {
                            match messages[i].1.as_llm() {
                                Some(Message::ToolResult(r)) => Some(r),
                                _ => None,
                            }
                        });
                        ui.push_id(block, |ui| {
                            self.block(
                                ui,
                                item,
                                (index, block),
                                Some(id),
                                result,
                                Some(index) == latest_turn && live,
                            )
                        });
                    }
                    if let Some(error) = &a.error_message {
                        self.policy.advance();
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    if a.stop_reason == StopReason::Length
                        && !conversation.is_running()
                        && Some(index) == latest_turn
                        && a.error_message.is_none()
                    {
                        let has_answer =
                            !a.text().trim().is_empty() || a.tool_calls().next().is_some();
                        let warning = if has_answer {
                            "Response hit the output token limit. The answer may be incomplete."
                        } else {
                            REASONING_LIMIT_WARNING
                        };
                        ui.colored_label(ui.visuals().warn_fg_color, warning);
                    }
                }
                Message::ToolResult(r) => {
                    let compact = self.policy.advance() && self.policy.enabled(&r.tool_name);
                    tool(
                        ui,
                        &r.tool_name,
                        None,
                        Some(r),
                        None,
                        false,
                        &self.cwd,
                        compact,
                        &self.pending_reviews,
                    )
                }
            });
        }
        if let Some(blocks) = visible_stream {
            ui.push_id(last, |ui| {
                speaker(ui, "Assistant");
                ui.set_max_width(ui.available_width().min(680.));
                for (i, b) in blocks.iter().enumerate() {
                    ui.push_id(i, |ui| self.block(ui, b, (last, i), None, None, true));
                }
            });
        }
        if !latest {
            ui.horizontal(|ui| {
                if ui.button("Newer").clicked() {
                    history.cursors.pop();
                    history.navigate(ui);
                }
                if ui.button("Latest").clicked() {
                    history.cursors.clear();
                    history.navigate(ui);
                }
            });
        }
        fork
    }

    fn block(
        &mut self,
        ui: &mut Ui,
        block: &ContentBlock,
        key: (usize, usize),
        entry: Option<&str>,
        result: Option<&ToolResultMessage>,
        live: bool,
    ) {
        let old = compaction::visible(block) && self.policy.advance();
        match block {
            ContentBlock::Thinking { thinking, .. } => {
                if thinking.trim().is_empty() {
                    return;
                }
                if self.hide_thinking {
                    ui.weak(self.hidden_label.as_deref().unwrap_or("Thinking…"));
                } else {
                    // A new default as the conversation advances must not
                    // overwrite an explicit choice for an older reply.
                    let choice = match entry {
                        Some(id) => self
                            .explicit
                            .get(id)
                            .and_then(|choices| choices.get(&key.1)),
                        None => self.streaming.get(&key.1),
                    };
                    let open = choice.copied().unwrap_or(self.newest_thinking == Some(key));
                    let response = egui::CollapsingHeader::new("Thinking")
                        .open(Some(open))
                        .show(ui, |ui| selectable(ui, thinking));
                    if response.header_response.clicked() {
                        match entry {
                            Some(id) => self.explicit.entry(id.to_owned()).or_default(),
                            None => &mut self.streaming,
                        }
                        .insert(key.1, !open);
                    }
                }
            }
            ContentBlock::Text { text } if text.len() <= 65536 && !text.is_empty() => {
                reply::Reply::show(
                    ui,
                    self.replies.entry(key),
                    text,
                    self.local.then_some(self.cwd.as_path()),
                    &mut self.open,
                );
            }
            ContentBlock::ToolCall {
                id,
                name,
                arguments,
            } => {
                let tail = if live {
                    self.progress.get(id).map(String::as_str)
                } else {
                    None
                };
                tool(
                    ui,
                    name,
                    Some(arguments),
                    result,
                    tail,
                    live,
                    &self.cwd,
                    old && self.policy.enabled(name),
                    &self.pending_reviews,
                );
            }
            _ => plain(ui, std::slice::from_ref(block)),
        }
    }
}

fn selectable(ui: &mut Ui, text: impl Into<egui::WidgetText>) {
    ui.add(egui::Label::new(text).selectable(true).wrap());
}

fn plain(ui: &mut Ui, blocks: &[ContentBlock]) {
    for b in blocks {
        match b {
            ContentBlock::Text { text } => selectable(ui, text),
            ContentBlock::Thinking { thinking, .. } => {
                ui.collapsing("Thinking", |ui| selectable(ui, thinking));
            }
            ContentBlock::Image { data, mime_type } => media::show(ui, data, mime_type),
            ContentBlock::ToolCall {
                name, arguments, ..
            } => selectable(ui, format!("{name} {arguments}")),
        }
    }
}

// Treat provider output as untrusted. Resolve only local project targets,
// then send the relative path through the normal guarded editor loader.
fn project_link(root: &std::path::Path, target: &str) -> Option<(std::path::PathBuf, usize)> {
    use std::path::{Component, Path};
    let (path, line) = if let Some((path, suffix)) = target.split_once("#L") {
        (path, suffix.split('-').next()?.parse().ok()?)
    } else if let Some((path, line)) = target
        .rsplit_once(':')
        .and_then(|(p, n)| Some((p, n.parse().ok()?)))
    {
        (path, line)
    } else {
        (target, 1)
    };
    if line == 0 || path.contains(['?', '#', '\0']) || path.starts_with("//") {
        return None;
    }
    let path = if path.starts_with("file://") {
        let url = reqwest::Url::parse(path).ok()?;
        if url.host_str().is_some() {
            return None;
        }
        url.to_file_path().ok()?
    } else {
        Path::new(path).to_owned()
    };
    let relative = if path.is_absolute() {
        path.strip_prefix(root).ok()?
    } else {
        &path
    };
    let relative = relative.strip_prefix(".").unwrap_or(relative);
    if relative.as_os_str().is_empty()
        || relative.to_string_lossy().contains(':')
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    Some((relative.into(), line))
}

#[allow(clippy::too_many_arguments)]
fn tool(
    ui: &mut Ui,
    name: &str,
    args: Option<&serde_json::Value>,
    result: Option<&ToolResultMessage>,
    tail: Option<&str>,
    live: bool,
    cwd: &std::path::Path,
    compact: bool,
    pending_reviews: &HashSet<String>,
) {
    let target = args
        .and_then(|a| {
            ["path", "command", "query", "url", "pattern"]
                .iter()
                .find_map(|k| a.get(k)?.as_str())
        })
        .and_then(|s| s.lines().next())
        .unwrap_or_default();
    let target = std::path::Path::new(target)
        .strip_prefix(cwd)
        .ok()
        .and_then(|p| p.to_str())
        .unwrap_or(target);
    let body = result
        .and_then(|r| r.content.first())
        .and_then(|b| match b {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .unwrap_or_default();
    let review = result.and_then(|r| {
        let details = r.details.as_ref()?;
        if details.get("status")?.as_str()? != "pending_approval" {
            return None;
        }
        Some(pending_reviews.contains(details.get("mutation_id")?.as_str()?))
    });
    let (status, colour) = match result {
        Some(_) if review == Some(true) => ("Needs review", ui.visuals().warn_fg_color),
        Some(_) if review == Some(false) => ("Review requested", ui.visuals().weak_text_color()),
        Some(r)
            if r.details.as_ref().is_some_and(|d| {
                d["cancelled"] == true || d["termination_reason"] == "cancelled"
            }) || (r.is_error
                && (body.ends_with("cancelled")
                    || body.ends_with("Command aborted")
                    || body == "Skipped: aborted by user")) =>
        {
            ("Cancelled", ui.visuals().weak_text_color())
        }
        Some(r) if r.is_error => ("Failed", ui.visuals().error_fg_color),
        Some(_) => ("Done", ui.visuals().weak_text_color()),
        None if tail.is_some() => ("Running", ui.visuals().hyperlink_color),
        None if live => ("Preparing", ui.visuals().weak_text_color()),
        None => ("No result", ui.visuals().weak_text_color()),
    };
    let diff = result
        .and_then(|r| r.details.as_ref()?.get("diff")?.as_str())
        .filter(|s| !s.is_empty());
    let title = if status == "Done" {
        format!("{name}  {target}")
    } else {
        format!("{status}  ·  {name}  {target}")
    };
    let width =
        (ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x).max(1.);
    let header = egui::WidgetText::from(RichText::new(&title).color(colour)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        width,
        egui::TextStyle::Button,
    );
    if compact
        && matches!(status, "Done" | "Failed")
        && result.is_some_and(|r| compaction::oversized(args, r, diff))
    {
        // Keep the collapsed header's footprint when a streamed block
        // pushes this result past the automatic compaction threshold.
        let height = (header.size().y + 2. * ui.spacing().button_padding.y)
            .max(ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(ui.spacing().indent);
                ui.label(header)
                    .on_hover_text("Older tool summary · full result retained in session history");
            },
        );
        return;
    }
    let response = egui::CollapsingHeader::new(header)
        .id_salt("execution")
        .show(ui, |ui| {
            if !target.is_empty() {
                selectable(ui, target);
            }
            if let Some(args) = args {
                ui.collapsing("Arguments", |ui| {
                    selectable(ui, RichText::new(args.to_string()).monospace())
                });
            }
            if let Some(r) = result {
                egui::Frame::group(ui.style())
                    .fill(ui.visuals().extreme_bg_color)
                    .show(ui, |ui| plain(ui, &r.content));
            } else if let Some(output) = tail {
                selectable(ui, RichText::new(output).monospace());
            }
            if let Some(patch) = diff {
                diff_lines(ui, patch, usize::MAX);
            }
        });
    response.header_response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::CollapsingHeader,
            true,
            format!("{name} {target} · {status}"),
        )
    });
    ui.ctx()
        .accesskit_node_builder(response.header_response.id, |node| {
            node.set_expanded(response.body_returned.is_some());
        });
    response.header_response.on_hover_text(title);
    if response.body_returned.is_none() {
        if let Some(patch) = diff {
            diff_lines(ui, patch, 8);
        } else if status != "Done"
            && review.is_none()
            && let Some(line) = tail
                .unwrap_or(body)
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
        {
            ui.add(egui::Label::new(RichText::new(line).weak()).truncate());
        }
    }
}

fn diff_lines(ui: &mut Ui, diff: &str, limit: usize) {
    let mut job = egui::text::LayoutJob::default();
    let dark = ui.visuals().dark_mode;
    for (i, line) in diff.split_inclusive('\n').enumerate() {
        if i == limit {
            job.append("…", 0., egui::TextFormat::default());
            break;
        }
        let colour = match line.as_bytes().first() {
            Some(b'+') if !line.starts_with("+++") => {
                if dark {
                    Color32::from_rgb(148, 222, 177)
                } else {
                    Color32::from_rgb(18, 109, 65)
                }
            }
            Some(b'-') if !line.starts_with("---") => {
                if dark {
                    Color32::from_rgb(255, 154, 154)
                } else {
                    Color32::from_rgb(160, 39, 39)
                }
            }
            _ => ui.visuals().weak_text_color(),
        };
        job.append(
            line,
            0.,
            egui::TextFormat::simple(egui::TextStyle::Monospace.resolve(ui.style()), colour),
        );
    }
    egui::Frame::group(ui.style())
        .fill(ui.visuals().extreme_bg_color)
        .show(ui, |ui| selectable(ui, job));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_thread_activity_tracks_parallel_subagent_progress_and_clears_on_end() {
        let mut transcript = Transcript::default();
        for id in ["first", "second"] {
            transcript.observe(&AgentEvent::ToolStart(qt_core::agent::ToolExecution {
                id: id.into(),
                name: "subagent".into(),
                args: serde_json::json!({}),
            }));
        }
        transcript.observe(&AgentEvent::ToolProgress {
            id: "first".into(),
            output: "scout [running]\n  found a file".into(),
        });
        transcript.observe(&AgentEvent::ToolProgress {
            id: "second".into(),
            output: "planner [completed]\n  plan ready".into(),
        });
        let (status, since, children) = transcript.activity();
        assert_eq!(status.as_deref(), Some("Running subagent"));
        assert!(since.is_some());
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].detail, "found a file");
        assert_eq!(children[1].status, "completed");
        transcript.observe(&AgentEvent::MessageEnd(Message::ToolResult(
            ToolResultMessage {
                tool_call_id: "first".into(),
                ..Default::default()
            },
        )));
        assert_eq!(transcript.activity().2.len(), 1);
        transcript.observe(&AgentEvent::ActivityFinished(
            qt_core::activity::RunOutcome::Completed,
        ));
        let (status, since, children) = transcript.activity();
        assert!(status.is_none() && since.is_none() && children.is_empty());
    }
    use qt_core::message::AssistantMessage;

    #[test]
    fn local_line_links_are_project_relative() {
        let root = std::path::Path::new("/draft");
        for target in ["./book.md#L12-L17", "book.md:12"] {
            assert_eq!(project_link(root, target), Some(("book.md".into(), 12)));
        }
        #[cfg(unix)]
        assert_eq!(
            project_link(root, "file:///draft/book.md#L12"),
            Some(("book.md".into(), 12))
        );
        for bad in [
            "https://host/a",
            "file:///etc/passwd",
            "../a",
            "a/../../b",
            "book.md#L0",
            "file://host/share",
            "//host/share",
        ] {
            assert_eq!(project_link(root, bad), None);
        }
    }

    #[test]
    fn parallel_replies_reused_ids_and_orphans_stay_on_their_own_turn() {
        let calls = || {
            Message::Assistant(AssistantMessage {
                content: ["east", "west"]
                    .map(|id| ContentBlock::ToolCall {
                        id: id.into(),
                        name: "read".into(),
                        arguments: serde_json::json!({"path":id}),
                    })
                    .to_vec(),
                ..Default::default()
            })
        };
        let result = |id: &str| {
            Message::ToolResult(ToolResultMessage {
                tool_call_id: id.into(),
                ..Default::default()
            })
        };
        let (joined, used) = pairs(
            [
                result("west"),
                calls(),
                result("west"),
                result("east"),
                calls(),
                result("east"),
                result("east"),
            ]
            .iter()
            .map(Some),
        );
        assert_eq!(
            joined,
            HashMap::from([((1, 0), 3), ((1, 1), 2), ((4, 0), 5)])
        );
        assert_eq!(used, HashSet::from([2, 3, 5]));
    }
}
