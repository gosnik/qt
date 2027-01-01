//! Local file chooser for session import and export.
use std::path::PathBuf;

fn resolve_path(dir: &std::path::Path, text: &str) -> Option<PathBuf> {
    if text.trim().is_empty() {
        return None;
    }
    let path = PathBuf::from(text);
    Some(if path.is_absolute() {
        path
    } else {
        dir.join(path)
    })
}

type Listing = Result<Vec<(PathBuf, bool)>, String>;

pub(in crate::chat) struct Picker {
    pub(super) import: bool,
    dir: PathBuf,
    path: String,
    entries: Vec<(PathBuf, bool)>,
    listing: Option<async_channel::Receiver<Listing>>,
    error: Option<String>,
}

impl Picker {
    pub(super) fn new(import: bool, dir: PathBuf) -> Self {
        let mut picker = Self {
            import,
            path: if import {
                String::new()
            } else {
                "session.html".into()
            },
            dir,
            entries: Vec::new(),
            listing: None,
            error: None,
        };
        picker.list();
        picker
    }

    fn list(&mut self) {
        let dir = self.dir.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.listing = Some(rx);
        self.entries.clear();
        self.error = None;
        std::thread::spawn(move || {
            let result = (|| -> std::io::Result<_> {
                let mut entries = Vec::new();
                for entry in std::fs::read_dir(dir)? {
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    if kind.is_dir() || kind.is_file() {
                        entries.push((entry.path(), kind.is_dir()));
                    }
                }
                entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                Ok(entries)
            })()
            .map_err(|e| e.to_string());
            let _ = tx.send_blocking(result);
        });
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Option<PathBuf> {
        if let Some(rx) = &self.listing {
            match rx.try_recv() {
                Ok(result) => {
                    match result {
                        Ok(entries) => self.entries = entries,
                        Err(error) => self.error = Some(error),
                    }
                    self.listing = None;
                }
                Err(async_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(_) => {
                    self.listing = None;
                    self.error = Some("Directory reader stopped".into());
                }
            }
        }
        ui.heading(if self.import {
            "Import session"
        } else {
            "Export session"
        });
        ui.label(self.dir.display().to_string());
        if ui.button("Parent folder").clicked()
            && let Some(parent) = self.dir.parent()
        {
            self.dir = parent.to_owned();
            if self.import {
                self.path.clear();
            }
            self.list();
        }
        if let Some(error) = &self.error {
            ui.label(error);
        }
        let selected = resolve_path(&self.dir, &self.path);
        egui::ScrollArea::vertical()
            .max_height(240.)
            .show(ui, |ui| {
                let mut next = None;
                for (path, is_dir) in &self.entries {
                    if !is_dir && self.import && path.extension().is_none_or(|e| e != "jsonl") {
                        continue;
                    }
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    if ui
                        .selectable_label(
                            selected.as_deref() == Some(path.as_path()),
                            format!("{} {name}", if *is_dir { "▸" } else { " " }),
                        )
                        .clicked()
                    {
                        if *is_dir {
                            next = Some(path.clone());
                        } else {
                            self.path = name.into_owned();
                        }
                    }
                }
                if let Some(dir) = next {
                    self.dir = dir;
                    if self.import {
                        self.path.clear();
                    }
                    self.list();
                }
            });
        ui.label("File path");
        let edit = ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(f32::INFINITY));
        let path = resolve_path(&self.dir, &self.path);
        let valid = path
            .as_ref()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                if self.import {
                    ext == "jsonl"
                } else {
                    ext == "html" || ext == "jsonl"
                }
            });
        let enter = edit.lost_focus()
            && valid
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if enter
            || ui
                .button(if self.import { "Import" } else { "Export" })
                .clicked()
        {
            return path;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_path;
    use std::path::Path;

    #[test]
    fn chooser_resolves_relative_and_absolute_paths_without_inventing_empty_names() {
        let root = Path::new("/project");
        assert_eq!(
            resolve_path(root, "draft.jsonl"),
            Some(root.join("draft.jsonl"))
        );
        let absolute = root.join("other").join("draft.html");
        assert_eq!(
            resolve_path(root, absolute.to_str().unwrap()),
            Some(absolute)
        );
        assert_eq!(resolve_path(root, "  "), None);
    }
}
