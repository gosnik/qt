//! Read-only change review for the active local conversation.
use qt_core::{Conversation, message::Message};
use std::{
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub(crate) enum Action {
    Open(PathBuf, usize),
    Attach(String, String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Thread,
    Git,
}

#[derive(Clone)]
struct Patch {
    path: Option<PathBuf>,
    line: usize,
    text: String,
}

#[derive(Default)]
pub(crate) struct Panel {
    view: Option<View>,
    owner: Option<(String, PathBuf, Option<String>)>,
    pending: Option<async_channel::Receiver<Result<Vec<Patch>, String>>>,
    patches: Vec<Patch>,
    selected: usize,
    error: Option<String>,
}

fn relative(root: &Path, name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let path = if path.is_absolute() {
        path.strip_prefix(root).ok()?
    } else {
        path
    };
    (!path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_))))
        .then(|| path.to_owned())
}

fn sections(root: &Path, text: &str) -> Vec<Patch> {
    let mut starts: Vec<_> = text
        .match_indices("--- a/")
        .map(|(i, _)| i)
        .filter(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n')
        .collect();
    if starts.is_empty() {
        return Vec::new();
    }
    starts.push(text.len());
    starts
        .windows(2)
        .filter_map(|range| {
            let part = &text[range[0]..range[1]];
            let path = part.lines().next()?.strip_prefix("--- a/")?;
            let line = changed_line(part);
            Some(Patch {
                path: relative(root, path),
                line: line.max(1),
                text: part.chars().take(65536).collect(),
            })
        })
        .collect()
}

fn thread_patches(c: &Conversation) -> Vec<Patch> {
    let root = c.engine().cwd();
    let mut cursor = None;
    let mut result = Vec::new();
    for _ in 0..32 {
        let Some(page) = c.transcript_page(cursor.as_deref()) else {
            break;
        };
        let next = page.rows.first().map(|(id, _)| id.clone());
        for (_, message) in page.rows.iter().rev() {
            let Some(Message::ToolResult(tool)) = message.as_llm() else {
                continue;
            };
            if tool.is_error {
                continue;
            }
            if !matches!(tool.tool_name.as_str(), "edit" | "apply_patch") {
                continue;
            }
            let Some(details) = &tool.details else {
                continue;
            };
            let Some(diff) = details.get("diff").and_then(|v| v.as_str()) else {
                continue;
            };
            let parts = sections(root, diff);
            if !parts.is_empty() && (parts.len() > 1 || tool.tool_name == "apply_patch") {
                result.extend(parts);
                continue;
            }
            let path = details
                .get("path")
                .and_then(|v| v.as_str())
                .and_then(|p| relative(root, p));
            let line = details
                .get("firstChangedLine")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as usize;
            result.push(Patch {
                path,
                line: line.max(1),
                text: diff.chars().take(65536).collect(),
            });
        }
        if !page.older || next == cursor || next.is_none() {
            break;
        }
        cursor = next;
    }
    result
}

fn changed_line(text: &str) -> usize {
    let mut line = None;
    for row in text.lines() {
        if let Some((_, rest)) = row.strip_prefix("@@ -").and_then(|s| s.split_once(" +")) {
            line = rest
                .split([',', ' '])
                .next()
                .and_then(|n| n.parse::<usize>().ok());
        } else if let Some(n) = line.as_mut() {
            if row.starts_with('+') || row.starts_with('-') {
                return (*n).max(1);
            }
            if row.starts_with(' ') {
                *n += 1;
            }
        }
    }
    1
}

// Git quotes unusual paths using C escapes and octal bytes. Decode before
// checking project-relative components, so escaped traversal remains invalid.
fn git_path(raw: &str, prefix: &str) -> Option<String> {
    let bytes = if let Some(quoted) = raw.strip_prefix('"') {
        let quoted = quoted.strip_suffix('"')?;
        let mut out = Vec::new();
        let mut iter = quoted.bytes().peekable();
        while let Some(byte) = iter.next() {
            if byte != b'\\' {
                out.push(byte);
                continue;
            }
            let escaped = iter.next()?;
            out.push(match escaped {
                b'\\' | b'"' => escaped,
                b't' => b'\t',
                b'n' => b'\n',
                b'r' => b'\r',
                b'a' => 7,
                b'b' => 8,
                b'v' => 11,
                b'f' => 12,
                b'0'..=b'7' => {
                    let second = iter.next()?;
                    let third = iter.next()?;
                    if !(b'0'..=b'7').contains(&second) || !(b'0'..=b'7').contains(&third) {
                        return None;
                    }
                    let value = (u16::from(escaped - b'0') * 64)
                        + u16::from(second - b'0') * 8
                        + u16::from(third - b'0');
                    u8::try_from(value).ok()?
                }
                _ => return None,
            });
        }
        out
    } else {
        raw.as_bytes().to_vec()
    };
    String::from_utf8(bytes)
        .ok()?
        .strip_prefix(prefix)
        .map(str::to_owned)
}

fn git_patch_path(root: &Path, part: &str) -> Option<PathBuf> {
    let lines = || part.lines();
    lines()
        .find_map(|line| line.strip_prefix("+++ ").and_then(|p| git_path(p, "b/")))
        .or_else(|| {
            lines().find_map(|line| line.strip_prefix("--- ").and_then(|p| git_path(p, "a/")))
        })
        .and_then(|p| relative(root, &p))
}

fn git_patches(root: &Path) -> anyhow::Result<Vec<Patch>> {
    let text = qt_core::editor_git::working_tree_changes(root)?;
    let mut patches = Vec::new();
    let mut section = "";
    let mut current: Option<String> = None;
    let flush = |current: &mut Option<String>, section: &str, patches: &mut Vec<Patch>| {
        if let Some(part) = current.take() {
            let path = git_patch_path(root, &part);
            let line = changed_line(&part);
            patches.push(Patch {
                path,
                line,
                text: format!("## {section}\n{part}"),
            });
        }
    };
    for row in text.split_inclusive('\n') {
        if row.starts_with("## ") {
            flush(&mut current, section, &mut patches);
            section = row.trim().trim_start_matches("## ");
        } else if row.starts_with("diff --git ") {
            flush(&mut current, section, &mut patches);
            current = Some(row.to_owned());
        } else if let Some(part) = current.as_mut() {
            part.push_str(row);
        }
    }
    flush(&mut current, section, &mut patches);
    patches.push(Patch {
        path: None,
        line: 1,
        text,
    });
    Ok(patches)
}

fn patch_label(patch: &Patch, index: usize) -> String {
    let section = patch
        .text
        .lines()
        .next()
        .and_then(|s| s.strip_prefix("## "));
    match (&patch.path, section) {
        (Some(path), Some(section)) => format!("{section} · {}", path.display()),
        (Some(path), None) => path.display().to_string(),
        (None, _) => format!("Summary or patch {}", index + 1),
    }
}

impl Panel {
    fn load(&mut self, view: View, c: &Conversation) {
        self.view = Some(view);
        self.patches.clear();
        self.selected = 0;
        self.error = None;
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        let c = c.clone();
        let engine = c.engine().clone();
        engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || match view {
                View::Thread => Ok(thread_patches(&c)),
                View::Git => git_patches(c.engine().cwd()),
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| format!("{e:#}")));
            let _ = tx.send(result).await;
        });
    }

    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        c: &Conversation,
        request: Option<View>,
    ) -> Option<Action> {
        let engine = c.engine();
        if engine.ssh_workspace().is_some() || engine.workspace_profile().is_some() {
            *self = Self::default();
            return None;
        }
        let owner = (c.session_id(), engine.cwd().to_owned(), c.leaf_id());
        if self.owner.as_ref() != Some(&owner) {
            let same = self
                .owner
                .as_ref()
                .is_some_and(|old| old.0 == owner.0 && old.1 == owner.1);
            let view = self.view;
            *self = Self::default();
            self.owner = Some(owner);
            if same && let Some(view) = view {
                self.load(view, c);
            }
        }
        if let Some(view) = request {
            self.load(view, c);
        }
        self.view?;
        if ui.small_button("Close change review").clicked() {
            self.view = None;
            self.pending = None;
            return None;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(patches)) => {
                    self.patches = patches;
                    self.pending = None;
                }
                Ok(Err(error)) => {
                    self.error = Some(error);
                    self.pending = None;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.error = Some("Change reader stopped.".into());
                    self.pending = None;
                }
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    return None;
                }
            }
        }
        if ui.small_button("Refresh changes").clicked() {
            if let Some(view) = self.view {
                self.load(view, c);
            }
            return None;
        }
        ui.weak(if self.view == Some(View::Thread) {
            "Recorded edit and patch diffs · writes without a recorded diff, shell and external edits are excluded"
        } else {
            "Git changes across the project"
        });
        if let Some(error) = &self.error {
            ui.label(error);
        }
        if self.patches.is_empty() {
            ui.weak("No recorded changes.");
            return None;
        }
        egui::ComboBox::from_id_salt("change-patch")
            .selected_text(patch_label(&self.patches[self.selected], self.selected))
            .show_ui(ui, |ui| {
                for (index, patch) in self.patches.iter().enumerate() {
                    let label = patch_label(patch, index);
                    ui.selectable_value(&mut self.selected, index, label);
                }
            });
        let patch = &self.patches[self.selected];
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(path) = &patch.path
                && ui.small_button("Open file").clicked()
            {
                action = Some(Action::Open(path.clone(), patch.line));
            }
            if ui.small_button("Attach diff").clicked() {
                let label = patch
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Working tree".into());
                action = Some(Action::Attach(
                    format!("Diff · {label}"),
                    patch.text.clone(),
                ));
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("change-patch-text")
            .max_height(180.)
            .show(ui, |ui| {
                ui.monospace(&patch.text);
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_paths_decode_before_validation_and_prefer_rename_destination() {
        let root = Path::new("/project");
        let patch = r#"--- a/old.rs
+++ "b/caf\303\251.rs"
@@ -1 +1 @@
-old
+new
"#;
        assert_eq!(git_patch_path(root, patch), Some(PathBuf::from("café.rs")));
        assert_eq!(git_patch_path(root, r#"+++ "b/..\057outside""#), None);
        assert_eq!(changed_line("@@ -3,4 +3,4 @@\n context\n-old\n+new\n"), 4);
    }

    #[test]
    fn split_multi_file_patch_and_reject_escape() {
        let root = Path::new("/project");
        let patches = sections(
            root,
            "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -2 +2 @@\n-old\n+new\n--- a/../outside\n+++ b/../outside\n@@ -1 +1 @@\n-x\n+y\n",
        );
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0].path.as_deref(), Some(Path::new("src/a.rs")));
        assert_eq!(patches[0].line, 2);
        assert!(patches[1].path.is_none());
        assert!(!patches[0].text.contains("outside"));
    }
}
