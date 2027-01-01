//! Notebook records retain their original scope and unknown fields on edits.
use super::{Book, Files, Request, StoryEntry, scene_link};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub(super) struct Edit {
    collection: &'static str,
    index: usize,
    beat: Option<usize>,
    value: String,
}

impl Edit {
    pub(super) fn apply(self, original: &str) -> Result<String> {
        let mut data: Value = serde_json::from_str(original)?;
        let record = data
            .get_mut(self.collection)
            .and_then(Value::as_array_mut)
            .and_then(|a| a.get_mut(self.index))
            .context("Record no longer exists")?;
        ensure!(
            record.get("route_condition").is_none(),
            "Route-only records require route review"
        );
        match self.collection {
            "plans" => {
                ensure!(record.is_object(), "Invalid plan");
                record["text"] = self.value.into();
            }
            "arcs" => {
                let index = self.beat.context("Select a beat")?;
                let beat = record
                    .get_mut("beats")
                    .and_then(Value::as_array_mut)
                    .and_then(|a| a.get_mut(index))
                    .context("Beat no longer exists")?;
                ensure!(beat.is_object(), "Invalid beat");
                beat["text"] = self.value.into();
            }
            "threads" => {
                ensure!(record.is_object(), "Invalid thread");
                match self.value.as_str() {
                    "open" => {
                        record["state"] = "open".into();
                        record.as_object_mut().unwrap().remove("resolved_scene");
                    }
                    "resolved" => {
                        // Resolution uses the domain append operation to record its scene.
                        anyhow::bail!("Resolve the thread from its source scene.");
                    }
                    _ => anyhow::bail!("Invalid thread state"),
                }
            }
            _ => anyhow::bail!("Unknown notebook collection"),
        }
        Ok(serde_json::to_string_pretty(&data)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn editing_beat_preserves_route_and_other_records() -> Result<()> {
        let original = json!({
            "arcs": [{"title":"Escape", "route":"north", "beats":[
                {"scene":"s1", "text":"Before", "extra":42}
            ]}],
            "plans":[{"scene":"s2", "text":"Untouched"}]
        });
        let updated: Value = serde_json::from_str(
            &Edit {
                collection: "arcs",
                index: 0,
                beat: Some(0),
                value: "After".into(),
            }
            .apply(&original.to_string())?,
        )?;
        let mut expected = original;
        expected["arcs"][0]["beats"][0]["text"] = "After".into();
        assert_eq!(updated, expected);
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Panel {
    form: Option<Form>,
}

struct Form {
    kind: &'static str,
    title: String,
    text: String,
    edit: Option<(usize, Option<usize>)>,
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

impl Panel {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &mut Files,
        book: &Book,
        scene: &str,
        bible: &super::Bible,
        request: &mut Option<Request>,
    ) {
        let Ok(data) = serde_json::from_str::<Value>(bible.original()) else {
            return;
        };
        ui.collapsing("Plans, arcs and threads", |ui| {
            let has_scene = book.scenes.iter().any(|s| s.id == scene);
            if let Some(form) = &mut self.form {
                ui.strong(match (form.kind, form.edit.is_some()) {
                    ("plans", false) => "New scene plan",
                    ("arcs", false) => "Add global arc beat",
                    ("threads", false) => "Open global thread",
                    _ => "Edit notebook record",
                });
                if form.edit.is_none() {
                    ui.label("Title");
                    ui.text_edit_singleline(&mut form.title);
                }
                if form.kind != "threads" {
                    ui.label("Text");
                    ui.text_edit_multiline(&mut form.text);
                }
                ui.weak(format!("Current scene · {scene}"));
                let valid = form.edit.is_some() || (has_scene && !form.title.trim().is_empty());
                if ui.add_enabled(valid, egui::Button::new("Save")).clicked() {
                    *request = Some(if let Some((index, beat)) = form.edit {
                        Request::RecordEdit(Edit {
                            collection: form.kind,
                            index,
                            beat,
                            value: form.text.clone(),
                        })
                    } else {
                        let entry = match form.kind {
                            "plans" => StoryEntry::Plan {
                                title: form.title.clone(),
                                description: form.text.clone(),
                            },
                            "arcs" => StoryEntry::Beat {
                                title: form.title.clone(),
                                description: form.text.clone(),
                            },
                            _ => StoryEntry::Thread {
                                title: form.title.clone(),
                                state: "open".into(),
                            },
                        };
                        Request::Append(entry, scene.into())
                    });
                }
                if ui.small_button("Cancel").clicked() {
                    self.form = None;
                }
            } else {
                for (kind, title) in [
                    ("plans", "Scene plans"),
                    ("arcs", "Global arcs"),
                    ("threads", "Global threads"),
                ] {
                    ui.strong(title);
                    let create = match kind {
                        "plans" => "New scene plan",
                        "arcs" => "Add arc beat",
                        _ => "Open thread",
                    };
                    if ui
                        .add_enabled(has_scene, egui::Button::new(create).small())
                        .clicked()
                    {
                        self.form = Some(Form {
                            kind,
                            title: String::new(),
                            text: String::new(),
                            edit: None,
                        });
                    }
                    let Some(records) = data.get(kind).and_then(Value::as_array) else {
                        continue;
                    };
                    for (index, record) in records.iter().enumerate() {
                        ui.push_id((kind, index), |ui| {
                            ui.label(format!(
                                "{} · {}",
                                field(record, "title"),
                                field(record, "state")
                            ));
                            if let Some(route) = record.get("route_condition") {
                                ui.weak(format!("Route only · {route}"));
                            }
                            for key in ["scene", "opened_scene", "resolved_scene"] {
                                if !field(record, key).is_empty() {
                                    scene_link(ui, files, book, key, field(record, key));
                                }
                            }
                            if kind == "plans" {
                                ui.label(field(record, "text"));
                                if record.get("route_condition").is_none()
                                    && ui.small_button("Edit plan").clicked()
                                {
                                    self.form = Some(Form {
                                        kind,
                                        title: field(record, "title").into(),
                                        text: field(record, "text").into(),
                                        edit: Some((index, None)),
                                    });
                                }
                            } else if kind == "arcs" {
                                if let Some(beats) = record.get("beats").and_then(Value::as_array) {
                                    for (n, beat) in beats.iter().enumerate() {
                                        ui.push_id(n, |ui| {
                                            ui.label(field(beat, "text"));
                                            scene_link(
                                                ui,
                                                files,
                                                book,
                                                "Beat",
                                                field(beat, "scene"),
                                            );
                                            if record.get("route_condition").is_none()
                                                && ui.small_button("Edit beat").clicked()
                                            {
                                                self.form = Some(Form {
                                                    kind,
                                                    title: field(record, "title").into(),
                                                    text: field(beat, "text").into(),
                                                    edit: Some((index, Some(n))),
                                                });
                                            }
                                        });
                                    }
                                }
                                if record.get("route_condition").is_none()
                                    && ui
                                        .add_enabled(
                                            has_scene,
                                            egui::Button::new("Add beat").small(),
                                        )
                                        .clicked()
                                {
                                    self.form = Some(Form {
                                        kind,
                                        title: field(record, "title").into(),
                                        text: String::new(),
                                        edit: None,
                                    });
                                }
                            } else {
                                if record.get("route_condition").is_none()
                                    && field(record, "state") == "open"
                                    && ui
                                        .add_enabled(
                                            has_scene,
                                            egui::Button::new("Resolve here").small(),
                                        )
                                        .clicked()
                                {
                                    *request = Some(Request::Append(
                                        StoryEntry::Thread {
                                            title: field(record, "title").into(),
                                            state: "resolved".into(),
                                        },
                                        scene.into(),
                                    ));
                                }
                                if record.get("route_condition").is_none()
                                    && field(record, "state") == "resolved"
                                    && ui.small_button("Reopen").clicked()
                                {
                                    *request = Some(Request::RecordEdit(Edit {
                                        collection: kind,
                                        index,
                                        beat: None,
                                        value: "open".into(),
                                    }));
                                }
                            }
                        });
                    }
                }
            }
        });
    }
}
