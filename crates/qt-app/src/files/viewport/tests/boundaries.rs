//! Logical offsets, visual geometry and editing at text-run and viewport boundaries.
mod ligatures;
use super::*;
use egui::accesskit::{NodeId, TextDirection};

fn undo() -> Event {
    Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }
}

#[test]
fn clusters_and_direction_changes_survive_blocks_wraps_and_edits() {
    let mut text = "Aé 日 🌊 office e\u{301} שלום مرحبا end\n".repeat(15);
    text.push_str("before e\u{301} שלום\nمرحبا after\n");
    text.push_str(&"office affinity e\u{301} שלום مرحبا — ".repeat(55));
    for writing in [true, false] {
        let spans = if writing {
            vec![]
        } else {
            highlight::spans(Grammar::Rust, &text, || false).unwrap()
        };
        let mut normal = Harness::new(false);
        let mut probe = Harness::new(true);
        for h in [&mut normal, &mut probe] {
            h.ctx.set_fonts(crate::fonts::system_fallbacks());
            h.ctx.enable_accesskit();
        }
        let mut normal_docs = Documents::new(Path::new("boundary-normal"));
        let mut probe_docs = Documents::new(Path::new("boundary-probe"));
        let path = if writing { "draft.md" } else { "draft.rs" };
        let normal_doc = normal_docs.open(EditorFile {
            path: path.into(),
            contents: text.clone(),
        });
        let probe_doc = probe_docs.open(EditorFile {
            path: path.into(),
            contents: text.clone(),
        });
        let (full, out) = normal.frame(normal_doc, writing, &spans, 0., vec![]);
        out.drop_without_applying_deltas();
        for y in [0., 1200., 2800.] {
            let (window, out) = probe.frame(probe_doc, writing, &spans, y, vec![]);
            assert_eq!(window.text(), text);
            assert_eq!(window.rows.len(), full.rows.len());
            for (a, b) in window.rows.iter().zip(&full.rows) {
                assert_eq!(
                    (a.pos, a.ends_with_newline, a.text()),
                    (b.pos, b.ends_with_newline, b.text())
                );
                if b.rect().bottom() >= y && b.rect().top() < y + 480. {
                    assert_eq!(a.visuals.mesh, b.visuals.mesh);
                }
            }
            for i in 0..=text.chars().count() {
                let cursor = CCursor::new(i);
                assert_eq!(
                    window.pos_from_cursor(cursor),
                    full.pos_from_cursor(cursor),
                    "cursor {i}, y {y}"
                );
            }
            let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
            let parent = &nodes
                .iter()
                .find(|(id, _)| *id == Id::new(probe_doc.session()).accesskit_id())
                .unwrap()
                .1;
            let reconstructed = parent
                .children()
                .iter()
                .map(|child| {
                    nodes
                        .iter()
                        .find(|(id, _)| id == child)
                        .unwrap()
                        .1
                        .value()
                        .unwrap()
                })
                .collect::<String>();
            assert_eq!(reconstructed, text);
            out.drop_without_applying_deltas();
        }
        // The first range crosses the 16-line block boundary. The second
        // crosses multiple soft wraps and contains combining and RTL text.
        let boundary = text.find("שלום\nمرحبا").unwrap();
        let start = text[..boundary].chars().count();
        let wrap_start = text.find("office affinity").unwrap();
        let wrap_start = text[..wrap_start].chars().count();
        let cases = [
            (start, start + "שלום\nمرحبا".chars().count()),
            (
                wrap_start,
                wrap_start + "office affinity e\u{301} שלום مرحبا — ".chars().count() * 9,
            ),
        ];
        assert_ne!(
            full.pos_from_cursor(CCursor::new(cases[1].0)).min.y,
            full.pos_from_cursor(CCursor::new(cases[1].1)).min.y
        );
        for (h, doc) in [(&mut normal, normal_doc), (&mut probe, probe_doc)] {
            let id = Id::new(doc.session());
            for (start, end) in cases {
                h.frame(doc, writing, &[], 0., vec![])
                    .1
                    .drop_without_applying_deltas();
                let mut state = TextEdit::load_state(&h.ctx, id).unwrap();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(end),
                    CCursor::new(start),
                )));
                state.store(&h.ctx, id);
                let (_, out) = h.frame(doc, writing, &[], 0., vec![]);
                let state = TextEdit::load_state(&h.ctx, id)
                    .unwrap()
                    .cursor
                    .char_range()
                    .unwrap();
                assert_eq!(
                    state.slice_str(&text),
                    text.chars()
                        .skip(start)
                        .take(end - start)
                        .collect::<String>()
                );
                out.drop_without_applying_deltas();
                h.frame(doc, writing, &[], 0., vec![Event::Text("x".into())])
                    .1
                    .drop_without_applying_deltas();
                let mut expected = text.chars().take(start).collect::<String>();
                expected.push('x');
                expected.extend(text.chars().skip(end));
                assert_eq!(doc.text(), expected);
                h.frame(doc, writing, &[], 0., vec![undo()])
                    .1
                    .drop_without_applying_deltas();
                assert_eq!(doc.text(), text);
            }
        }
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn rtl_geometry_and_accessibility_links_cross_a_255_character_run() {
    use egui::accesskit::{
        Action, ActionData, ActionRequest, Node, TextPosition, TextSelection, TreeId,
    };
    let text = format!("{} שלום مرحبا end", "i".repeat(252));
    assert_eq!(text[..text.find('ש').unwrap()].chars().count(), 253);
    for writing in [true, false] {
        for probe in [false, true] {
            let mut h = Harness::new(probe);
            h.ctx.set_fonts(crate::fonts::system_fallbacks());
            // Fit the entire run on one visual row while retaining egui's
            // 255-character AccessKit chunk boundary.
            h.width = 4096.;
            h.ctx.enable_accesskit();
            let mut docs = Documents::new(Path::new("run-boundary"));
            let doc = docs.open(EditorFile {
                path: "draft.md".into(),
                contents: text.clone(),
            });
            let (galley, out) = h.frame(doc, writing, &[], 0., vec![]);
            assert_eq!(galley.rows.len(), 1, "fixture must not wrap");
            let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
            let parent = &nodes
                .iter()
                .find(|(id, _)| *id == Id::new(doc.session()).accesskit_id())
                .unwrap()
                .1;
            let mut chars: Vec<(NodeId, &Node, f64)> = Vec::new();
            let mut source = String::new();
            for &id in parent.children() {
                let node = &nodes.iter().find(|(key, _)| *key == id).unwrap().1;
                let value = node.value().unwrap();
                let bounds = node.bounds().unwrap();
                let positions = node.character_positions().unwrap();
                let widths = node.character_widths().unwrap();
                for (i, c) in value.chars().enumerate() {
                    let x = if node.text_direction() == Some(TextDirection::RightToLeft) {
                        bounds.x1 - f64::from(positions[i] + widths[i])
                    } else {
                        bounds.x0 + f64::from(positions[i])
                    };
                    chars.push((id, node, x));
                    source.push(c);
                }
            }
            assert_eq!(source, text);
            for word in ["שלום", "مرحبا"] {
                let at = text[..text.find(word).unwrap()].chars().count();
                let cells = &chars[at..at + word.chars().count()];
                assert!(
                    cells
                        .iter()
                        .all(|(_, node, _)| node.text_direction()
                            == Some(TextDirection::RightToLeft)),
                    "{word}"
                );
                assert!(cells.windows(2).all(|pair| pair[0].2 > pair[1].2), "{word}");
            }
            let (left_id, left, _) = chars[254];
            let (right_id, right, _) = chars[255];
            assert_ne!(left_id, right_id);
            assert_eq!(left.next_on_line(), Some(right_id));
            assert_eq!(right.previous_on_line(), Some(left_id));
            let selection = TextSelection {
                anchor: TextPosition {
                    node: right_id,
                    character_index: 1,
                },
                focus: TextPosition {
                    node: left_id,
                    character_index: 1,
                },
            };
            out.drop_without_applying_deltas();
            let id = Id::new(doc.session());
            let (_, out) = h.frame(
                doc,
                writing,
                &[],
                0.,
                vec![Event::AccessKitActionRequest(ActionRequest {
                    action: Action::SetTextSelection,
                    target_tree: TreeId::ROOT,
                    target_node: id.accesskit_id(),
                    data: Some(ActionData::SetTextSelection(selection)),
                })],
            );
            let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
            let editor = &nodes
                .iter()
                .find(|(k, _)| *k == id.accesskit_id())
                .unwrap()
                .1;
            assert_eq!(editor.text_selection(), Some(&selection));
            let range = TextEdit::load_state(&h.ctx, id)
                .unwrap()
                .cursor
                .char_range()
                .unwrap();
            assert_eq!((range.primary.index.0, range.secondary.index.0), (254, 256));
            assert_eq!(range.slice_str(&text), "לו");
            out.drop_without_applying_deltas();
            h.frame(doc, writing, &[], 0., vec![Event::Text("x".into())])
                .1
                .drop_without_applying_deltas();
            assert_eq!(doc.text(), text.replacen("לו", "x", 1));
        }
    }
}
