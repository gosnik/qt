//! The conversation transcript: a virtualised list of user turns, streamed
//! markdown, thinking blocks, tool-call cards, compaction / branch
//! summaries and custom messages.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex,
    notification::Notification, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qt_core::message::{
    AgentMessage, AssistantMessage, BashExecutionMessage, ContentBlock, CustomMessage, Message,
    StopReason, ToolResultMessage, UserContent,
};
use qt_core::provider::StreamEvent;
use qt_core::session::{EntryKind, SessionEntry};
use qt_core::session_log::BranchLog;
use qt_core::tools::canonical_tool_name;
use qt_core::{AgentEvent, Settings};
use serde_json::Value;

use crate::theme::QtPalette;

/// Lines of tool output shown while a card is collapsed.
const PREVIEW_LINES: usize = 6;
/// Lines of tool output shown while a card is expanded.
const EXPANDED_LINES: usize = 600;
const MAX_CONTENT_WIDTH: f32 = 780.;
/// Branch entries shown when a session is (re)loaded.
const INITIAL_ENTRIES: usize = 120;
/// Entries read back (or forward) from the session file per slide.
const CHUNK_ENTRIES: usize = 80;
/// Rows kept in the window; beyond this the far end is dropped (and read
/// back again when the user scrolls there).
const MAX_ITEMS: usize = 1200;
/// Rows from the top edge that trigger reading older entries.
const EDGE_ROWS: usize = 3;
/// Live rows after which a finished run reloads the window from the log.
const LIVE_LIMIT: usize = 400;
const RECENT_TOOL_ROWS: usize = 48;
const MAX_TOOL_PAYLOAD_CHARS: usize = 240;
const DEFAULT_TOOL_COMPACTION: &[&str] = &[
    "append_text",
    "apply_patch",
    "bash",
    "clipboard",
    "complete_path",
    "edit",
    "find",
    "ls",
    "list_mcp_resources",
    "package_manager",
    "grep",
    "web_fetch",
    "web_search",
    "web_run",
    "write",
];

/// Rows built from one slice of the session file.
#[derive(Clone, Copy)]
struct Chunk {
    entries: usize,
    items: usize,
}

/// The window's position in the session file's branch.
struct History {
    log: Arc<BranchLog>,
    /// First and one-past-last branch entry in the window.
    start: usize,
    end: usize,
    /// Rows per loaded slice, oldest first. Rows after the last chunk are
    /// live (streamed or pushed since the window was loaded).
    chunks: VecDeque<Chunk>,
    /// Rows in newer slices dropped while reading older history.
    rows_after: usize,
    thinking_after: usize,
}

/// Branch range to show first: the last [`INITIAL_ENTRIES`] entries,
/// starting at a user message.
pub fn initial_window(log: &BranchLog) -> Range<usize> {
    let end = log.len();
    log.chunk_start(end, INITIAL_ENTRIES)..end
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolStatus {
    Pending,
    Running,
    Done,
    Failed,
}

struct ToolItem {
    name: String,
    args: Value,
    status: ToolStatus,
    output: String,
    diff: Option<String>,
    images: usize,
    expanded: bool,
}

/// A recorded tool diff exposed for thread-review UI.
///
/// Entries preserve tool-card order. `path` and `title` are best-effort
/// metadata derived from the tool arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptDiff {
    pub path: Option<String>,
    pub title: Option<String>,
    pub diff: String,
}

/// Which kind of harness summary an item shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SummaryKind {
    Compaction { tokens_before: u64 },
    Branch,
}

enum Item {
    User {
        text: SharedString,
        images: usize,
        /// Session entry id, when known (enables "fork from here").
        entry_id: Option<String>,
    },
    Text(Entity<TextViewState>),
    Image {
        image: Arc<Image>,
        aspect_ratio: f32,
    },
    Thinking {
        state: Entity<TextViewState>,
        key: Option<(String, usize)>,
        expanded: Option<bool>,
        streaming: bool,
    },
    Tool(ToolItem),
    CompactedTool {
        name: String,
        summary: SharedString,
        failed: bool,
    },
    Summary {
        kind: SummaryKind,
        state: Entity<TextViewState>,
        expanded: bool,
    },
    Custom {
        custom_type: SharedString,
        state: Entity<TextViewState>,
    },
    Bash(BashExecutionMessage),
    /// A user `!command` that is still running.
    BashLive {
        id: u64,
        command: String,
        exclude: bool,
        output: String,
    },
    /// Slash command output (`/help`, `/session`, ...).
    Card {
        title: SharedString,
        state: Entity<TextViewState>,
        error: bool,
    },
    Error(SharedString),
    Notice(SharedString),
}

impl Item {
    /// The markdown state this row renders, if any.
    fn text_state(&self) -> Option<&Entity<TextViewState>> {
        match self {
            Item::Text(state)
            | Item::Thinking { state, .. }
            | Item::Summary { state, .. }
            | Item::Custom { state, .. }
            | Item::Card { state, .. } => Some(state),
            _ => None,
        }
    }
}

/// Events the workspace reacts to.
pub enum TranscriptEvent {
    /// Fork a new session before the user message with this entry id.
    Fork(String),
    /// Many live rows accumulated; reload the window from the session file.
    Reload,
    /// Open a local Markdown link in the project editor.
    OpenFile { path: PathBuf, line: Option<u32> },
    /// Add a generated image to the active prompt's attachments.
    AttachImage(Arc<Image>),
}

impl EventEmitter<TranscriptEvent> for Transcript {}

/// Renders displayed custom messages (extension message renderers):
/// `Some(lines)` replaces the default rendering.
pub type CustomRenderer = Rc<dyn Fn(&CustomMessage) -> Option<Vec<String>>>;

pub struct Transcript {
    items: Vec<Item>,
    scroller: Entity<MessageScrollerState>,
    /// Content index of the streaming assistant message -> item index.
    stream_items: HashMap<usize, usize>,
    /// Tool call id -> item index.
    tool_items: HashMap<String, usize>,
    cwd: PathBuf,
    hide_thinking: bool,
    next_bash_id: u64,
    /// Markdown (re)parse observers, by text state.
    observers: HashMap<EntityId, Subscription>,
    /// Session file read-back; `None` for unsaved sessions.
    history: Option<History>,
    slide_pending: bool,
    _scroll: Subscription,
    custom_renderer: Option<CustomRenderer>,
    /// Extension `setHiddenThinkingLabel`.
    hidden_thinking_label: Option<SharedString>,
    session_id: String,
    thinking_overrides: HashMap<(String, usize), bool>,
    /// Extension `setToolsExpanded`: tool cards start expanded.
    tools_expanded: bool,
    tool_compaction: HashSet<String>,
}

impl Transcript {
    pub fn new(cwd: &Path, settings: &Settings, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        // Scrolling notifies the scroller state; slide the window then.
        let scroll = cx.observe(&scroller, |this, _, cx| this.schedule_slide(cx));
        Self {
            items: Vec::new(),
            scroller,
            stream_items: HashMap::new(),
            tool_items: HashMap::new(),
            cwd: cwd.to_path_buf(),
            hide_thinking: false,
            next_bash_id: 0,
            observers: HashMap::new(),
            history: None,
            slide_pending: false,
            _scroll: scroll,
            custom_renderer: None,
            hidden_thinking_label: None,
            session_id: String::new(),
            thinking_overrides: HashMap::new(),
            tools_expanded: false,
            tool_compaction: tool_compaction_setting(settings),
        }
    }

    /// Render displayed custom messages with `renderer` first.
    pub fn set_custom_renderer(&mut self, renderer: Option<CustomRenderer>) {
        self.custom_renderer = renderer;
    }

    /// Label of collapsed or hidden thinking (`None` restores the default).
    pub fn set_hidden_thinking_label(&mut self, label: Option<String>, cx: &mut Context<Self>) {
        self.hidden_thinking_label = label.map(SharedString::from);
        cx.notify();
    }

    pub fn tools_expanded(&self) -> bool {
        self.tools_expanded
    }

    /// Recorded tool diffs for the whole active branch, followed by live
    /// results not yet persisted in `entries`.
    ///
    /// `entries` must be ordered root → leaf. Persisted results are emitted in
    /// session order; a live result is appended only when that tool call has no
    /// persisted result, preventing an event/log overlap from duplicating it.
    pub fn recorded_tool_diffs_for_branch(&self, entries: &[SessionEntry]) -> Vec<TranscriptDiff> {
        let mut calls = HashMap::new();
        let mut result_ids = HashSet::new();
        let mut diffs = Vec::new();
        let empty_args = Value::Null;

        for entry in entries {
            let Some(AgentMessage::Llm(message)) = entry.message() else {
                continue;
            };
            match message {
                Message::Assistant(assistant) => {
                    for (id, name, args) in assistant.tool_calls() {
                        calls.insert(id, (name, args));
                    }
                }
                Message::ToolResult(result) => {
                    if !result_ids.insert(result.tool_call_id.as_str()) {
                        continue;
                    }
                    let (name, args) = calls
                        .get(result.tool_call_id.as_str())
                        .copied()
                        .unwrap_or((result.tool_name.as_str(), &empty_args));
                    if let Some(diff) = Self::recorded_diff(
                        name,
                        args,
                        result
                            .details
                            .as_ref()
                            .and_then(|details| details.get("diff"))
                            .and_then(Value::as_str),
                        &self.cwd,
                    ) {
                        diffs.push(diff);
                    }
                }
                _ => {}
            }
        }

        let mut live: Vec<_> = self
            .tool_items
            .iter()
            .map(|(id, index)| (id.as_str(), *index))
            .collect();
        live.sort_unstable_by_key(|(_, index)| *index);
        for (id, index) in live {
            if result_ids.contains(id) {
                continue;
            }
            let Some(Item::Tool(tool)) = self.items.get(index) else {
                continue;
            };
            if let Some(diff) =
                Self::recorded_diff(&tool.name, &tool.args, tool.diff.as_deref(), &self.cwd)
            {
                diffs.push(diff);
            }
        }
        diffs
    }

    fn recorded_diff(
        name: &str,
        args: &Value,
        diff: Option<&str>,
        cwd: &Path,
    ) -> Option<TranscriptDiff> {
        let diff = diff.filter(|diff| !diff.trim().is_empty())?;
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| !path.trim().is_empty())
            .map(str::to_owned);
        let title = tool_summary(name, args, cwd).to_string().trim().to_owned();
        Some(TranscriptDiff {
            path,
            title: (!title.is_empty()).then_some(title),
            diff: diff.to_owned(),
        })
    }

    /// Expand (or collapse) every tool card; new cards follow.
    pub fn set_tools_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.tools_expanded = expanded;
        for item in &mut self.items {
            if let Item::Tool(tool) = item {
                tool.expanded = expanded || tool.status == ToolStatus::Failed;
            }
        }
        let count = self.items.len();
        self.scroller
            .update(cx, |s, cx| s.remeasure_items(0..count, cx));
        cx.notify();
    }

    /// Show slash command output as a card at the end of the transcript.
    pub fn push_card(
        &mut self,
        title: impl Into<SharedString>,
        lines: &[String],
        error: bool,
        cx: &mut Context<Self>,
    ) {
        let state = self.markdown_state(&card_markdown(lines), cx);
        self.items.push(Item::Card {
            title: title.into(),
            state,
            error,
        });
        self.appended(1, cx);
        self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
    }

    /// Add a running `!command` card; returns its id for updates.
    pub fn begin_bash(&mut self, command: &str, exclude: bool, cx: &mut Context<Self>) -> u64 {
        self.next_bash_id += 1;
        let id = self.next_bash_id;
        self.items.push(Item::BashLive {
            id,
            command: command.to_string(),
            exclude,
            output: String::new(),
        });
        self.appended(1, cx);
        self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
        id
    }

    fn bash_index(&self, wanted: u64) -> Option<usize> {
        self.items
            .iter()
            .position(|item| matches!(item, Item::BashLive { id, .. } if *id == wanted))
    }

    /// Replace the live output tail of a running `!command`.
    pub fn update_bash(&mut self, id: u64, tail: String, cx: &mut Context<Self>) {
        let index = self.bash_index(id);
        if let Some(Item::BashLive { output, .. }) = index.and_then(|i| self.items.get_mut(i)) {
            *output = tail;
        }
        self.changed(index, cx);
    }

    /// Turn a live `!command` card into its recorded result.
    pub fn finish_bash(&mut self, id: u64, message: BashExecutionMessage, cx: &mut Context<Self>) {
        if let Some(index) = self.bash_index(id) {
            self.items[index] = Item::Bash(message);
            self.changed(Some(index), cx);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// `hideThinkingBlock`: show thinking as a one-line marker only.
    pub fn set_hide_thinking(&mut self, hide: bool, cx: &mut Context<Self>) {
        if self.hide_thinking != hide {
            self.hide_thinking = hide;
            let count = self.items.len();
            self.scroller
                .update(cx, |s, cx| s.remeasure_items(0..count, cx));
            cx.notify();
        }
    }

    /// Replace the transcript with session entries (root → leaf order).
    /// With `log`, `entries` are its `range` and older or newer entries are
    /// read back from the session file as the user scrolls; without it
    /// (unsaved sessions) `entries` is the whole branch.
    pub fn load_window(
        &mut self,
        session_id: String,
        log: Option<(Arc<BranchLog>, Range<usize>)>,
        entries: &[SessionEntry],
        cx: &mut Context<Self>,
    ) {
        self.session_id = session_id;
        self.items.clear();
        self.stream_items.clear();
        self.tool_items.clear();
        self.observers.clear();
        for entry in entries {
            self.push_entry(entry, cx);
        }
        self.fail_pending_tools();
        self.history = log.map(|(log, range)| History {
            log,
            start: range.start,
            end: range.end,
            chunks: VecDeque::from([Chunk {
                entries: range.len(),
                items: self.items.len(),
            }]),
            rows_after: 0,
            thinking_after: 0,
        });
        self.compact_old_tools();
        let count = self.items.len();
        self.scroller.update(cx, |s, cx| {
            s.reset(count, cx);
            s.scroll_to_end(cx);
        });
        cx.notify();
    }

    /// Rows for one session entry.
    fn push_entry(&mut self, entry: &SessionEntry, cx: &mut Context<Self>) {
        match &entry.kind {
            EntryKind::Message(message) => self.push_message(message, Some(&entry.id), cx),
            EntryKind::Compaction(_) => {
                if let Some(message) = entry.compaction_message() {
                    self.push_harness(&message, cx);
                }
            }
            _ => {
                if let Some(message) = entry.context_message() {
                    self.push_harness(&message, cx);
                }
            }
        }
    }

    fn push_message(
        &mut self,
        message: &AgentMessage,
        entry_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        match message {
            AgentMessage::Llm(Message::User { content, .. }) => {
                self.push_user(content, entry_id.map(str::to_string))
            }
            AgentMessage::Llm(Message::Assistant(a)) => {
                for (index, block) in a.content.iter().enumerate() {
                    match block {
                        ContentBlock::Text { text } if !text.trim().is_empty() => {
                            let state = self.markdown_state(text, cx);
                            self.items.push(Item::Text(state));
                        }
                        ContentBlock::Thinking { thinking, .. } if !thinking.trim().is_empty() => {
                            let state = self.markdown_state(thinking, cx);
                            let key = entry_id.map(|entry| self.thinking_key(entry, index));
                            let expanded = key
                                .as_ref()
                                .and_then(|key| self.thinking_overrides.get(key))
                                .copied();
                            self.items.push(Item::Thinking {
                                state,
                                key,
                                expanded,
                                streaming: false,
                            });
                        }
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => self.push_tool(id, name, arguments.clone()),
                        ContentBlock::Image { data, mime_type } => {
                            self.items.push(assistant_image(data, mime_type));
                        }
                        _ => {}
                    }
                }
                self.push_stop_notice(a);
            }
            AgentMessage::Llm(Message::ToolResult(r)) => self.apply_tool_result(r),
            other => self.push_harness(other, cx),
        }
    }

    /// Calls left without a result belong to an interrupted run.
    fn fail_pending_tools(&mut self) {
        for item in &mut self.items {
            if let Item::Tool(tool) = item
                && matches!(tool.status, ToolStatus::Pending | ToolStatus::Running)
            {
                tool.status = ToolStatus::Failed;
                tool.output = "No result recorded (run was interrupted).".into();
            }
        }
    }

    /// Rows for `entries`, built apart from the current rows (tool results
    /// only match calls within the same slice; slices start at user
    /// messages, so a turn is never split).
    fn build_rows(&mut self, entries: &[SessionEntry], cx: &mut Context<Self>) -> Vec<Item> {
        let items = std::mem::take(&mut self.items);
        let tools = std::mem::take(&mut self.tool_items);
        let stream = std::mem::take(&mut self.stream_items);
        for entry in entries {
            self.push_entry(entry, cx);
        }
        self.fail_pending_tools();
        let built = std::mem::replace(&mut self.items, items);
        self.tool_items = tools;
        self.stream_items = stream;
        built
    }

    /// Rows after the last log chunk (streamed or pushed since loading).
    fn live_items(&self) -> usize {
        let logged: usize = self
            .history
            .as_ref()
            .map_or(0, |h| h.chunks.iter().map(|c| c.items).sum());
        self.items.len().saturating_sub(logged)
    }

    fn thinking_key(&self, entry_id: &str, block: usize) -> (String, usize) {
        (format!("{}/{}", self.session_id, entry_id), block)
    }

    fn newest_thinking(&self) -> Option<usize> {
        let start = if self.history.as_ref().is_some_and(|h| h.thinking_after > 0) {
            self.items.len() - self.live_items()
        } else {
            0
        };
        self.items[start..]
            .iter()
            .rposition(|item| matches!(item, Item::Thinking { .. }))
            .map(|index| start + index)
    }

    fn compact_old_tools(&mut self) -> Option<Range<usize>> {
        if self.tool_compaction.is_empty() {
            return None;
        }
        let live = self.live_items();
        let logged = self.items.len() - live;
        let after = self.history.as_ref().map_or(0, |h| h.rows_after);
        let log_cutoff = logged.saturating_sub(RECENT_TOOL_ROWS.saturating_sub(after + live));
        let live_cutoff = self.items.len().saturating_sub(RECENT_TOOL_ROWS);
        let mut changed: Option<Range<usize>> = None;
        let oversized = |text: &str| text.chars().nth(MAX_TOOL_PAYLOAD_CHARS).is_some();
        for index in (0..log_cutoff).chain(logged..live_cutoff) {
            let item = &mut self.items[index];
            let Item::Tool(tool) = item else { continue };
            if !matches!(tool.status, ToolStatus::Done | ToolStatus::Failed)
                || !self
                    .tool_compaction
                    .contains(canonical_tool_name(&tool.name))
                || !(oversized(&tool.output)
                    || tool.diff.as_deref().is_some_and(oversized)
                    || oversized(&tool.args.to_string()))
            {
                continue;
            }
            *item = Item::CompactedTool {
                summary: tool_summary(&tool.name, &tool.args, &self.cwd),
                name: std::mem::take(&mut tool.name),
                failed: tool.status == ToolStatus::Failed,
            };
            changed.get_or_insert(index..index + 1).end = index + 1;
        }
        changed
    }

    fn compact_and_remeasure_tools(&mut self, cx: &mut Context<Self>) {
        if let Some(range) = self.compact_old_tools() {
            self.scroller
                .update(cx, |s, cx| s.remeasure_items(range, cx));
            cx.notify();
        }
    }

    fn schedule_slide(&mut self, cx: &mut Context<Self>) {
        if self.history.is_none() || self.slide_pending {
            return;
        }
        self.slide_pending = true;
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |this, cx| {
                this.slide_pending = false;
                this.slide(cx);
            });
        });
    }

    /// Read older entries when the top of the window is in view, or newer
    /// ones (dropped earlier) when the bottom is.
    fn slide(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.history else { return };
        let (top, at_end) = {
            let state = self.scroller.read(cx);
            (state.logical_scroll_top().item_ix, !state.is_scrolled_up())
        };
        if h.start > 0 && top < EDGE_ROWS {
            self.read_back(cx);
        } else if at_end && h.end < h.log.len() && self.live_items() == 0 {
            self.read_forward(cx);
        }
    }

    fn read_back(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.history else { return };
        let range = h.log.chunk_start(h.start, CHUNK_ENTRIES)..h.start;
        let Ok(entries) = h.log.read(range.clone()) else {
            self.history = None;
            return;
        };
        let rows = self.build_rows(&entries, cx);
        let added = rows.len();
        self.items.splice(0..0, rows);
        for index in self
            .stream_items
            .values_mut()
            .chain(self.tool_items.values_mut())
        {
            *index += added;
        }
        if let Some(h) = &mut self.history {
            h.start = range.start;
            h.chunks.push_front(Chunk {
                entries: range.len(),
                items: added,
            });
        }
        let compacted = self.compact_old_tools();
        self.scroller.update(cx, |scroller, cx| {
            scroller.prepend(added, cx);
            if let Some(range) = compacted {
                scroller.remeasure_items(range, cx);
            }
        });
        self.trim_tail(cx);
        cx.notify();
    }

    fn read_forward(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.history else { return };
        let range = h.end..h.log.chunk_end(h.end, CHUNK_ENTRIES);
        let Ok(entries) = h.log.read(range.clone()) else {
            self.history = None;
            return;
        };
        let rows = self.build_rows(&entries, cx);
        let added = rows.len();
        let thinking = rows
            .iter()
            .filter(|item| matches!(item, Item::Thinking { .. }))
            .count();
        self.items.extend(rows);
        if let Some(h) = &mut self.history {
            h.end = range.end;
            h.rows_after = h.rows_after.saturating_sub(added);
            h.thinking_after = h.thinking_after.saturating_sub(thinking);
            h.chunks.push_back(Chunk {
                entries: range.len(),
                items: added,
            });
        }
        let compacted = self.compact_old_tools();
        self.scroller.update(cx, |scroller, cx| {
            scroller.append(added, cx);
            if let Some(range) = compacted {
                scroller.remeasure_items(range, cx);
            }
        });
        self.trim_front(cx);
        cx.notify();
    }

    /// Drop the oldest slices while the window is over [`MAX_ITEMS`]
    /// (when reading at the bottom).
    fn trim_front(&mut self, cx: &mut Context<Self>) {
        while self.items.len() > MAX_ITEMS {
            let Some(h) = &mut self.history else { return };
            if h.chunks.len() < 2 && self.items.len() - h.chunks.front().map_or(0, |c| c.items) == 0
            {
                return;
            }
            let Some(chunk) = h.chunks.pop_front() else {
                return;
            };
            h.start += chunk.entries;
            let removed: Vec<Item> = self.items.drain(0..chunk.items).collect();
            self.forget_rows(&removed);
            let shift = chunk.items;
            self.stream_items.retain(|_, i| *i >= shift);
            self.tool_items.retain(|_, i| *i >= shift);
            for i in self
                .stream_items
                .values_mut()
                .chain(self.tool_items.values_mut())
            {
                *i -= shift;
            }
            self.scroller.update(cx, |s, cx| {
                s.splice(0..chunk.items, 0, cx);
            });
        }
    }

    /// Drop the newest slices while the window is over [`MAX_ITEMS`]
    /// (when reading at the top). Never drops live rows.
    fn trim_tail(&mut self, cx: &mut Context<Self>) {
        while self.items.len() > MAX_ITEMS && self.live_items() == 0 {
            let Some(h) = &mut self.history else { return };
            if h.chunks.len() < 2 {
                return;
            }
            let Some(chunk) = h.chunks.pop_back() else {
                return;
            };
            h.end -= chunk.entries;
            h.rows_after += chunk.items;
            let keep = self.items.len() - chunk.items;
            let removed: Vec<Item> = self.items.drain(keep..).collect();
            h.thinking_after += removed
                .iter()
                .filter(|item| matches!(item, Item::Thinking { .. }))
                .count();
            self.forget_rows(&removed);
            self.stream_items.retain(|_, i| *i < keep);
            self.tool_items.retain(|_, i| *i < keep);
            self.scroller.update(cx, |s, cx| {
                s.splice(keep..keep + chunk.items, 0, cx);
            });
        }
    }

    fn forget_rows(&mut self, rows: &[Item]) {
        for row in rows {
            if let Some(state) = row.text_state() {
                self.observers.remove(&state.entity_id());
            }
        }
    }

    /// Assign entry ids to user messages from the end (after a run, when
    /// the live user messages have been persisted).
    pub fn set_user_entry_ids(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let mut ids = ids.to_vec();
        for item in self.items.iter_mut().rev() {
            if let Item::User { entry_id, .. } = item {
                match ids.pop() {
                    Some(id) => *entry_id = Some(id),
                    None => break,
                }
            }
        }
        cx.notify();
    }

    pub fn apply_event(
        &mut self,
        event: &AgentEvent,
        assistant_entry_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, AgentEvent::AgentEnd { .. })
            && self.history.is_some()
            && self.live_items() > LIVE_LIMIT
        {
            cx.emit(TranscriptEvent::Reload);
        }
        match event {
            AgentEvent::AgentStart
            | AgentEvent::TurnStart
            | AgentEvent::Warning(_)
            | AgentEvent::QueueUpdate { .. }
            | AgentEvent::CompactionStart { .. }
            | AgentEvent::CompactionEnd { .. }
            | AgentEvent::RetryStart { .. }
            | AgentEvent::RetryEnd { .. } => {}
            AgentEvent::TurnEnd { .. } | AgentEvent::AgentEnd { .. } => {
                self.compact_and_remeasure_tools(cx);
            }
            AgentEvent::CustomMessageEnd(message) => {
                let before = self.items.len();
                self.push_harness(message, cx);
                let added = self.items.len() - before;
                if added > 0 {
                    self.appended(added, cx);
                    self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
                }
            }
            AgentEvent::AssistantStart => self.stream_items.clear(),
            AgentEvent::Stream(stream) => self.apply_stream(stream, cx),
            AgentEvent::MessageEnd(Message::User { content, .. }) => {
                self.push_user(content, None);
                self.appended(1, cx);
                self.compact_and_remeasure_tools(cx);
                self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
            }
            AgentEvent::MessageEnd(Message::Assistant(a)) => {
                self.finish_assistant(a, assistant_entry_id, cx)
            }
            AgentEvent::MessageEnd(Message::ToolResult(r)) => {
                self.apply_tool_result(r);
                self.changed(self.tool_items.get(&r.tool_call_id).copied(), cx);
            }
            AgentEvent::ToolStart(exec) => {
                let index = self.tool_items.get(&exec.id).copied();
                if let Some(Item::Tool(tool)) = index.and_then(|i| self.items.get_mut(i)) {
                    tool.status = ToolStatus::Running;
                    tool.args = exec.args.clone();
                }
                self.changed(index, cx);
            }
            AgentEvent::ToolProgress { id, output } => {
                let index = self.tool_items.get(id).copied();
                if let Some(Item::Tool(tool)) = index.and_then(|i| self.items.get_mut(i)) {
                    tool.output = output.clone();
                }
                self.changed(index, cx);
            }
        }
    }

    /// Harness messages: summaries, displayed custom messages, user bash.
    fn push_harness(&mut self, message: &AgentMessage, cx: &mut Context<Self>) {
        match message {
            AgentMessage::CompactionSummary(c) => {
                let state = self.markdown_state(&c.summary, cx);
                self.items.push(Item::Summary {
                    kind: SummaryKind::Compaction {
                        tokens_before: c.tokens_before,
                    },
                    state,
                    expanded: false,
                });
            }
            AgentMessage::BranchSummary(b) => {
                let state = self.markdown_state(&b.summary, cx);
                self.items.push(Item::Summary {
                    kind: SummaryKind::Branch,
                    state,
                    expanded: false,
                });
            }
            AgentMessage::Custom(c) if c.display => {
                let rendered = self.custom_renderer.as_ref().and_then(|r| r(c));
                let text = match rendered {
                    Some(lines) => card_markdown(&lines),
                    None => c.content.plain_text(),
                };
                let state = self.markdown_state(&text, cx);
                self.items.push(Item::Custom {
                    custom_type: c.custom_type.clone().into(),
                    state,
                });
            }
            AgentMessage::BashExecution(b) => self.items.push(Item::Bash(b.clone())),
            AgentMessage::Custom(_) | AgentMessage::Llm(_) => {}
        }
    }

    fn apply_stream(&mut self, event: &StreamEvent, cx: &mut Context<Self>) {
        match event {
            StreamEvent::BlockStart { index, block } => {
                let previous_thinking = if matches!(block, ContentBlock::Thinking { .. }) {
                    self.newest_thinking()
                        .filter(|&i| matches!(self.items[i], Item::Thinking { expanded: None, .. }))
                } else {
                    None
                };
                let item = match block {
                    ContentBlock::Text { text } => Item::Text(self.markdown_state(text, cx)),
                    ContentBlock::Thinking { thinking, .. } => Item::Thinking {
                        state: self.markdown_state(thinking, cx),
                        key: None,
                        expanded: None,
                        streaming: true,
                    },
                    ContentBlock::ToolCall {
                        id,
                        name,
                        arguments,
                    } => {
                        self.push_tool(id, name, arguments.clone());
                        self.stream_items.insert(*index, self.items.len() - 1);
                        self.appended(1, cx);
                        return;
                    }
                    ContentBlock::Image { data, mime_type } => assistant_image(data, mime_type),
                };
                self.items.push(item);
                self.stream_items.insert(*index, self.items.len() - 1);
                if let Some(previous) = previous_thinking {
                    self.changed(Some(previous), cx);
                }
                self.appended(1, cx);
            }
            StreamEvent::TextDelta { index, delta }
            | StreamEvent::ThinkingDelta { index, delta } => {
                let item_index = self.stream_items.get(index).copied();
                let state = match item_index.and_then(|i| self.items.get(i)) {
                    Some(Item::Text(state)) | Some(Item::Thinking { state, .. }) => state.clone(),
                    _ => return,
                };
                state.update(cx, |s, cx| s.push_str(delta, cx));
                self.changed(item_index, cx);
            }
            StreamEvent::ToolArgsDelta { .. } => {}
        }
    }

    fn finish_assistant(
        &mut self,
        message: &AssistantMessage,
        entry_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let before = self.items.len();
        for (index, block) in message.content.iter().enumerate() {
            let Some(&item_index) = self.stream_items.get(&index) else {
                continue;
            };
            let thinking_key = entry_id
                .filter(|_| matches!(block, ContentBlock::Thinking { .. }))
                .map(|id| self.thinking_key(id, index));
            match (self.items.get_mut(item_index), block) {
                (Some(Item::Text(state)), ContentBlock::Text { text }) => {
                    state.update(cx, |state, cx| state.set_text(text, cx));
                }
                (Some(Item::Tool(tool)), ContentBlock::ToolCall { arguments, .. }) => {
                    tool.args = arguments.clone()
                }
                (
                    Some(Item::Thinking {
                        streaming,
                        key,
                        expanded,
                        ..
                    }),
                    _,
                ) => {
                    *streaming = false;
                    if let Some(id) = thinking_key {
                        if let Some(expanded) = *expanded {
                            self.thinking_overrides.insert(id.clone(), expanded);
                        }
                        *key = Some(id);
                    }
                }
                _ => {}
            }
        }
        self.stream_items.clear();
        self.push_stop_notice(message);
        let added = self.items.len() - before;
        if added > 0 {
            self.appended(added, cx);
        }
        cx.notify();
    }

    fn push_stop_notice(&mut self, message: &AssistantMessage) {
        match message.stop_reason {
            StopReason::Error => self.items.push(Item::Error(
                message
                    .error_message
                    .clone()
                    .unwrap_or_else(|| "The request failed.".into())
                    .into(),
            )),
            StopReason::Aborted => self.items.push(Item::Notice("Stopped.".into())),
            StopReason::Length => {
                let empty =
                    message.text().trim().is_empty() && message.tool_calls().next().is_none();
                if empty {
                    self.items.push(Item::Notice(
                        "Response hit the output token limit while reasoning, before any answer. \
                         Raise maxOutputTokens in settings or lower the thinking level."
                            .into(),
                    ));
                } else {
                    self.items
                        .push(Item::Notice("Response hit the output token limit.".into()));
                }
            }
            StopReason::Stop | StopReason::ToolCall => {}
        }
    }

    fn push_user(&mut self, content: &UserContent, entry_id: Option<String>) {
        let images = match content {
            UserContent::Blocks(blocks) => blocks
                .iter()
                .filter(|b| matches!(b, ContentBlock::Image { .. }))
                .count(),
            UserContent::Text(_) => 0,
        };
        self.items.push(Item::User {
            text: content.plain_text().into(),
            images,
            entry_id,
        });
    }

    fn push_tool(&mut self, id: &str, name: &str, args: Value) {
        self.items.push(Item::Tool(ToolItem {
            name: name.to_string(),
            args,
            status: ToolStatus::Pending,
            output: String::new(),
            diff: None,
            images: 0,
            expanded: self.tools_expanded,
        }));
        self.tool_items.insert(id.to_string(), self.items.len() - 1);
    }

    fn apply_tool_result(&mut self, result: &ToolResultMessage) {
        let Some(&index) = self.tool_items.get(&result.tool_call_id) else {
            return;
        };
        let Some(Item::Tool(tool)) = self.items.get_mut(index) else {
            return;
        };
        tool.status = if result.is_error {
            ToolStatus::Failed
        } else {
            ToolStatus::Done
        };
        tool.output = result.text();
        tool.images = result
            .content
            .iter()
            .filter(|b| matches!(b, ContentBlock::Image { .. }))
            .count();
        tool.diff = result
            .details
            .as_ref()
            .and_then(|d| d.get("diff"))
            .and_then(Value::as_str)
            .filter(|d| !d.is_empty())
            .map(str::to_string);
        tool.expanded = result.is_error || self.tools_expanded;
    }

    fn markdown_state(&mut self, text: &str, cx: &mut Context<Self>) -> Entity<TextViewState> {
        let state = cx.new(|cx| TextViewState::markdown(text, cx).selectable(true));
        self.observe_text(&state, cx);
        state
    }

    /// Re-measure the row when its markdown finishes (re)parsing.
    fn observe_text(&mut self, state: &Entity<TextViewState>, cx: &mut Context<Self>) {
        let id = state.entity_id();
        let subscription = cx.observe(state, move |this, _, cx| {
            // Rows move when the window slides; find this one by its state.
            let index = this
                .items
                .iter()
                .rposition(|item| item.text_state().is_some_and(|s| s.entity_id() == id));
            this.changed(index, cx)
        });
        self.observers.insert(id, subscription);
    }

    fn appended(&mut self, count: usize, cx: &mut Context<Self>) {
        self.scroller.update(cx, |s, cx| {
            s.append(count, cx);
        });
        if self.items.len() > MAX_ITEMS + CHUNK_ENTRIES
            && self.scroller.read(cx).is_following_tail()
        {
            self.trim_front(cx);
        }
        cx.notify();
    }

    fn changed(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        if let Some(i) = index.filter(|i| *i < self.items.len()) {
            self.scroller.update(cx, |s, cx| {
                s.remeasure_items(i..i + 1, cx);
            });
        }
        cx.notify();
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let newest = self.newest_thinking() == Some(index);
        match self.items.get_mut(index) {
            Some(Item::Tool(tool)) => tool.expanded = !tool.expanded,
            Some(Item::Thinking { key, expanded, .. }) => {
                let value = !expanded.unwrap_or(newest);
                *expanded = Some(value);
                if let Some(key) = key {
                    self.thinking_overrides.insert(key.clone(), value);
                }
            }
            Some(Item::Summary { expanded, .. }) => *expanded = !*expanded,
            _ => return,
        }
        self.changed(Some(index), cx);
    }

    fn save_image(&mut self, image: Arc<Image>, window: &mut Window, cx: &mut Context<Self>) {
        let suggested_name = format!("generated-image.{}", image.format.extension());
        let picked = cx.prompt_for_new_path(&self.cwd, Some(&suggested_name));
        cx.spawn_in(window, async move |this, cx| {
            let result = picked.await;
            let Ok(Ok(Some(path))) = result else {
                if let Ok(Err(err)) = result {
                    let _ = this.update_in(cx, |_, window, cx| {
                        window.push_notification(
                            Notification::error(format!("File picker unavailable: {err:#}")),
                            cx,
                        );
                    });
                }
                return;
            };
            let saved = cx
                .background_spawn(async move { save_new_image(&path, &image.bytes).map(|()| path) })
                .await;
            let _ = this.update_in(cx, |_, window, cx| match saved {
                Ok(path) => window.push_notification(
                    Notification::info(format!("Saved image to {}", path.display())),
                    cx,
                ),
                Err(err) => window.push_notification(
                    Notification::error(format!("Could not save image: {err}")),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn render_item(
        &mut self,
        index: usize,
        newest_thinking: Option<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let palette = QtPalette::get(cx);
        let body: AnyElement = match &self.items[index] {
            Item::User {
                text,
                images,
                entry_id,
            } => {
                let mut lines = v_flex().gap_0p5().text_sm();
                for line in text.split('\n') {
                    lines = lines.child(
                        div()
                            .min_h(px(18.))
                            .child(SharedString::from(line.to_string())),
                    );
                }
                let fork = entry_id.clone().map(|id| {
                    Button::new(("fork", index))
                        .icon(IconName::Undo2)
                        .xsmall()
                        .ghost()
                        .tooltip("Fork a new session from this message")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(TranscriptEvent::Fork(id.clone()))
                        }))
                });
                h_flex()
                    .group("user-message")
                    .w_full()
                    .justify_end()
                    .items_start()
                    .gap_1()
                    .when_some(fork, |el, fork| {
                        el.child(
                            div()
                                .invisible()
                                .group_hover("user-message", |s| s.visible())
                                .child(fork),
                        )
                    })
                    .child(
                        v_flex()
                            .max_w(relative(0.8))
                            .gap_1()
                            .px_4()
                            .py_2p5()
                            .rounded_2xl()
                            .bg(palette.user_bg)
                            .text_color(palette.user_fg)
                            .child(lines)
                            .when(*images > 0, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(format!("{images} image(s) attached")),
                                )
                            }),
                    )
                    .into_any_element()
            }
            Item::Text(state) => {
                let transcript = cx.entity().downgrade();
                div()
                    .w_full()
                    .text_sm()
                    .child(
                        TextView::new(state)
                            .selectable(true)
                            .style(flat_text(&theme))
                            .on_link_click(move |link, _, _, cx| {
                                if let Some((path, line)) = project_link(link) {
                                    let _ = transcript.update(cx, |_, cx| {
                                        cx.emit(TranscriptEvent::OpenFile { path, line });
                                    });
                                } else if ["http://", "https://", "mailto:"]
                                    .iter()
                                    .any(|scheme| link.starts_with(scheme))
                                {
                                    cx.open_url(link);
                                }
                            }),
                    )
                    .into_any_element()
            }
            Item::Image {
                image,
                aspect_ratio,
            } => {
                let image = Arc::clone(image);
                let attach = Arc::clone(&image);
                let copy = Arc::clone(&image);
                let save = Arc::clone(&image);
                let preview_width = (aspect_ratio * 440.).min(MAX_CONTENT_WIDTH);
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        h_flex().w_full().justify_center().child(
                            img(image)
                                .w(px(preview_width))
                                .max_w_full()
                                .aspect_ratio(*aspect_ratio)
                                .object_fit(ObjectFit::Contain),
                        ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_1()
                            .child(
                                Button::new(("attach-image", index))
                                    .label("Attach to prompt")
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(TranscriptEvent::AttachImage(Arc::clone(&attach)));
                                    })),
                            )
                            .child(
                                Button::new(("copy-image", index))
                                    .icon(IconName::Copy)
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Copy image")
                                    .on_click(cx.listener(move |_, _, window, cx| {
                                        copy_image(Arc::clone(&copy), window, cx)
                                    })),
                            )
                            .child(
                                Button::new(("save-image", index))
                                    .icon(IconName::ArrowDown)
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Save image…")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.save_image(Arc::clone(&save), window, cx)
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            Item::Thinking {
                state,
                expanded,
                streaming,
                ..
            } => {
                let hidden = self.hide_thinking;
                let expanded = expanded.unwrap_or(newest_thinking == Some(index)) && !hidden;
                let label: SharedString = match &self.hidden_thinking_label {
                    Some(custom) if hidden || !expanded => custom.clone(),
                    _ if *streaming || hidden => "Thinking…".into(),
                    _ => "Thought process".into(),
                };
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        h_flex()
                            .id(("thinking", index))
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .text_color(palette.thinking_text)
                            .when(!hidden, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.text_color(theme.foreground))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.toggle(index, cx)),
                                    )
                                    .child(
                                        Icon::new(if expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .xsmall(),
                                    )
                            })
                            .child(label),
                    )
                    .when(expanded, |el| {
                        el.child(
                            div()
                                .pl_5()
                                .text_xs()
                                .text_color(palette.thinking_text)
                                .child(
                                    TextView::new(state)
                                        .selectable(true)
                                        .style(flat_text(&theme)),
                                ),
                        )
                    })
                    .into_any_element()
            }
            Item::Tool(tool) => self.render_tool(tool, index, &theme, &palette, cx),
            Item::CompactedTool {
                name,
                summary,
                failed,
            } => h_flex()
                .w_full()
                .gap_2()
                .py_0p5()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if *failed {
                            palette.error
                        } else {
                            palette.tool_title
                        })
                        .child(name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_xs()
                        .child(summary.clone()),
                )
                .child(div().flex_none().text_xs().child("Details compacted"))
                .when(*failed, |row| {
                    row.child(
                        Icon::new(IconName::CircleX)
                            .xsmall()
                            .text_color(palette.error),
                    )
                })
                .into_any_element(),
            Item::Summary {
                kind,
                state,
                expanded,
            } => {
                let expanded = *expanded;
                let line = match kind {
                    SummaryKind::Compaction { tokens_before } => {
                        format!("Compacted from {} tokens", group_thousands(*tokens_before))
                    }
                    SummaryKind::Branch => "Branch summary".to_string(),
                };
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        quiet_row(("summary", index), &theme)
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx)))
                            .child(chevron(expanded))
                            .child(div().flex_1().min_w_0().child(line)),
                    )
                    .when(expanded, |el| {
                        el.child(
                            div()
                                .pl_5()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(
                                    TextView::new(state)
                                        .selectable(true)
                                        .style(flat_text(&theme)),
                                ),
                        )
                    })
                    .into_any_element()
            }
            Item::Custom { custom_type, state } => v_flex()
                .w_full()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.custom_label)
                        .child(custom_type.clone()),
                )
                .child(
                    div().text_sm().text_color(palette.custom_fg).child(
                        TextView::new(state)
                            .selectable(true)
                            .style(flat_text(&theme)),
                    ),
                )
                .into_any_element(),
            Item::Bash(bash) => {
                let mut status = Vec::new();
                if bash.cancelled {
                    status.push("(command cancelled)".to_string());
                } else if let Some(code) = bash.exit_code.filter(|c| *c != 0) {
                    status.push(format!("Command exited with code {code}"));
                }
                if bash.truncated
                    && let Some(path) = &bash.full_output_path
                {
                    status.push(format!("Output truncated. Full output: {path}"));
                }
                if bash.exclude_from_context {
                    status.push("not sent to the model".into());
                }
                render_bash(
                    &bash.command,
                    &bash.output,
                    &status,
                    false,
                    &theme,
                    &palette,
                )
            }
            Item::BashLive {
                command,
                exclude,
                output,
                ..
            } => {
                let mut status = vec!["Running… (Esc to cancel)".to_string()];
                if *exclude {
                    status.push("not sent to the model".into());
                }
                render_bash(command, output, &status, true, &theme, &palette)
            }
            Item::Card {
                title,
                state,
                error,
            } => v_flex()
                .w_full()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(if *error {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .child(
                            Icon::new(if *error {
                                IconName::TriangleAlert
                            } else {
                                IconName::Info
                            })
                            .xsmall(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(title.clone()),
                        ),
                )
                .child(
                    div().text_sm().child(
                        TextView::new(state)
                            .selectable(true)
                            .style(flat_text(&theme)),
                    ),
                )
                .into_any_element(),
            Item::Error(message) => h_flex()
                .w_full()
                .gap_2()
                .items_start()
                .text_sm()
                .text_color(theme.danger)
                .child(Icon::new(IconName::TriangleAlert).small())
                .child(div().flex_1().child(message.clone()))
                .into_any_element(),
            Item::Notice(text) => h_flex()
                .w_full()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text.clone())
                .into_any_element(),
        };
        let user = matches!(self.items[index], Item::User { .. });
        h_flex()
            .w_full()
            .justify_center()
            .px_6()
            .map(|el| if user { el.pt_5().pb_2() } else { el.py_1() })
            .child(div().w_full().max_w(px(MAX_CONTENT_WIDTH)).child(body))
            .into_any_element()
    }

    fn render_tool(
        &self,
        tool: &ToolItem,
        index: usize,
        theme: &component::Theme,
        palette: &QtPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = tool_summary(&tool.name, &tool.args, &self.cwd);
        let running = matches!(tool.status, ToolStatus::Pending | ToolStatus::Running);
        let failed = tool.status == ToolStatus::Failed;
        let show_body = tool.expanded || running || tool.diff.is_some() || failed;
        let status: AnyElement = match tool.status {
            ToolStatus::Pending | ToolStatus::Running => Spinner::new().xsmall().into_any_element(),
            ToolStatus::Done => div().into_any_element(),
            ToolStatus::Failed => Icon::new(IconName::CircleX)
                .xsmall()
                .text_color(palette.error)
                .into_any_element(),
        };
        let header = quiet_row(("tool", index), theme)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx)))
            .child(chevron(tool.expanded))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if failed {
                        palette.error
                    } else {
                        palette.tool_title
                    })
                    .child(tool.name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .child(summary),
            )
            .child(status);

        let body = if !show_body || (tool.output.trim().is_empty() && tool.diff.is_none()) {
            None
        } else if let Some(diff) = &tool.diff {
            Some(self.render_diff(diff, tool.expanded, theme, palette))
        } else {
            let tail = tool.name == "bash";
            let limit = if tool.expanded {
                EXPANDED_LINES
            } else {
                PREVIEW_LINES
            };
            Some(render_output(
                &tool.output,
                limit,
                tail,
                tool.images,
                theme,
                palette.tool_output,
            ))
        };

        v_flex()
            .w_full()
            .gap_1()
            .child(header)
            .children(body.map(|b| output_surface(theme).ml_5().child(b)))
            .into_any_element()
    }

    fn render_diff(
        &self,
        diff: &str,
        expanded: bool,
        theme: &component::Theme,
        palette: &QtPalette,
    ) -> AnyElement {
        let lines: Vec<&str> = diff
            .lines()
            .filter(|l| !l.starts_with("---") && !l.starts_with("+++"))
            .collect();
        let limit = if expanded { EXPANDED_LINES } else { 40 };
        let mut col = v_flex()
            .w_full()
            .py_1()
            .font_family(theme.mono_font_family.clone())
            .text_xs();
        for line in lines.iter().take(limit) {
            let (bg, fg) = if line.starts_with('+') {
                (palette.diff_added.opacity(0.14), theme.foreground)
            } else if line.starts_with('-') {
                (palette.diff_removed.opacity(0.14), theme.foreground)
            } else if line.starts_with("@@") {
                (theme.transparent, theme.info)
            } else {
                (theme.transparent, palette.diff_context)
            };
            col = col.child(
                div()
                    .w_full()
                    .px_3()
                    .bg(bg)
                    .text_color(fg)
                    .child(SharedString::from(line.to_string())),
            );
        }
        if lines.len() > limit {
            col = col.child(
                div()
                    .px_3()
                    .text_color(theme.muted_foreground)
                    .child(format!("… {} more lines", lines.len() - limit)),
            );
        }
        col.into_any_element()
    }
}

/// `12345` → `12,345` (Pi uses `toLocaleString()` for token counts).
pub fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn render_output(
    output: &str,
    limit: usize,
    tail: bool,
    images: usize,
    theme: &component::Theme,
    color: Hsla,
) -> AnyElement {
    let lines: Vec<&str> = output.lines().collect();
    let hidden = lines.len().saturating_sub(limit);
    let shown: &[&str] = if tail {
        &lines[hidden..]
    } else {
        &lines[..lines.len().min(limit)]
    };
    let mut col = v_flex()
        .w_full()
        .px_3()
        .py_1p5()
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .text_color(color);
    let more = |n: usize| {
        div()
            .italic()
            .child(format!("… {n} more lines (click header to expand)"))
    };
    if tail && hidden > 0 {
        col = col.child(more(hidden));
    }
    for line in shown {
        col = col.child(
            div()
                .min_h(px(16.))
                .child(SharedString::from(qt_core::util::shorten(line, 400))),
        );
    }
    if !tail && hidden > 0 {
        col = col.child(more(hidden));
    }
    if images > 0 {
        col = col.child(div().child(format!("[{images} image(s) returned]")));
    }
    col.into_any_element()
}

/// Card body: the output lines in a fenced block that no line can close.
pub fn card_markdown(lines: &[String]) -> String {
    let body = lines.join("\n");
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{body}\n{fence}")
}

fn render_bash(
    command: &str,
    output: &str,
    status: &[String],
    running: bool,
    theme: &component::Theme,
    palette: &QtPalette,
) -> AnyElement {
    let shown = match (output.is_empty(), running) {
        (false, _) => output,
        (true, true) => "",
        (true, false) => "(no output)",
    };
    v_flex()
        .w_full()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::SquareTerminal).xsmall())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(theme.mono_font_family.clone())
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(format!("$ {command}")),
                )
                .when(running, |el| el.child(Spinner::new().xsmall())),
        )
        .child(output_surface(theme).ml_5().child(render_output(
            shown,
            PREVIEW_LINES * 2,
            true,
            0,
            theme,
            palette.tool_output,
        )))
        .when(!status.is_empty(), |el| {
            el.child(
                div()
                    .ml_5()
                    .text_xs()
                    .text_color(palette.warning)
                    .child(status.join(" · ")),
            )
        })
        .into_any_element()
}

fn assistant_image(data: &str, mime_type: &str) -> Item {
    if let Some(format) = ImageFormat::from_mime_type(mime_type)
        && let Ok(bytes) = STANDARD.decode(data)
    {
        let aspect_ratio = qt_core::images::inspect(&bytes)
            .map(|metadata| {
                let (width, height) = metadata.display_dimensions();
                width as f32 / height.max(1) as f32
            })
            .filter(|ratio| ratio.is_finite() && *ratio > 0.)
            .unwrap_or(1.);
        return Item::Image {
            image: Arc::new(Image::from_bytes(format, bytes)),
            aspect_ratio,
        };
    }
    Item::Error("Could not display the assistant image.".into())
}

fn copy_image(image: Arc<Image>, window: &mut Window, cx: &mut Context<Transcript>) {
    // GPUI's Linux platform publishes text and a GPUI-specific clipboard item.
    // Other applications need a standard image MIME target.
    #[cfg(target_os = "linux")]
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_spawn(async move { copy_linux_image(&image.bytes) })
            .await;
        let _ = this.update_in(cx, |_, window, cx| match result {
            Ok(()) => {
                window.push_notification(Notification::info("Copied image to the clipboard"), cx)
            }
            Err(error) => window.push_notification(
                Notification::error(format!("Could not copy image: {error:#}")),
                cx,
            ),
        });
    })
    .detach();

    #[cfg(not(target_os = "linux"))]
    {
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
        window.push_notification(Notification::info("Copied image to the clipboard"), cx);
    }
}

#[cfg(target_os = "linux")]
fn copy_linux_image(bytes: &[u8]) -> anyhow::Result<()> {
    use std::sync::Mutex;

    // Retain ownership of the selection after the copy task returns.
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let image = image::load_from_memory(bytes)?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut clipboard = CLIPBOARD
        .lock()
        .map_err(|_| anyhow::anyhow!("Image clipboard is unavailable"))?;
    if clipboard.is_none() {
        *clipboard = Some(arboard::Clipboard::new()?);
    }
    if let Some(clipboard) = clipboard.as_mut() {
        clipboard.set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: image.into_raw().into(),
        })?;
    }
    Ok(())
}

/// Write only a newly-created file: a race or existing target is an error, never an overwrite.
fn save_new_image(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    if let Err(error) = file.write_all(bytes) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn project_link(target: &str) -> Option<(PathBuf, Option<u32>)> {
    let (path, line) = target
        .split_once("#L")
        .and_then(|(path, line)| {
            let line = line.split('-').next()?.parse::<u32>().ok()?;
            Some((path, Some(line)))
        })
        .or_else(|| {
            let (path, line) = target.rsplit_once(':')?;
            Some((path, Some(line.parse::<u32>().ok()?)))
        })
        .unwrap_or((target, None));
    if path.starts_with("file://") {
        let local = reqwest::Url::parse(path).ok()?.to_file_path().ok()?;
        return Some((local, line));
    }
    if path.is_empty()
        || path.starts_with("//")
        || path.contains('#')
        || path.contains('?')
        || (path.contains(':') && !Path::new(path).is_absolute())
    {
        return None;
    }
    Some((PathBuf::from(path), line))
}

/// A quiet, clickable one-line row (tool calls, summaries): muted text that
/// brightens on hover, no frame or fill.
fn quiet_row(id: impl Into<ElementId>, theme: &component::Theme) -> Stateful<Div> {
    h_flex()
        .id(id)
        .w_full()
        .gap_2()
        .items_center()
        .py_0p5()
        .text_sm()
        .text_color(theme.muted_foreground)
        .cursor_pointer()
        .hover(|s| s.text_color(theme.foreground))
}

fn chevron(expanded: bool) -> Icon {
    Icon::new(if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    })
    .xsmall()
}

/// Markdown without frames: code blocks sit on the same neutral surface as
/// tool output instead of a bordered box.
fn flat_text(theme: &component::Theme) -> TextViewStyle {
    TextViewStyle::default().code_block(
        StyleRefinement::default()
            .border_0()
            .rounded_lg()
            .bg(theme.muted.opacity(0.45)),
    )
}

/// The one neutral surface used for tool output, diffs and `!command`
/// output.
fn output_surface(theme: &component::Theme) -> Div {
    div()
        .rounded_lg()
        .bg(theme.muted.opacity(0.45))
        .overflow_hidden()
}

/// Short description of a tool call for its card header.
pub(crate) fn tool_summary(name: &str, args: &Value, cwd: &Path) -> SharedString {
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
    let path = |k: &str| {
        let p = s(k);
        Path::new(p)
            .strip_prefix(cwd)
            .map(|r| r.display().to_string())
            .unwrap_or_else(|_| p.to_string())
    };
    let text = match name {
        "bash" => format!("$ {}", s("command").lines().next().unwrap_or_default()),
        "read" => {
            let mut t = path("path");
            if let Some(o) = args.get("offset").and_then(Value::as_u64) {
                t.push_str(&format!(":{o}"));
            }
            t
        }
        "edit" => {
            let n = args
                .get("edits")
                .and_then(Value::as_array)
                .map_or(1, Vec::len);
            format!(
                "{} ({n} edit{})",
                path("path"),
                if n == 1 { "" } else { "s" }
            )
        }
        "write" => path("path"),
        "ls" => {
            let p = path("path");
            if p.is_empty() { ".".into() } else { p }
        }
        "grep" | "find" => {
            let p = path("path");
            if p.is_empty() {
                s("pattern").to_string()
            } else {
                format!("{} in {p}", s("pattern"))
            }
        }
        _ => match args {
            Value::Null => String::new(),
            other => other.to_string(),
        },
    };
    qt_core::util::shorten(&text, 200).into()
}

fn tool_compaction_setting(settings: &Settings) -> HashSet<String> {
    if let Some(tools) = settings
        .raw()
        .get("terminal")
        .and_then(|terminal| terminal.get("toolEntryCompactionEnabledTools"))
        .and_then(Value::as_array)
    {
        return tools
            .iter()
            .filter_map(Value::as_str)
            .map(|name| canonical_tool_name(name).to_owned())
            .collect();
    }
    DEFAULT_TOOL_COMPACTION
        .iter()
        .map(|&name| name.to_owned())
        .collect()
}

impl Render for Transcript {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let newest_thinking = self.newest_thinking();
        MessageScroller::new(
            "transcript",
            self.scroller.clone(),
            move |index, window, cx| {
                this.update(cx, |this, cx| {
                    if index < this.items.len() {
                        this.render_item(index, newest_thinking, window, cx)
                    } else {
                        div().into_any_element()
                    }
                })
                .unwrap_or_else(|_| div().into_any_element())
            },
        )
        .jump_button(true)
        // Rows space themselves (more air before a user turn).
        .with_row_style(StyleRefinement::default().pb(px(0.)))
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the gpui glob import would shadow `#[test]`.
    use super::{card_markdown, group_thousands, tool_summary};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn summaries_are_relative_and_compact() {
        let cwd = Path::new("/work");
        assert_eq!(
            tool_summary("read", &json!({"path": "/work/src/a.rs", "offset": 5}), cwd).as_ref(),
            "src/a.rs:5"
        );
        assert_eq!(
            tool_summary("bash", &json!({"command": "ls\nmore"}), cwd).as_ref(),
            "$ ls"
        );
        assert_eq!(
            tool_summary("edit", &json!({"path": "x", "edits": [{}, {}]}), cwd).as_ref(),
            "x (2 edits)"
        );
        assert_eq!(
            tool_summary("grep", &json!({"pattern": "fn", "path": "src"}), cwd).as_ref(),
            "fn in src"
        );
        assert_eq!(tool_summary("ls", &json!({}), cwd).as_ref(), ".");
    }

    #[test]
    fn card_fences_cannot_be_closed_by_output() {
        assert_eq!(
            card_markdown(&["a".into(), "b".into()]),
            "```text\na\nb\n```"
        );
        assert_eq!(
            card_markdown(&["```x```".into()]),
            "````text\n```x```\n````"
        );
    }

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000), "1,000");
        assert_eq!(group_thousands(123_456_789), "123,456,789");
    }
}
