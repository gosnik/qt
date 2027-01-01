//! Count rendered rows, including each assistant block and excluding the
//! result paired with a call. Only presentation changes, never session data.
use super::*;
use qt_core::tools::canonical_tool_name;
const RECENT: usize = 48;
const MAX_CHARS: usize = 240;
const DEFAULTS: &[&str] = &[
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

pub(super) fn visible(b: &ContentBlock) -> bool {
    match b {
        ContentBlock::Thinking { thinking, .. } => !thinking.trim().is_empty(),
        ContentBlock::Text { text } => !text.trim().is_empty(),
        _ => true,
    }
}

pub(super) fn count(messages: &[(String, AgentMessage)], paired: &HashSet<usize>) -> usize {
    messages
        .iter()
        .enumerate()
        .filter(|(i, _)| !paired.contains(i))
        .map(|(_, (_, m))| {
            m.as_assistant().map_or(1, |a| {
                a.content.iter().filter(|b| visible(b)).count()
                    + usize::from(a.error_message.is_some())
            })
        })
        .sum()
}

#[derive(Default)]
pub(super) struct Policy {
    names: HashSet<String>,
    remaining: usize,
}

impl Policy {
    pub(super) fn begin(&mut self, settings: &qt_core::config::Settings, rows: usize) {
        self.remaining = rows.saturating_sub(RECENT);
        self.names.clear();
        if self.remaining == 0 {
            return;
        }
        if let Some(tools) = settings
            .raw()
            .get("terminal")
            .and_then(|t| t.get("toolEntryCompactionEnabledTools"))
            .and_then(|v| v.as_array())
        {
            self.names.extend(
                tools
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|n| canonical_tool_name(n).to_owned()),
            );
        } else {
            self.names.extend(DEFAULTS.iter().map(|s| s.to_string()));
        }
    }

    pub(super) fn advance(&mut self) -> bool {
        let old = self.remaining > 0;
        self.remaining = self.remaining.saturating_sub(1);
        old
    }

    pub(super) fn enabled(&self, name: &str) -> bool {
        self.names.contains(canonical_tool_name(name))
    }
}

pub(super) fn oversized(
    args: Option<&serde_json::Value>,
    result: &ToolResultMessage,
    diff: Option<&str>,
) -> bool {
    let long = |s: &str| s.chars().nth(MAX_CHARS).is_some();
    diff.is_some_and(long)
        || result
            .content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .flat_map(str::chars)
            .nth(MAX_CHARS)
            .is_some()
        || args.is_some_and(|v| long(&v.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_older_rows_and_explicit_allowlist() {
        let mut policy = Policy::default();
        let mut settings = qt_core::config::Settings::default();
        policy.begin(&settings, 49);
        assert!(policy.advance() && policy.enabled("bash") && !policy.enabled("read"));
        assert!(!policy.advance());
        settings.raw_mut().insert(
            "terminal".into(),
            serde_json::json!({"toolEntryCompactionEnabledTools":[]}),
        );
        policy.begin(&settings, 50);
        assert!(policy.advance() && !policy.enabled("bash"));
        settings.raw_mut()["terminal"]["toolEntryCompactionEnabledTools"] =
            serde_json::json!(["read_text"]);
        policy.begin(&settings, 50);
        assert!(policy.advance() && policy.enabled("read") && !policy.enabled("bash"));
    }
}
