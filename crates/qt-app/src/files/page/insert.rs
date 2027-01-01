use super::*;

pub(super) fn hint(ui: &egui::Ui, text: &str, key: Key) -> String {
    let chord = egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, key);
    format!("{text} · {}", ui.ctx().format_shortcut(&chord))
}

pub(super) fn shortcut(input: &mut egui::InputState, chord: Key) -> bool {
    let Some(index) = input.events.iter().position(|event| {
        matches!(event,
            egui::Event::Key { key, pressed: true, modifiers, .. }
                if *key == chord && modifiers.command && modifiers.alt && !modifiers.shift
        )
    }) else {
        return false;
    };
    input.events.remove(index);
    true
}

#[derive(Clone, Copy)]
pub(super) struct Anchor(Id, Revision, [usize; 2]);

impl Anchor {
    pub(super) fn new(id: Id, revision: Revision, selection: [usize; 2]) -> Self {
        Self(id, revision, selection)
    }

    pub(super) fn matches(self, id: Id, revision: Revision, selection: [usize; 2]) -> bool {
        (self.0, self.1, self.2) == (id, revision, selection)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Footnote,
    EditNote(usize),
    AddLink,
    EditLink,
}

pub(super) struct Draft {
    pub(super) anchor: Anchor,
    kind: Kind,
    body: String,
    focus: bool,
    invalid: bool,
}

impl Draft {
    pub(super) fn new(
        id: Id,
        revision: Revision,
        selection: [usize; 2],
        destination: Option<&str>,
    ) -> Self {
        Self {
            anchor: Anchor::new(id, revision, selection),
            kind: match destination {
                None => Kind::Footnote,
                Some("") => Kind::AddLink,
                Some(_) => Kind::EditLink,
            },
            body: destination.unwrap_or_default().to_owned(),
            focus: true,
            invalid: false,
        }
    }

    pub(super) fn edit_note(
        id: Id,
        revision: Revision,
        selection: [usize; 2],
        body: String,
        count: usize,
    ) -> Self {
        Self {
            kind: Kind::EditNote(count),
            body,
            ..Self::new(id, revision, selection, None)
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        page: &Page,
        action: &mut Option<Formatting>,
    ) -> bool {
        let (title, help, hint, apply) = match self.kind {
            Kind::EditNote(_) => (
                "Edit footnote",
                "The reference stays in place.",
                "Note text",
                "Update note",
            ),
            Kind::Footnote => (
                "Add a footnote",
                "The note will appear at the end of this draft.",
                "Note text",
                "Insert footnote",
            ),
            Kind::AddLink | Kind::EditLink => (
                if self.kind == Kind::EditLink {
                    "Edit link"
                } else {
                    "Add a link"
                },
                "Use a relative file path or an HTTP(S) address.",
                "Sea notes (draft).md or https://…",
                "Apply",
            ),
        };
        let modal = egui::Modal::new(self.anchor.0.with(title)).show(ctx, |ui| {
            ui.set_max_width(350.);
            ui.heading(title);
            if let Kind::EditNote(n @ 2..) = self.kind {
                ui.label(format!("This changes the note for all {n} references."));
            } else {
                ui.label(help);
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.body)
                    .hint_text(hint)
                    .desired_width(330.),
            );
            if std::mem::take(&mut self.focus) {
                field.request_focus();
            }
            if field.changed() {
                self.invalid = false;
            }
            if self.invalid {
                ui.label(if matches!(self.kind, Kind::EditNote(_)) {
                    "Use one line of plain text for this note."
                } else if self.kind != Kind::Footnote {
                    "Choose one passage. Spaces are allowed inside file paths only."
                } else {
                    "Use plain text and place the cursor after a word in a paragraph."
                });
            }
            let enter =
                field.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    return false;
                }
                let remove = self.kind == Kind::EditLink && ui.button("Remove link").clicked();
                let ready = !self.body.trim().is_empty();
                if ui.add_enabled(ready, egui::Button::new(apply)).clicked()
                    || enter && ready
                    || remove
                {
                    let visible = self.anchor.2.map(|n| page.display(n));
                    let change = if matches!(self.kind, Kind::EditNote(_)) {
                        page.revise_footnote(doc.text(), self.anchor.2, &self.body)
                    } else if self.kind != Kind::Footnote {
                        page.set_link(doc.text(), visible, (!remove).then_some(self.body.as_str()))
                            .map(|next| (next, visible))
                    } else {
                        page.insert_footnote(doc.text(), visible, &self.body)
                    };
                    if let Some((next, caret)) = change {
                        if next != doc.text() {
                            *action = Some(Formatting::Insertion(self.anchor, next, caret));
                        }
                        return false;
                    }
                    self.invalid = true;
                    field.request_focus();
                }
                true
            })
            .inner
        });
        modal.inner && !modal.should_close()
    }
}
