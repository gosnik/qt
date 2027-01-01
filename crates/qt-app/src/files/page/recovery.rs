//! An optional selection change after a refused style command.
//! The document and undo history stay untouched until the author tries again.
use super::*;
use qt_novel::page::FormatHint;

pub(super) struct Suggestion {
    anchor: insert::Anchor,
    message: &'static str,
    expand: Option<[usize; 2]>,
}

impl Suggestion {
    pub(super) fn new(
        page: &Page,
        id: Id,
        doc: &Document,
        style: Format,
        selection: [usize; 2],
        bounds: std::ops::RangeInclusive<usize>,
    ) -> Self {
        let (hint, mut expand) = page.emphasis_hint(doc.text(), selection, style);
        let message = if expand.is_some_and(|range| range.iter().any(|v| !bounds.contains(v))) {
            expand = None;
            "Show the full document to expand this selection."
        } else {
            match hint {
                FormatHint::Footnote => "Include the whole footnote marker.",
                FormatHint::Illustration => "Include the whole picture description.",
                FormatHint::Definition => "Select the note text after its label.",
                FormatHint::Paragraph => "Format one paragraph at a time.",
                FormatHint::IncludeWord => "Include the preceding word.",
                FormatHint::Punctuation => "Start before the word or after the punctuation.",
                FormatHint::Words => "Select words to format.",
                FormatHint::Other => "Try selecting a complete word or phrase.",
            }
        };
        Self {
            anchor: insert::Anchor::new(id, doc.revision(), selection),
            message,
            expand,
        }
    }

    fn shortcut() -> egui::KeyboardShortcut {
        egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Space)
    }

    pub(super) fn show(&self, ui: &mut egui::Ui, id: Id) -> Option<[usize; 2]> {
        ui.label(self.message);
        let selection = self.expand?;
        let shortcut = Self::shortcut();
        let label = format!("Expand selection · {}", ui.ctx().format_shortcut(&shortcut));
        let clicked = ui
            .small_button(label)
            .on_hover_text("Select the whole item without changing the draft")
            .clicked();
        let pressed = ui.memory(|m| m.has_focus(id))
            && ui.input_mut(|input| {
                // The key and all modifiers can be released in this frame.
                // Match the original press, never the frame's final state.
                let Some(index) = input.events.iter().position(|event| {
                    matches!(event, egui::Event::Key {
                        key, modifiers, pressed: true, repeat: false, ..
                    } if *key == shortcut.logical_key
                        && modifiers.matches_exact(shortcut.modifiers)
                        && !(modifiers.mac_cmd && modifiers.ctrl))
                }) else {
                    return false;
                };
                input.events.remove(index);
                true
            });
        (clicked || pressed).then_some(selection)
    }

    pub(super) fn matches(&self, id: Id, revision: Revision, selection: [usize; 2]) -> bool {
        self.anchor.matches(id, revision, selection)
    }

    pub(super) fn describe(&self, ctx: &egui::Context, id: Id) {
        let mut message = self.message.to_owned();
        if self.expand.is_some() {
            message.push_str(" Expand selection with ");
            message.push_str(&ctx.format_shortcut(&Self::shortcut()));
        }
        ctx.accesskit_node_builder(id, |node| node.set_description(message));
    }
}

#[cfg(test)]
pub(super) fn test_context() -> egui::Context {
    let ctx = egui::Context::default();
    let mut fonts = egui::FontDefinitions::default();
    fonts.families.insert(
        egui::FontFamily::Name("SansBold".into()),
        fonts.families[&egui::FontFamily::Proportional].clone(),
    );
    ctx.set_fonts(fonts);
    ctx
}

#[test]
fn recovery_shortcut_uses_the_event_modifiers_and_keeps_reverse_history() {
    use crate::shortcut_tests::editor_chord;
    let dir = tempfile::tempdir().unwrap();
    let engine = qt_core::Engine::builder(
        qt_core::config::AgentHome::new(dir.path().join("home")),
        dir.path(),
    )
    .startup_migrations(false)
    .build()
    .unwrap();
    let raw = "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n";
    let bold = "**海[^1]** and mist.\r\n\r\n[^1]: Café.\r\n";
    let mut docs = Documents::new(dir.path());
    let doc = docs.open(EditorFile {
        path: "draft.md".into(),
        contents: raw.into(),
    });
    let ctx = test_context();
    let id = Id::new(("document", doc.id(), doc.session()));
    let mut presentation = Presentation::default();
    let mut selection = [4, 0];
    let mut frame = |events, expected: &str| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.memory_mut(|m| m.request_focus(id));
                let restore = presentation.toolbar(ui, doc, &mut selection, &engine, None);
                selection = presentation
                    .edit(ui, id, doc, egui::vec2(640., 360.), selection, restore)
                    .selection;
            },
        );
        output.textures_delta.clear();
        assert_eq!(doc.text(), expected);
        selection.map(|i| presentation.projection(doc).display(i))
    };
    frame(vec![], raw);
    // A held Space must not activate a suggestion that appears later.
    let expand = editor_chord(Key::Space, Modifiers::SHIFT);
    frame(vec![expand[0].clone()], raw);
    assert_eq!(frame(editor_chord(Key::B, Modifiers::NONE), raw), [3, 0]);
    assert_eq!(frame(expand, raw), [3, 0]);
    assert_eq!(
        frame(
            editor_chord(Key::Space, Modifiers::SHIFT | Modifiers::ALT),
            raw
        ),
        [3, 0]
    );
    assert_eq!(
        frame(editor_chord(Key::Space, Modifiers::SHIFT), raw),
        [4, 0]
    );
    assert_eq!(frame(editor_chord(Key::B, Modifiers::NONE), bold), [4, 0]);
    assert_eq!(frame(editor_chord(Key::Z, Modifiers::NONE), raw), [4, 0]);
    assert_eq!(frame(editor_chord(Key::Z, Modifiers::SHIFT), bold), [4, 0]);
}
