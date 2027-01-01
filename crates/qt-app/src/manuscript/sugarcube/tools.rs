//! Authoring actions affect the in-memory Twee draft. The map is rebuilt on
//! the worker before any structural change becomes visible.
use super::*;
use qt_novel::PassageEdit;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Create,
    Connect,
    Properties,
}

#[derive(Default)]
pub(super) struct Tools {
    mode: Option<Mode>,
    id: String,
    name: String,
    label: String,
    target: String,
    tags: String,
    x: i32,
    y: i32,
}

impl Tools {
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, draft: &Draft) -> Option<PassageEdit> {
        let passages = draft.source.passages();
        let p = &passages[draft.selected];
        if self.id != p.id {
            *self = Self::default();
            self.id = p.id.clone();
        }
        let format = draft.source.format();
        let playable = p.is_playable_for(format) && !p.is_script();
        let tagged_init =
            format == TwineFormat::SugarCube2373 && p.tags.iter().any(|tag| tag == "init");
        let available = |mode| match mode {
            Mode::Create => true,
            Mode::Connect => playable,
            Mode::Properties => playable || tagged_init,
        };
        self.mode = self.mode.filter(|m| available(*m));
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            for (mode, title) in [
                (Mode::Create, "New passage"),
                (Mode::Connect, "Add choice…"),
                (Mode::Properties, "Properties"),
            ] {
                if !available(mode) {
                    continue;
                }
                if ui
                    .selectable_label(self.mode == Some(mode), title)
                    .clicked()
                {
                    if self.mode == Some(mode) {
                        self.mode = None;
                        continue;
                    }
                    self.mode = Some(mode);
                    self.name = if mode == Mode::Create {
                        String::new()
                    } else {
                        p.name.clone()
                    };
                    self.target = passages
                        .iter()
                        .find(|q| q.is_playable_for(format) && !q.is_script() && q.id != p.id)
                        .unwrap_or(p)
                        .name
                        .clone();
                    self.tags = p.tags.join(" ");
                    let (x, y) = p.metadata["position"]
                        .as_str()
                        .and_then(|s| s.split_once(','))
                        .and_then(|(x, y)| {
                            Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
                        })
                        .unwrap_or((0, 0));
                    self.x = if mode == Mode::Create {
                        x.saturating_add(150)
                    } else {
                        x
                    };
                    self.y = y;
                }
            }
        });
        let mode = self.mode?;
        let name = p.name.clone();
        ui.group(|ui| {
            if mode == Mode::Connect {
                ui.strong(format!("Choice from {name}"));
                ui.label("Destination passage");
                egui::ComboBox::from_id_salt("destination")
                    .selected_text(&self.target)
                    .show_ui(ui, |ui| {
                        for q in passages.iter().filter(|q| q.is_playable_for(format) && !q.is_script()) {
                            ui.selectable_value(&mut self.target, q.name.clone(), &q.name);
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut self.label)
                        .hint_text("Choice text")
                        .desired_width(f32::INFINITY),
                );
                if ui.button("Add choice").clicked() {
                    edit = Some(PassageEdit::Connect {
                        from: name,
                        to: self.target.clone(),
                        label: self.label.clone(),
                    });
                }
                return;
            }
            if mode == Mode::Create || playable {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("Passage name")
                        .desired_width(f32::INFINITY),
                );
            }
            if mode == Mode::Properties {
                if draft.source.format()==TwineFormat::Harlowe339{
                    ui.weak("Inspect references before renaming. Only recognized literal targets change. Review computed links and scripts separately.");
                }
                if playable {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.name != name,
                                egui::Button::new("Rename and update links"),
                            )
                            .clicked()
                        {
                            edit = Some(PassageEdit::Rename {
                                from: name.clone(),
                                to: self.name.clone(),
                            });
                        }
                        if draft.source.metadata()["start"].as_str().unwrap_or("Start") == name {
                            ui.weak("Starting passage");
                        } else if ui.button("Set as starting passage").clicked() {
                            edit = Some(PassageEdit::Start(name.clone()));
                        }
                    });
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.tags)
                        .desired_width(f32::INFINITY)
                        .hint_text("Tags separated by spaces"),
                );
                if ui.small_button("Apply tags").clicked() {
                    edit = Some(PassageEdit::Tags {
                        name: name.clone(),
                        tags: self.tags.split_whitespace().map(String::from).collect(),
                    });
                }
            }
            if !playable && mode != Mode::Create {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Map");
                ui.add(egui::DragValue::new(&mut self.x).prefix("X "));
                ui.add(egui::DragValue::new(&mut self.y).prefix("Y "));
                if mode == Mode::Create {
                    if ui.button("Create").clicked() {
                        edit = Some(PassageEdit::Create {
                            name: self.name.clone(),
                            x: self.x,
                            y: self.y,
                        });
                    }
                } else if ui.button("Move").clicked() {
                    edit = Some(PassageEdit::Position {
                        name,
                        x: self.x,
                        y: self.y,
                    });
                }
            });
        });
        edit
    }
}

pub(super) fn arranged(draft: &Draft, action: PassageEdit) -> Result<Reply> {
    let review = draft.source.format() == TwineFormat::Harlowe339
        && matches!(action, PassageEdit::Rename { .. });
    let (source, edits) = draft.source.arrange(&draft.edits, action)?;
    let selected = if source.passages().len() > draft.source.passages().len() {
        source.passages().len() - 1
    } else {
        draft.selected
    };
    let map = map::Map::build(&source.edited_twee(&edits)?)?;
    let result = Box::new((
        Draft {
            exported: draft.exported.clone(),
            source: Arc::new(source),
            path: draft.path.clone(),
            edits,
            selected,
        },
        map,
    ));
    Ok(if review {
        Reply::ReviewRename(result)
    } else {
        Reply::Arranged(result)
    })
}
