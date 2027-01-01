//! Explicit, asynchronous editing of the unsent composer.
use super::*;

#[derive(Default)]
pub(super) struct ExternalEditor {
    pub(super) pending: Option<(String, crate::wake::Inbox<anyhow::Result<Option<String>>>)>,
    pub(super) conflict: Option<String>,
}

fn command(visual: Option<&str>, editor: Option<&str>) -> Option<Vec<String>> {
    let value = visual
        .filter(|s| !s.trim().is_empty())
        .or_else(|| editor.filter(|s| !s.trim().is_empty()))?;
    let parts: Vec<_> = value.split_whitespace().map(str::to_owned).collect();
    (!parts.is_empty()).then_some(parts)
}

fn edit(command: &[String], draft: &str) -> anyhow::Result<Option<String>> {
    use std::io::Write;
    let (program, args) = command
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("No editor configured"))?;
    // NamedTempFile creates a private file and removes it on every exit path.
    let mut file = tempfile::Builder::new()
        .prefix("qt-prompt-")
        .suffix(".md")
        .tempfile()?;
    file.write_all(draft.as_bytes())?;
    file.flush()?;
    let status = std::process::Command::new(program)
        .args(args)
        .arg(file.path())
        .status()
        .map_err(|e| anyhow::anyhow!("Failed to run {program}: {e}"))?;
    if !status.success() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(file.path())?;
    // Match the previous desktop's removal of one editor-added newline.
    Ok(Some(text.strip_suffix('\n').unwrap_or(&text).to_owned()))
}

impl ExternalEditor {
    pub(super) fn needs_first_poll(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|(_, rx)| rx.needs_first_poll())
    }
}

impl Chat {
    pub(crate) fn start_external_editor(&mut self) {
        if self.external.pending.is_some() || self.external.conflict.is_some() {
            self.notice = Some("Finish the current external edit first.".into());
            return;
        }
        let visual = std::env::var("VISUAL").ok();
        let editor = std::env::var("EDITOR").ok();
        let Some(command) = command(visual.as_deref(), editor.as_deref()) else {
            self.notice = Some("No editor configured. Set VISUAL or EDITOR.".into());
            return;
        };
        let draft = self.draft.clone();
        let input = draft.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.external.pending = Some((draft, rx.into()));
        std::thread::spawn(move || {
            let _ = tx.send_blocking(edit(&command, &input));
        });
        self.notice = Some("External editor opened. Close it to return the draft.".into());
    }

    pub(super) fn poll_external_editor(&mut self, wake: &std::task::Waker) {
        let Some((original, rx)) = self.external.pending.as_mut() else {
            return;
        };
        match rx.poll(wake) {
            Ok(result) => {
                let unchanged = *original == self.draft;
                self.external.pending = None;
                match result {
                    Ok(Some(text)) if unchanged => {
                        self.draft = text;
                        self.focus_composer = true;
                        self.notice = Some("External edit returned to the draft.".into());
                    }
                    Ok(Some(text)) => {
                        self.external.conflict = Some(text);
                        self.notice = Some("The draft changed while the editor was open. Review the external edit before applying it.".into());
                    }
                    Ok(None) => {
                        self.notice = Some(
                            "External editor cancelled or exited unsuccessfully. Draft unchanged."
                                .into(),
                        )
                    }
                    Err(e) => self.notice = Some(format!("External editor failed: {e:#}")),
                }
            }
            Err(async_channel::TryRecvError::Closed) => {
                self.external.pending = None;
                self.notice = Some("External editor stopped. Draft unchanged.".into());
            }
            Err(async_channel::TryRecvError::Empty) => {}
        }
    }

    pub(super) fn external_editor_available(&self) -> bool {
        self.external.pending.is_none() && self.external.conflict.is_none()
    }

    pub(super) fn external_editor_ui(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.external.conflict.as_ref() {
            let mut replace = false;
            let mut discard = false;
            egui::Window::new("Review external edit")
                .id(egui::Id::new((
                    "external-edit",
                    self.conversation.session_id(),
                )))
                .default_width(480.)
                .show(ctx, |ui| {
                    ui.label("The draft changed while the editor was open.");
                    egui::ScrollArea::vertical()
                        .max_height(300.)
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(text).selectable(true));
                        });
                    ui.horizontal_wrapped(|ui| {
                        replace = ui.button("Replace draft with external edit").clicked();
                        discard = ui.button("Discard external edit").clicked();
                    });
                });
            if replace {
                self.draft = self.external.conflict.take().unwrap_or_default();
                self.focus_composer = true;
            } else if discard {
                self.external.conflict = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_visual_then_editor() {
        assert_eq!(
            command(Some("  "), Some("editor -w")),
            Some(vec!["editor".into(), "-w".into()])
        );
        assert_eq!(
            command(Some("visual"), Some("editor")),
            Some(vec!["visual".into()])
        );
        assert!(command(None, None).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn private_editor_round_trip_and_failure() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("editor");
        std::fs::write(
            &script,
            r#"#!/bin/sh
[ "$(stat -c %a "$1")" = 600 ] || exit 2
printf 'edited\n' > "$1"
printf '%s' "$1" > "$(dirname "$0")/path"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let cmd = vec![script.to_string_lossy().into_owned()];
        assert_eq!(edit(&cmd, "original").unwrap(), Some("edited".into()));
        let path = std::fs::read_to_string(dir.path().join("path")).unwrap();
        assert!(!std::path::Path::new(&path).exists());
        assert_eq!(edit(&["/bin/false".into()], "original").unwrap(), None);
        assert!(edit(&["/no/such/editor".into()], "original").is_err());
    }
}
