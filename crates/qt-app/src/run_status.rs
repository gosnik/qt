//! Pure text for the run controls: progress indicators, the message queue
//! and the goal status.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use qt_core::AgentEvent;
use qt_core::message::{ContentBlock, Message};
use qt_core::provider::StreamEvent;
use qt_runtime::qt_subagents::{SubagentProgress, parse_progress};

use qt_core::harness::CompactionReason;
use qt_core::harness::goals::{Goal, GoalStatus, format_elapsed};
use qt_core::harness::queue::QueueSnapshot;

/// A long-running harness activity shown above the composer.
#[derive(Debug, Clone, PartialEq)]
pub enum Activity {
    Compacting {
        reason: CompactionReason,
    },
    Retrying {
        attempt: u32,
        max_attempts: u32,
        until: Instant,
        error: String,
    },
}

impl Activity {
    /// Indicator text; `now` drives the retry countdown.
    pub fn text(&self, now: Instant) -> String {
        match self {
            Activity::Compacting { reason } => match reason {
                CompactionReason::Manual => "Compacting context… (Esc to cancel)".into(),
                CompactionReason::Threshold => "Auto-compacting context… (Esc to cancel)".into(),
                CompactionReason::Overflow => {
                    "Context overflow: compacting and retrying… (Esc to cancel)".into()
                }
            },
            Activity::Retrying {
                attempt,
                max_attempts,
                until,
                error,
            } => {
                let left = until.saturating_duration_since(now);
                let secs = left.as_secs() + u64::from(left.subsec_millis() > 0);
                format!(
                    "Retrying ({attempt}/{max_attempts}) in {secs}s… {}",
                    qt_core::util::shorten(error.lines().next().unwrap_or_default(), 160)
                )
            }
        }
    }

    pub fn retrying(attempt: u32, max_attempts: u32, delay_ms: u64, error: &str) -> Self {
        Activity::Retrying {
            attempt,
            max_attempts,
            until: Instant::now() + Duration::from_millis(delay_ms),
            error: error.to_string(),
        }
    }
}

/// Rows of the queue display: `(is_steering, text)`.
pub fn queue_rows(queue: &QueueSnapshot) -> Vec<(bool, String)> {
    queue
        .steering
        .iter()
        .map(|t| (true, t.clone()))
        .chain(queue.follow_up.iter().map(|t| (false, t.clone())))
        .collect()
}

/// Composer text after restoring the queue (Pi: queued messages first, then
/// the current draft, separated by blank lines).
pub fn dequeue_text(queue: &QueueSnapshot, draft: &str) -> String {
    let mut parts: Vec<&str> = queue
        .steering
        .iter()
        .chain(queue.follow_up.iter())
        .map(String::as_str)
        .filter(|t| !t.trim().is_empty())
        .collect();
    if !draft.trim().is_empty() {
        parts.push(draft);
    }
    parts.join("\n\n")
}

fn compact_tokens(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

/// One-line goal status for the status bar.
pub fn goal_line(goal: &Goal) -> String {
    let mut out = format!("Goal {}", goal.status.label());
    if goal.time_used_seconds > 0 {
        out.push_str(&format!(" · {}", format_elapsed(goal.time_used_seconds)));
    }
    match goal.token_budget {
        Some(b) => out.push_str(&format!(
            " · {}/{} tokens",
            compact_tokens(goal.tokens_used),
            compact_tokens(b)
        )),
        None if goal.tokens_used > 0 => {
            out.push_str(&format!(" · {} tokens", compact_tokens(goal.tokens_used)))
        }
        None => {}
    }
    out
}

/// Which goal controls apply to a status (archived `/goal` command hints).
pub fn goal_controls(status: GoalStatus) -> (bool, bool) {
    let can_pause = status == GoalStatus::Active;
    let can_resume = matches!(
        status,
        GoalStatus::Paused | GoalStatus::Blocked | GoalStatus::UsageLimited
    );
    (can_pause, can_resume)
}

/// Parse a token budget field: empty is none, otherwise a positive integer
/// with an optional `k`/`m` suffix.
pub fn parse_budget(text: &str) -> Result<Option<i64>, String> {
    let t = text.trim().to_lowercase().replace([',', '_'], "");
    if t.is_empty() {
        return Ok(None);
    }
    let (digits, scale) = match t.strip_suffix('k') {
        Some(d) => (d, 1_000.0),
        None => match t.strip_suffix('m') {
            Some(d) => (d, 1_000_000.0),
            None => (t.as_str(), 1.0),
        },
    };
    match digits.trim().parse::<f64>() {
        Ok(v) if v > 0.0 && v.is_finite() => Ok(Some((v * scale).round() as i64)),
        _ => Err(format!("Invalid token budget: {text}")),
    }
}

/// The assistant reply a run is streaming, mirrored from its events so a
/// thread brought back from the background can show the part it missed
/// (session files only hold finished messages).
#[derive(Debug, Default, Clone)]
pub struct PartialReply {
    blocks: BTreeMap<usize, ContentBlock>,
}

impl PartialReply {
    pub fn apply(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::AssistantStart
            | AgentEvent::MessageEnd(Message::Assistant(_))
            | AgentEvent::AgentEnd { .. } => self.blocks.clear(),
            AgentEvent::Stream(StreamEvent::BlockStart { index, block }) => {
                self.blocks.insert(*index, block.clone());
            }
            AgentEvent::Stream(StreamEvent::TextDelta { index, delta }) => {
                if let Some(ContentBlock::Text { text }) = self.blocks.get_mut(index) {
                    text.push_str(delta);
                }
            }
            AgentEvent::Stream(StreamEvent::ThinkingDelta { index, delta }) => {
                if let Some(ContentBlock::Thinking { thinking, .. }) = self.blocks.get_mut(index) {
                    thinking.push_str(delta);
                }
            }
            _ => {}
        }
    }

    /// Events that rebuild the reply so far in a freshly loaded transcript
    /// (empty when no reply is streaming).
    pub fn replay(&self) -> Vec<AgentEvent> {
        if self.blocks.is_empty() {
            return Vec::new();
        }
        std::iter::once(AgentEvent::AssistantStart)
            .chain(self.blocks.iter().map(|(index, block)| {
                AgentEvent::Stream(StreamEvent::BlockStart {
                    index: *index,
                    block: block.clone(),
                })
            }))
            .collect()
    }
}

/// What a thread's run is doing, for its sidebar row.
#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Working,
    Thinking,
    Writing,
    Tool {
        name: String,
        args: serde_json::Value,
    },
    Compacting,
    Retrying {
        attempt: u32,
        max_attempts: u32,
    },
}

/// The live status of one thread's run ("Thinking · 12s"), fed from the
/// same events as the transcript.
#[derive(Debug, Clone)]
pub struct ThreadActivity {
    started: Instant,
    phase: Phase,
    /// Children of the `subagent` calls in flight, by tool call id.
    subagents: BTreeMap<String, Vec<SubagentProgress>>,
}

impl Default for ThreadActivity {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl ThreadActivity {
    pub fn new(started: Instant) -> Self {
        Self {
            started,
            phase: Phase::Working,
            subagents: BTreeMap::new(),
        }
    }

    /// Children of the `subagent` calls in flight, in call order.
    pub fn subagents(&self) -> impl Iterator<Item = &SubagentProgress> {
        self.subagents.values().flatten()
    }

    /// Follow `event`; true when the shown phase or the subagent children
    /// changed.
    pub fn apply(&mut self, event: &AgentEvent) -> bool {
        match event {
            AgentEvent::ToolStart(tool) if tool.name == "subagent" => {
                self.subagents.insert(tool.id.clone(), Vec::new());
            }
            AgentEvent::ToolProgress { id, output } => {
                if let Some(children) = self.subagents.get_mut(id) {
                    let parsed = parse_progress(output);
                    if *children != parsed {
                        *children = parsed;
                        return true;
                    }
                }
                return false;
            }
            AgentEvent::MessageEnd(Message::ToolResult(result)) => {
                return self.subagents.remove(&result.tool_call_id).is_some();
            }
            AgentEvent::AgentEnd { .. } if !self.subagents.is_empty() => {
                self.subagents.clear();
                return true;
            }
            _ => {}
        }
        let next = match event {
            AgentEvent::AgentStart | AgentEvent::TurnStart | AgentEvent::AssistantStart => {
                Phase::Working
            }
            AgentEvent::Stream(StreamEvent::BlockStart { block, .. }) => match block {
                ContentBlock::Thinking { .. } => Phase::Thinking,
                ContentBlock::Text { .. } => Phase::Writing,
                _ => return false,
            },
            AgentEvent::Stream(StreamEvent::ThinkingDelta { .. }) => Phase::Thinking,
            AgentEvent::Stream(StreamEvent::TextDelta { .. }) => Phase::Writing,
            AgentEvent::ToolStart(tool) => Phase::Tool {
                name: tool.name.clone(),
                args: tool.args.clone(),
            },
            AgentEvent::CompactionStart { .. } => Phase::Compacting,
            AgentEvent::CompactionEnd { .. } | AgentEvent::RetryEnd { .. } => Phase::Working,
            AgentEvent::RetryStart {
                attempt,
                max_attempts,
                ..
            } => Phase::Retrying {
                attempt: *attempt,
                max_attempts: *max_attempts,
            },
            _ => return false,
        };
        if next == self.phase {
            return false;
        }
        self.phase = next;
        true
    }

    /// Row text, for example "Running $ cargo test · 1m"; tool paths are
    /// shown relative to `cwd`.
    pub fn label(&self, now: Instant, cwd: &std::path::Path) -> String {
        let what = match &self.phase {
            Phase::Working => "Working".to_string(),
            Phase::Thinking => "Thinking".to_string(),
            Phase::Writing => "Writing".to_string(),
            Phase::Tool { name, args } => {
                let summary = crate::transcript::tool_summary(name, args, cwd);
                let verb = match name.as_str() {
                    "bash" => "Running",
                    "read" => "Reading",
                    "edit" | "apply_patch" => "Editing",
                    "write" | "append" => "Writing",
                    "grep" | "find" | "ls" => "Searching",
                    _ => "",
                };
                if name == "subagent" {
                    return format!(
                        "Delegating · {}",
                        format_elapsed(now.saturating_duration_since(self.started).as_secs() as i64)
                    );
                }
                match (verb, summary.is_empty() || name == "apply_patch") {
                    ("", _) => format!("Using {name}"),
                    (verb, true) => verb.to_string(),
                    (verb, false) => format!("{verb} {summary}"),
                }
            }
            Phase::Compacting => "Compacting".to_string(),
            Phase::Retrying {
                attempt,
                max_attempts,
            } => format!("Retrying ({attempt}/{max_attempts})"),
        };
        let elapsed = now.saturating_duration_since(self.started).as_secs() as i64;
        format!("{what} · {}", format_elapsed(elapsed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_activity_follows_the_run() {
        use qt_core::agent::ToolExecution;
        let start = Instant::now();
        let cwd = std::path::Path::new("/work");
        let mut a = ThreadActivity::new(start);
        assert_eq!(a.label(start, cwd), "Working · 0s");
        assert!(a.apply(&AgentEvent::Stream(StreamEvent::BlockStart {
            index: 0,
            block: ContentBlock::Thinking {
                thinking: String::new(),
                signature: None,
                redacted: false,
            },
        })));
        // Deltas of the same kind change nothing.
        assert!(!a.apply(&AgentEvent::Stream(StreamEvent::ThinkingDelta {
            index: 0,
            delta: "x".into(),
        })));
        assert_eq!(
            a.label(start + Duration::from_secs(75), cwd),
            "Thinking · 1m"
        );
        assert!(a.apply(&AgentEvent::ToolStart(ToolExecution {
            id: "1".into(),
            name: "bash".into(),
            args: serde_json::json!({"command": "cargo test\necho done"}),
        })));
        assert_eq!(a.label(start, cwd), "Running $ cargo test · 0s");
        a.apply(&AgentEvent::ToolStart(ToolExecution {
            id: "2".into(),
            name: "read".into(),
            args: serde_json::json!({"path": "/work/src/main.rs"}),
        }));
        assert_eq!(a.label(start, cwd), "Reading src/main.rs · 0s");
        a.apply(&AgentEvent::ToolStart(ToolExecution {
            id: "3".into(),
            name: "web_search".into(),
            args: serde_json::json!({"query": "q"}),
        }));
        assert_eq!(a.label(start, cwd), "Using web_search · 0s");
        a.apply(&AgentEvent::RetryStart {
            attempt: 2,
            max_attempts: 3,
            delay_ms: 10,
            error: "busy".into(),
        });
        assert_eq!(a.label(start, cwd), "Retrying (2/3) · 0s");

        // A subagent call's children follow its progress until its result.
        a.apply(&AgentEvent::ToolStart(ToolExecution {
            id: "s".into(),
            name: "subagent".into(),
            args: serde_json::json!({"tasks": []}),
        }));
        assert_eq!(a.label(start, cwd), "Delegating · 0s");
        assert!(a.apply(&AgentEvent::ToolProgress {
            id: "s".into(),
            output: "1. scout [running]\n  reading files\n2. planner [pending]".into(),
        }));
        let agents: Vec<_> = a.subagents().map(|c| c.agent.clone()).collect();
        assert_eq!(agents, ["scout", "planner"]);
        assert_eq!(a.subagents().next().unwrap().detail, "reading files");
        // Progress of other tools is not read.
        assert!(!a.apply(&AgentEvent::ToolProgress {
            id: "other".into(),
            output: "x [running]".into(),
        }));
        assert!(a.apply(&AgentEvent::MessageEnd(Message::ToolResult(
            qt_core::message::ToolResultMessage {
                tool_call_id: "s".into(),
                ..Default::default()
            }
        ))));
        assert_eq!(a.subagents().count(), 0);
    }

    #[test]
    fn partial_reply_mirrors_the_streaming_message() {
        let mut p = PartialReply::default();
        assert!(p.replay().is_empty());
        p.apply(&AgentEvent::AssistantStart);
        p.apply(&AgentEvent::Stream(StreamEvent::BlockStart {
            index: 0,
            block: ContentBlock::text("Hel"),
        }));
        p.apply(&AgentEvent::Stream(StreamEvent::TextDelta {
            index: 0,
            delta: "lo".into(),
        }));
        // A delta for a block that never started is ignored.
        p.apply(&AgentEvent::Stream(StreamEvent::TextDelta {
            index: 3,
            delta: "x".into(),
        }));
        let replay = p.replay();
        assert_eq!(replay.len(), 2);
        match &replay[1] {
            AgentEvent::Stream(StreamEvent::BlockStart { index: 0, block }) => {
                assert_eq!(block, &ContentBlock::text("Hello"))
            }
            other => panic!("unexpected {other:?}"),
        }
        p.apply(&AgentEvent::MessageEnd(Message::Assistant(
            Default::default(),
        )));
        assert!(p.replay().is_empty());
    }

    #[test]
    fn activity_text() {
        let now = Instant::now();
        let a = Activity::Retrying {
            attempt: 1,
            max_attempts: 3,
            until: now + Duration::from_millis(1_500),
            error: "429 rate limited\nmore".into(),
        };
        assert_eq!(a.text(now), "Retrying (1/3) in 2s… 429 rate limited");
        assert_eq!(
            Activity::Compacting {
                reason: CompactionReason::Manual
            }
            .text(now),
            "Compacting context… (Esc to cancel)"
        );
    }

    #[test]
    fn queue_and_dequeue() {
        let q = QueueSnapshot {
            steering: vec!["a".into()],
            follow_up: vec!["b".into(), " ".into()],
        };
        assert_eq!(
            queue_rows(&q),
            [
                (true, "a".to_string()),
                (false, "b".into()),
                (false, " ".into())
            ]
        );
        assert_eq!(dequeue_text(&q, "draft"), "a\n\nb\n\ndraft");
        assert_eq!(dequeue_text(&q, "  "), "a\n\nb");
    }

    #[test]
    fn goal_text_and_controls() {
        let mut g = Goal::new("ship it", Some(50_000));
        g.tokens_used = 12_300;
        g.time_used_seconds = 300;
        assert_eq!(goal_line(&g), "Goal active · 5m · 12.3k/50.0k tokens");
        assert_eq!(goal_controls(GoalStatus::Active), (true, false));
        assert_eq!(goal_controls(GoalStatus::Paused), (false, true));
        assert_eq!(goal_controls(GoalStatus::Complete), (false, false));
        assert_eq!(parse_budget(""), Ok(None));
        assert_eq!(parse_budget("50k"), Ok(Some(50_000)));
        assert_eq!(parse_budget("1.5m"), Ok(Some(1_500_000)));
        assert_eq!(parse_budget("2,000"), Ok(Some(2_000)));
        assert!(parse_budget("-3").is_err());
        assert!(parse_budget("abc").is_err());
    }
}
