//! Font-specific shaping and accessibility checks for the writing editor.
use super::*;
use egui::accesskit::{Action, ActionData, ActionRequest, TextPosition, TextSelection, TreeId};

#[test]
#[ignore = "requires the system DejaVu Serif font with fi/ff ligatures"]
fn shaped_ligatures_and_combining_clusters_keep_source_offsets() {
    let font = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf")
        .expect("Install DejaVu Serif for the shaping qualification");
    let mut fonts = egui::FontDefinitions::default();
    let name = "boundary-dejavu-serif".to_owned();
    fonts
        .font_data
        .insert(name.clone(), egui::FontData::from_owned(font).into());
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, name);

    let text = "fi | ff | e\u{301} | end\n".repeat(32);
    for probe in [false, true] {
        let mut h = Harness::new(probe);
        h.ctx.set_fonts(fonts.clone());
        h.ctx.enable_accesskit();
        let mut docs = Documents::new(Path::new("shaping-boundaries"));
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: text.clone(),
        });
        let id = Id::new(doc.session());
        let (galley, out) = h.frame(doc, true, &[], 0., vec![]);
        let glyphs: Vec<_> = galley.rows[0].glyphs.iter().collect();
        for cluster in ["fi", "ff", "e\u{301}"] {
            let start = text[..text.find(cluster).unwrap()].chars().count();
            let continuation = glyphs[start + 1];
            assert_eq!(
                continuation.advance_width, 0.,
                "{cluster} did not shape as a cluster"
            );
            assert!(
                continuation.uv_rect.is_nothing(),
                "{cluster} continuation has ink"
            );
        }
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let parent = &nodes
            .iter()
            .find(|(key, _)| *key == id.accesskit_id())
            .unwrap()
            .1;
        let mut source = String::new();
        for child in parent.children() {
            let node = &nodes.iter().find(|(key, _)| key == child).unwrap().1;
            source.push_str(node.value().unwrap());
        }
        assert_eq!(source, text);
        out.drop_without_applying_deltas();

        for cluster in ["fi", "ff", "e\u{301}"] {
            let (_, out) = h.frame(doc, true, &[], 0., vec![]);
            let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
            let parent = &nodes
                .iter()
                .find(|(key, _)| *key == id.accesskit_id())
                .unwrap()
                .1;
            let point = |at: usize| {
                let mut offset = 0;
                for child in parent.children() {
                    let node = &nodes.iter().find(|(key, _)| key == child).unwrap().1;
                    let count = node.value().unwrap().chars().count();
                    if at < offset + count {
                        return TextPosition {
                            node: *child,
                            character_index: at - offset,
                        };
                    }
                    offset += count;
                }
                panic!("Missing accessible source offset {at}");
            };
            let start = text[..text.find(cluster).unwrap()].chars().count();
            let end = start + cluster.chars().count();
            let selection = TextSelection {
                anchor: point(end),
                focus: point(start),
            };
            out.drop_without_applying_deltas();
            let (_, out) = h.frame(
                doc,
                true,
                &[],
                0.,
                vec![Event::AccessKitActionRequest(ActionRequest {
                    action: Action::SetTextSelection,
                    target_tree: TreeId::ROOT,
                    target_node: id.accesskit_id(),
                    data: Some(ActionData::SetTextSelection(selection)),
                })],
            );
            let state = TextEdit::load_state(&h.ctx, id)
                .unwrap()
                .cursor
                .char_range()
                .unwrap();
            assert_eq!(
                (state.primary.index.0, state.secondary.index.0),
                (start, end)
            );
            assert_eq!(state.slice_str(&text), cluster);
            out.drop_without_applying_deltas();
            h.frame(doc, true, &[], 0., vec![Event::Text("X".into())])
                .1
                .drop_without_applying_deltas();
            assert_eq!(doc.text(), text.replacen(cluster, "X", 1));
            let undo = Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            };
            h.frame(doc, true, &[], 0., vec![undo])
                .1
                .drop_without_applying_deltas();
            assert_eq!(doc.text(), text);
        }
    }
}
