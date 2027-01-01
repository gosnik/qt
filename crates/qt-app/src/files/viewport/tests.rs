mod boundaries;

use super::*;
use egui::{
    Event, Id, ImeEvent, RawInput, TextEdit,
    text::{CCursor, CCursorRange},
};
use qt_runtime::qt_index::{grammar::Grammar, highlight};

struct Harness {
    width: f32,
    ctx: egui::Context,
    viewport: Option<Viewport>,
}

impl Harness {
    fn new(probe: bool) -> Self {
        Self {
            width: 610.,
            ctx: egui::Context::default(),
            viewport: probe.then(Viewport::default),
        }
    }
    fn frame(
        &mut self,
        doc: &mut Document,
        writing: bool,
        spans: &[Span],
        y: f32,
        events: Vec<Event>,
    ) -> (Arc<Galley>, egui::FullOutput) {
        let mut galley = None;
        let output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(self.width + 50., 480.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let session = doc.session();
                let id = Id::new(session);
                ui.memory_mut(|m| m.request_focus(id));
                egui::ScrollArea::vertical()
                    .id_salt(id)
                    .vertical_scroll_offset(y)
                    .show_viewport(ui, |ui, visible| {
                        let valid = doc.revision_marker();
                        let mut styled = syntax::layouter(valid.clone(), spans);
                        let probe = self.viewport.is_some() && eligible(doc.text());
                        let mut layout =
                            |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
                                self.viewport.as_mut().unwrap().layout(
                                    ui,
                                    text.as_str(),
                                    width,
                                    View {
                                        session,
                                        writing,
                                        visible,
                                        spans: if valid.strong_count() == 0 {
                                            &[]
                                        } else {
                                            spans
                                        },
                                    },
                                )
                            };
                        let mut buffer = EditorBuffer::new(doc);
                        let choose = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width| {
                            if probe {
                                layout(ui, text, width)
                            } else if !spans.is_empty() {
                                logical::Prepared::document(ui, id, styled(ui, text, width))
                            } else {
                                logical::Prepared::document(
                                    ui,
                                    id,
                                    logical::plain(ui, text, width, writing),
                                )
                            }
                        };
                        galley = Some(
                            document_field(ui, id, &mut buffer, choose, |field| {
                                let field = field.desired_width(self.width).cursor_at_end(false);
                                if writing { field } else { field.code_editor() }
                            })
                            .galley,
                        );
                    });
            },
        );
        (galley.unwrap(), output)
    }
}

#[test]
fn wrapped_rows_preserve_positions_and_offscreen_accessibility() {
    for writing in [true, false] {
        let text=(0..120).map(|i|format!("fn beacon_{i}() {{ /* 你好 🌐 */ }} // A distant lamp in the valley, fading into the morning mist.\n\n")).collect::<String>();
        let mut docs = Documents::new(Path::new("test"));
        let doc = docs.open(EditorFile {
            path: "draft.rs".into(),
            contents: text.clone(),
        });
        let spans = if writing {
            vec![]
        } else {
            highlight::spans(Grammar::Rust, &text, || false).unwrap()
        };
        let mut normal = Harness::new(false);
        let mut probe = Harness::new(true);
        probe.ctx.enable_accesskit();
        for y in [0., 1200., 2800.] {
            let (full, out) = normal.frame(doc, writing, &spans, y, vec![]);
            out.drop_without_applying_deltas();
            let (window, out) = probe.frame(doc, writing, &spans, y, vec![]);
            assert_eq!(window.text(), text);
            assert_eq!(window.rows.len(), full.rows.len());
            assert!(window.num_vertices < full.num_vertices / 2);
            for (a, b) in window.rows.iter().zip(&full.rows) {
                assert_eq!(
                    (a.pos, a.ends_with_newline, a.text()),
                    (b.pos, b.ends_with_newline, b.text())
                );
                if b.rect().bottom() >= y && b.rect().top() < y + 480. {
                    assert_eq!(a.visuals.mesh, b.visuals.mesh);
                }
            }
            for i in (0..text.chars().count()).step_by(51) {
                let c = CCursor::new(i);
                assert_eq!(window.pos_from_cursor(c), full.pos_from_cursor(c));
            }
            let tree = out.platform_output.accesskit_update.as_ref().unwrap();
            let runs = tree
                .nodes
                .iter()
                .filter_map(|(_, node)| node.value())
                .collect::<String>();
            assert!(runs.contains("beacon_119"));
            out.drop_without_applying_deltas();
        }
    }
}

#[test]
fn global_selection_ime_commit_and_undo() {
    let original = "pub fn écho() { /* 🌐 */ }\n".repeat(230);
    let mut docs = Documents::new(Path::new("test"));
    let doc = docs.open(EditorFile {
        path: "draft.rs".into(),
        contents: original.clone(),
    });
    let spans = highlight::spans(Grammar::Rust, &original, || false).unwrap();
    let mut probe = Harness::new(true);
    let id = Id::new(doc.session());
    probe
        .frame(doc, false, &spans, 0., vec![])
        .1
        .drop_without_applying_deltas();
    let mut state = TextEdit::load_state(&probe.ctx, id).unwrap();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(original.chars().count()),
    )));
    state.store(&probe.ctx, id);
    let pre = Event::Ime(ImeEvent::Preedit {
        text: "ni".into(),
        active_range_chars: None,
    });
    probe
        .frame(doc, false, &spans, 0., vec![pre])
        .1
        .drop_without_applying_deltas();
    assert_eq!(doc.text(), original);
    probe
        .frame(
            doc,
            false,
            &spans,
            0.,
            vec![Event::Ime(ImeEvent::Commit("你".into()))],
        )
        .1
        .drop_without_applying_deltas();
    assert_eq!(doc.text(), "你");
    let undo = Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    probe
        .frame(doc, false, &[], 0., vec![undo])
        .1
        .drop_without_applying_deltas();
    assert_eq!(doc.text(), original);
}

// Run explicitly in an optimized test binary. Report in-process frame cost,
// excluding parsing, I/O, renderer, presentation and the OS event queue.
#[cfg(feature = "editor-load-probe")]
#[test]
#[ignore = "timing comparison, run serially with --nocapture"]
fn compare_editor_frames() {
    let mut docs = Documents::new(Path::new("benchmark"));
    let (rust, prose) = fixtures();
    let styles = highlight::spans(Grammar::Rust, &rust, || false).unwrap();
    assert!(!styles.is_empty());
    for (name, contents) in [("lib.rs", &rust), ("notes.md", &prose)] {
        docs.open(EditorFile {
            path: name.into(),
            contents: contents.clone(),
        });
    }
    for probe in [false, true, true, false] {
        let mut h = Harness::new(probe);
        for (name, original, writing) in [("lib.rs", &rust, false), ("notes.md", &prose, true)] {
            let mut samples = [vec![], vec![], vec![]];
            let mut measure = |file: &str, is_prose: bool, y: f32, events: Vec<Event>| {
                let doc = docs.get_mut(Path::new(file)).unwrap();
                let spans = if is_prose || doc.text() != rust {
                    &[][..]
                } else {
                    &styles
                };
                let inserting = matches!(events.first(), Some(Event::Text(_)));
                let start = Instant::now();
                let (galley, out) = h.frame(doc, is_prose, spans, y, events);
                out.drop_without_applying_deltas();
                let us = start.elapsed().as_micros();
                assert_eq!(doc.text().starts_with('x'), inserting);
                assert_eq!(galley.text(), doc.text());
                if is_prose {
                    assert_eq!(doc.text().trim_start_matches('x'), prose);
                } else {
                    assert_eq!(doc.text().trim_start_matches('x'), rust);
                }
                us
            };
            measure(name, writing, 0., vec![]);
            for i in 0..24 {
                let insert = measure(name, writing, 0., vec![Event::Text("x".into())]);
                let back = Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                let delete = measure(name, writing, 0., vec![back]);
                if i >= 4 {
                    samples[0].extend([insert, delete]);
                }
            }
            for i in 0..44 {
                let us = measure(name, writing, (i * 326) as f32, vec![]);
                if i >= 4 {
                    samples[1].push(us);
                }
            }
            for i in 0..24 {
                measure(
                    if writing { "lib.rs" } else { "notes.md" },
                    !writing,
                    0.,
                    vec![],
                );
                let us = measure(name, writing, 0., vec![]);
                if i >= 4 {
                    samples[2].push(us);
                }
            }
            assert_eq!(docs.get(Path::new(name)).unwrap().text(), original);
            for (label, times) in ["typing", "scroll", "switch"].into_iter().zip(samples) {
                report(probe, name, original.len(), label, times);
            }
        }
    }
}

// Alternating an insertion and its inverse can hit egui's galley cache.
// Generate a new revision and new text on every measured input instead.
#[cfg(feature = "editor-load-probe")]
#[test]
#[ignore = "timing comparison, run serially with --nocapture"]
fn compare_changing_documents() {
    let (rust, prose) = fixtures();
    let uninterrupted = prose.replace('\n', " ");
    for probe in [false, true, true, false] {
        for (name, source, writing) in [
            ("lib.rs", &rust, false),
            ("notes.md", &prose, true),
            ("single.md", &uninterrupted, true),
        ] {
            let mut docs = Documents::new(Path::new("continuous"));
            let doc = docs.open(EditorFile {
                path: name.into(),
                contents: source.clone(),
            });
            let mut h = Harness::new(probe);
            let mut spans = if writing {
                vec![]
            } else {
                highlight::spans(Grammar::Rust, source, || false).unwrap()
            };
            h.frame(doc, writing, &spans, 0., vec![])
                .1
                .drop_without_applying_deltas();
            let mut times = Vec::new();
            for i in 0..44 {
                // Inserting leading spaces keeps syntax roles unchanged.
                // The timed widget gets the current offsets at every step.
                let events = vec![Event::Text(" ".into())];
                let start = Instant::now();
                let (galley, out) = h.frame(doc, writing, &spans, 0., events);
                out.drop_without_applying_deltas();
                let elapsed = start.elapsed().as_micros();
                if i >= 4 {
                    times.push(elapsed);
                }
                assert_eq!(galley.text(), doc.text());
                assert_eq!(doc.text().len(), source.len() + i + 1);
                assert_eq!(doc.text().trim_start_matches(' '), source);
                for (r, _) in &mut spans {
                    r.start += 1;
                    r.end += 1;
                }
            }
            report(probe, name, source.len(), "continuous", times);
        }
    }
}

#[cfg(feature = "editor-load-probe")]
fn fixtures() -> (String, String) {
    let rust=(0..1400).map(|i| {
        format!("pub fn station_{i:04}() -> u32 {{ {i} }} // Check the beacons for the west ridge.\n")
    }).collect();
    let prose=(0..1200).map(|i| {
        format!("{i:04} — The signal arrived from the north. Near the watchtower, a new light glowed in the mist.\n")
    }).collect();
    (rust, prose)
}

#[cfg(feature = "editor-load-probe")]
fn report(probe: bool, name: &str, bytes: usize, label: &str, mut times: Vec<u128>) {
    times.sort_unstable();
    println!(
        "viewport={probe} {name} bytes={bytes} {label} n={} median_us={} p95_us={}",
        times.len(),
        times[times.len() / 2],
        times[(times.len() * 95).div_ceil(100) - 1]
    );
}

#[test]
fn returning_after_an_offscreen_edit_preserves_cursor_geometry() {
    let mut docs = Documents::new(Path::new("switch"));
    let mut probe = Harness::new(true);
    for (path, line) in [("one.md", "Café"), ("two.md", "Dawn")] {
        let doc = docs.open(EditorFile {
            path: path.into(),
            contents: format!("{line}\n").repeat(180),
        });
        probe
            .frame(doc, true, &[], 0., vec![])
            .1
            .drop_without_applying_deltas();
    }
    let doc = docs.get_mut(Path::new("one.md")).unwrap();
    // Change wrapping below the viewport while another document is active.
    doc.edit(doc.revision(), |text| {
        let start = text.match_indices('\n').nth(99).unwrap().0 + 1;
        text.insert_str(start, &"A lighthouse 🌊 ".repeat(32));
    })
    .unwrap();
    let mut normal = Harness::new(false);
    for scale in [1., 1.5] {
        probe.ctx.set_pixels_per_point(scale);
        normal.ctx.set_pixels_per_point(scale);
        for offset in [0., 1500.] {
            let (cached, output) = probe.frame(doc, true, &[], offset, vec![]);
            output.drop_without_applying_deltas();
            let (full, output) = normal.frame(doc, true, &[], offset, vec![]);
            output.drop_without_applying_deltas();
            assert_eq!(cached.text(), doc.text());
            assert_eq!(cached.rows.len(), full.rows.len());
            for i in (0..doc.text().chars().count()).step_by(31) {
                let cursor = CCursor::new(i);
                assert_eq!(cached.pos_from_cursor(cursor), full.pos_from_cursor(cursor));
            }
        }
    }
}

#[cfg(feature = "editor-load-probe")]
#[test]
#[ignore = "timing comparison, run serially with --nocapture"]
fn compare_paragraph_edits() {
    let (rust, prose) = fixtures();
    for probe in [false, true, true, false] {
        for (name, source, writing) in [("lib.rs", &rust, false), ("notes.md", &prose, true)] {
            let mut docs = Documents::new(Path::new("paragraphs"));
            let doc = docs.open(EditorFile {
                path: name.into(),
                contents: source.clone(),
            });
            let mut h = Harness::new(probe);
            let mut spans = if writing {
                vec![]
            } else {
                highlight::spans(Grammar::Rust, source, || false).unwrap()
            };
            h.frame(doc, writing, &spans, 0., vec![])
                .1
                .drop_without_applying_deltas();
            for insert in [true, false] {
                let mut times = Vec::new();
                for i in 0..44 {
                    let event = Event::Key {
                        key: if insert {
                            egui::Key::Enter
                        } else {
                            egui::Key::Backspace
                        },
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    };
                    let start = Instant::now();
                    let (galley, out) = h.frame(doc, writing, &spans, 0., vec![event]);
                    out.drop_without_applying_deltas();
                    let us = start.elapsed().as_micros();
                    if i >= 4 {
                        times.push(us)
                    }
                    let lines = if insert { i + 1 } else { 43 - i };
                    assert_eq!(doc.text().len(), source.len() + lines);
                    assert_eq!(doc.text().trim_start_matches('\n'), source);
                    assert_eq!(galley.text(), doc.text());
                    for (range, _) in &mut spans {
                        let delta = if insert { 1 } else { -1 };
                        range.start = range.start.checked_add_signed(delta).unwrap();
                        range.end = range.end.checked_add_signed(delta).unwrap();
                    }
                }
                report(
                    probe,
                    name,
                    source.len(),
                    if insert { "enter" } else { "backspace" },
                    times,
                );
            }
        }
    }
}

#[test]
fn paragraph_splices_keep_the_full_document_and_styled_rows() {
    let mut docs = Documents::new(Path::new("splices"));
    let original = (0..128)
        .map(|i| format!("pub fn dock_{i}() {{ /* 🚢 */ }}\n"))
        .collect::<String>();
    let doc = docs.open(EditorFile {
        path: "dock.rs".into(),
        contents: original.clone(),
    });
    let mut normal = Harness::new(false);
    let mut probe = Harness::new(true);
    for text in [
        original.clone(),
        format!("\n{original}"),
        format!("{}{}", "\n".repeat(32), original),
        original.replacen("dock_16", "dock_16\n// 🌊\n", 1),
        original.replace("pub fn", "// café fn"),
        original.lines().skip(48).collect::<Vec<_>>().join("\n"),
        "\n".repeat(64),
        "\n".repeat(16),
        original,
    ] {
        doc.edit(doc.revision(), |s| *s = text).unwrap();
        let spans = highlight::spans(Grammar::Rust, doc.text(), || false).unwrap();
        for offset in [0., 1100.] {
            let (full, out) = normal.frame(doc, false, &spans, offset, vec![]);
            out.drop_without_applying_deltas();
            let (cached, out) = probe.frame(doc, false, &spans, offset, vec![]);
            out.drop_without_applying_deltas();
            assert_eq!(cached.rows.len(), full.rows.len());
            for (a, b) in cached.rows.iter().zip(&full.rows) {
                assert_eq!(
                    (a.pos, a.ends_with_newline, a.text()),
                    (b.pos, b.ends_with_newline, b.text())
                );
                if b.rect().bottom() >= offset && b.rect().top() < offset + 480. {
                    assert_eq!(a.visuals.mesh, b.visuals.mesh);
                }
            }
        }
    }
}

#[test]
fn mixed_direction_accesskit_and_selection_follow_source_offsets() {
    let line = "// Aé 日 🌊 שלום مرحبا end\n";
    let text = line.repeat(40);
    let spans = highlight::spans(Grammar::Rust, &text, || false).unwrap();
    let fonts = crate::fonts::system_fallbacks();
    for (writing, probe) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut h = Harness::new(probe);
        h.ctx.set_fonts(fonts.clone());
        h.ctx.enable_accesskit();
        let mut docs = Documents::new(Path::new("mixed"));
        let doc = docs.open(EditorFile {
            path: "mixed.rs".into(),
            contents: text.clone(),
        });
        let (galley, out) = h.frame(doc, writing, if writing { &[] } else { &spans }, 0., vec![]);
        let runs = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::TextRun)
            .filter_map(|(_, node)| node.value())
            .collect::<String>();
        out.drop_without_applying_deltas();
        assert_eq!(runs, text);
        assert_eq!(
            galley
                .pos_from_cursor(CCursor::new(line.chars().count()))
                .min
                .y,
            galley.rows[1].pos.y
        );
        let id = Id::new(doc.session());
        let mut state = TextEdit::load_state(&h.ctx, id).unwrap();
        let start = text[..text.find("שלום").unwrap()].chars().count();
        let end = start + "שלום مرحبا".chars().count();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(start),
            CCursor::new(end),
        )));
        state.store(&h.ctx, id);
        h.frame(
            doc,
            writing,
            if writing { &[] } else { &spans },
            0.,
            vec![Event::Text("x".into())],
        )
        .1
        .drop_without_applying_deltas();
        assert_eq!(doc.text(), text.replacen("שלום مرحبا", "x", 1));
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn reversed_word_click_caret_and_partial_highlight_match_the_ink() {
    use egui::{PointerButton, Shape};
    let text = "Aé 日 🌊 שלום مرحبا end\n".repeat(40);
    for probe in [false, true] {
        for (word, replacement) in [("שלום", "שxום"), ("مرحبا", "مxحبا")] {
            let mut h = Harness::new(probe);
            h.ctx.set_fonts(crate::fonts::system_fallbacks());
            let mut docs = Documents::new(Path::new("mixed"));
            let doc = docs.open(EditorFile {
                path: "mixed.md".into(),
                contents: text.clone(),
            });
            let id = Id::new(doc.session());
            let (galley, out) = h.frame(doc, true, &[], 0., vec![]);
            let origin = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if Arc::ptr_eq(&t.galley, &galley) => Some(t.pos),
                    _ => None,
                })
                .unwrap();
            out.drop_without_applying_deltas();
            let start = text[..text.find(word).unwrap()].chars().count();
            let end = start + word.chars().count();
            let cell = |index| {
                origin
                    + galley
                        .pos_from_cursor(CCursor::new(index))
                        .center()
                        .to_vec2()
            };
            // The boundary one letter into the logical word is immediately
            // before its rightmost painted glyph, regardless of its width.
            let pos = cell(end - 1);
            for pressed in [true, false] {
                h.frame(
                    doc,
                    true,
                    &[],
                    0.,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                )
                .1
                .drop_without_applying_deltas();
            }
            let state = TextEdit::load_state(&h.ctx, id).unwrap();
            assert_eq!(
                state.cursor.char_range().unwrap().single().unwrap().index.0,
                start + 1
            );
            let (_, out) = h.frame(doc, true, &[], 0., vec![]);
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::LineSegment{points,..}
                if (points[0].x-pos.x).abs()<0.5 && points[0].y < pos.y && points[1].y > pos.y)),
                "caret for {word}"
            );
            out.drop_without_applying_deltas();
            let (_, out) = h.frame(
                doc,
                true,
                &[],
                0.,
                vec![Event::Key {
                    key: egui::Key::ArrowLeft,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::SHIFT,
                }],
            );
            let painted = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == text => {
                        Some(&t.galley.rows[0].visuals.mesh)
                    }
                    _ => None,
                })
                .unwrap();
            let bg = h.ctx.global_style().visuals.selection.bg_fill;
            let mut xs: Vec<_> = painted
                .vertices
                .iter()
                .filter(|v| v.color == bg)
                .map(|v| v.pos.x + origin.x)
                .collect();
            xs.sort_by(f32::total_cmp);
            assert_eq!(
                xs,
                [cell(end - 2).x, cell(end - 2).x, pos.x, pos.x],
                "{word}"
            );
            out.drop_without_applying_deltas();
            h.frame(doc, true, &[], 0., vec![Event::Text("x".into())])
                .1
                .drop_without_applying_deltas();
            assert_eq!(doc.text(), text.replacen(word, replacement, 1));
        }
    }
}

fn batched_click(probe: bool, word: &str, visual_column: usize, event: Event, inserted: &str) {
    use egui::{PointerButton, Shape};
    let text = format!("old {word} end\n").repeat(40);
    let mut h = Harness::new(probe);
    h.ctx.set_fonts(crate::fonts::system_fallbacks());
    let mut docs = Documents::new(Path::new("batch"));
    let doc = docs.open(EditorFile {
        path: "draft.md".into(),
        contents: text.clone(),
    });
    let id = Id::new(doc.session());
    let (galley, out) = h.frame(doc, true, &[], 0., vec![]);
    let origin = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if Arc::ptr_eq(&t.galley, &galley) => Some(t.pos),
            _ => None,
        })
        .unwrap();
    out.drop_without_applying_deltas();
    let pos = origin
        + galley
            .pos_from_cursor(CCursor::new(4 + visual_column))
            .center()
            .to_vec2();
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let events = vec![Event::PointerMoved(pos), button(true), button(false), event];
    h.frame(doc, true, &[], 0., events)
        .1
        .drop_without_applying_deltas();
    let mut edited = text.clone();
    edited.insert_str(text.char_indices().nth(5).unwrap().0, inserted);
    assert_eq!(doc.text().lines().next(), edited.lines().next());
    assert_eq!(doc.text(), edited);
    let cursor = || {
        TextEdit::load_state(&h.ctx, id)
            .unwrap()
            .cursor
            .char_range()
            .unwrap()
            .single()
            .unwrap()
            .index
            .0
    };
    assert_eq!(cursor(), 5 + inserted.chars().count());
    h.frame(doc, true, &[], 0., vec![])
        .1
        .drop_without_applying_deltas();
    assert_eq!(doc.text(), edited);
    h.frame(
        doc,
        true,
        &[],
        0.,
        vec![Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
    )
    .1
    .drop_without_applying_deltas();
    assert_eq!(doc.text(), text);
}

#[test]
fn click_then_text_in_one_frame_inserts_once_at_the_hit() {
    for probe in [false, true] {
        batched_click(probe, "pier", 1, Event::Text("🌊".into()), "🌊");
        batched_click(probe, "pier", 1, Event::Paste("été".into()), "été");
        batched_click(
            probe,
            "pier",
            1,
            Event::Ime(ImeEvent::Commit("日".into())),
            "日",
        );
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn click_then_text_in_one_frame_uses_a_reversed_word_hit() {
    for probe in [false, true] {
        batched_click(probe, "שלום", 3, Event::Text("x".into()), "x");
        batched_click(
            probe,
            "مرحبا",
            4,
            Event::Ime(ImeEvent::Commit("日".into())),
            "日",
        );
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn visual_arrows_traverse_a_word_and_replace_a_batched_selection() {
    use egui::{Key, Modifiers};
    let arrow = |key, modifiers| Event::Key {
        key,
        modifiers,
        physical_key: None,
        pressed: true,
        repeat: false,
    };
    for probe in [false, true] {
        for word in ["שלום", "مرحبا"] {
            let text = format!("A {word} B\n").repeat(40);
            let mut h = Harness::new(probe);
            h.ctx.set_fonts(crate::fonts::system_fallbacks());
            let mut docs = Documents::new(Path::new("arrows"));
            let doc = docs.open(EditorFile {
                path: "draft.md".into(),
                contents: text.clone(),
            });
            let id = Id::new(doc.session());
            h.frame(doc, true, &[], 0., vec![])
                .1
                .drop_without_applying_deltas();
            let mut state = TextEdit::load_state(&h.ctx, id).unwrap();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(1))));
            state.store(&h.ctx, id);
            // One Shift step over the preceding space must not select
            // the entire adjacent word along with it.
            h.frame(
                doc,
                true,
                &[],
                0.,
                vec![arrow(Key::ArrowRight, Modifiers::SHIFT)],
            )
            .1
            .drop_without_applying_deltas();
            let selected = TextEdit::load_state(&h.ctx, id)
                .unwrap()
                .cursor
                .char_range()
                .unwrap();
            assert_eq!(selected.slice_str(doc.text()), " ");
            let mut state = TextEdit::load_state(&h.ctx, id).unwrap();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(1))));
            state.store(&h.ctx, id);
            let end = 2 + word.chars().count();
            for expected in (2..=end).rev().chain([end + 1]) {
                h.frame(
                    doc,
                    true,
                    &[],
                    0.,
                    vec![arrow(Key::ArrowRight, Modifiers::NONE)],
                )
                .1
                .drop_without_applying_deltas();
                let cursor = TextEdit::load_state(&h.ctx, id)
                    .unwrap()
                    .cursor
                    .char_range()
                    .unwrap();
                assert_eq!(cursor.single().unwrap().index.0, expected, "{word}");
            }
            // Enter from the other side, advance one letter and replace two.
            h.frame(
                doc,
                true,
                &[],
                0.,
                vec![
                    arrow(Key::ArrowLeft, Modifiers::NONE),
                    arrow(Key::ArrowLeft, Modifiers::NONE),
                    arrow(Key::ArrowLeft, Modifiers::SHIFT),
                    arrow(Key::ArrowLeft, Modifiers::SHIFT),
                    Event::Text("x".into()),
                ],
            )
            .1
            .drop_without_applying_deltas();
            let replaced = word.chars().skip(1).take(2).collect::<String>();
            assert_eq!(doc.text(), text.replacen(&replaced, "x", 1));
        }
    }
}

#[cfg(feature = "editor-load-probe")]
#[test]
#[ignore = "timing comparison with installed Hebrew and Arabic fonts, run serially"]
fn compare_mixed_prose() {
    let (_, latin) = fixtures();
    let mixed = latin.replace("Near the watchtower", "שלום and مرحبا here");
    assert_eq!(latin.chars().count(), mixed.chars().count());
    for probe in [false, true, true, false] {
        for (name, source) in [("latin.md", &latin), ("mixed.md", &mixed)] {
            let mut docs = Documents::new(Path::new("mixed-prose"));
            let doc = docs.open(EditorFile {
                path: name.into(),
                contents: source.clone(),
            });
            let mut h = Harness::new(probe);
            h.ctx.set_fonts(crate::fonts::system_fallbacks());
            let (initial, out) = h.frame(doc, true, &[], 0., vec![]);
            out.drop_without_applying_deltas();
            assert_eq!(initial.text(), source);
            assert_eq!(
                logical::Geometry::painted_run_count(&h.ctx),
                if name == "mixed.md" { 2400 } else { 0 }
            );
            assert_eq!(
                initial.rows.iter().flat_map(|r| &r.glyphs).count(),
                source.chars().count() - 1200
            );
            let mut typing = vec![];
            let mut scrolling = vec![];
            for i in 0..44 {
                let events = vec![Event::Text(" ".into())];
                let start = Instant::now();
                let (galley, out) = h.frame(doc, true, &[], 0., events);
                out.drop_without_applying_deltas();
                let elapsed = start.elapsed().as_micros();
                if i >= 4 {
                    typing.push(elapsed);
                }
                assert_eq!(galley.text(), doc.text());
                assert_eq!(doc.text().len(), source.len() + i + 1);
            }
            for i in 0..44 {
                let start = Instant::now();
                let (galley, out) = h.frame(doc, true, &[], (i * 326) as f32, vec![]);
                out.drop_without_applying_deltas();
                let elapsed = start.elapsed().as_micros();
                if i >= 4 {
                    scrolling.push(elapsed);
                }
                assert_eq!(galley.text(), doc.text());
            }
            assert_eq!(doc.text().trim_start_matches(' '), source);
            report(probe, name, source.len(), "typing", typing);
            report(probe, name, source.len(), "scroll", scrolling);
        }
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn directional_accessibility_roundtrips_backward_selection() {
    use egui::accesskit::{
        Action, ActionData, ActionRequest, TextDirection, TextPosition, TextSelection, TreeId,
    };
    let text = "Aé 日 🌊 שלום مرحبا end\n".repeat(40);
    for probe in [false, true] {
        let mut h = Harness::new(probe);
        h.ctx.set_fonts(crate::fonts::system_fallbacks());
        h.ctx.enable_accesskit();
        let mut docs = Documents::new(Path::new("accessible"));
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: text.clone(),
        });
        let id = Id::new(doc.session());
        let (_, out) = h.frame(doc, true, &[], 0., vec![]);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let point = |word: &str, character_index| {
            let parent = &nodes
                .iter()
                .find(|(k, _)| *k == id.accesskit_id())
                .unwrap()
                .1;
            let (node, run) = parent
                .children()
                .iter()
                .filter_map(|id| nodes.iter().find(|(k, _)| k == id))
                .find(|(_, n)| n.value() == Some(word))
                .unwrap();
            assert_eq!(run.text_direction(), Some(TextDirection::RightToLeft));
            assert!(
                run.character_positions()
                    .unwrap()
                    .windows(2)
                    .all(|p| p[0] < p[1])
            );
            TextPosition {
                node: *node,
                character_index,
            }
        };
        let selection = TextSelection {
            anchor: point("مرحبا", 2),
            focus: point("שלום", 1),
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
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        let editor = &nodes
            .iter()
            .find(|(k, _)| *k == id.accesskit_id())
            .unwrap()
            .1;
        assert_eq!(editor.text_selection(), Some(&selection));
        let state = TextEdit::load_state(&h.ctx, id)
            .unwrap()
            .cursor
            .char_range()
            .unwrap();
        assert_eq!((state.primary.index.0, state.secondary.index.0), (8, 14));
        assert_eq!(state.slice_str(&text), "לום مر");
        // Logical 8..14 selects a partial Hebrew word, the separating
        // space and a partial Arabic word. Inspect the actual three quads.
        let painted = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(&t.galley),
                _ => None,
            })
            .unwrap();
        let bg = h.ctx.global_style().visuals.selection.bg_fill;
        let mut xs: Vec<_> = painted.rows[0]
            .visuals
            .mesh
            .vertices
            .iter()
            .filter(|v| v.color == bg)
            .map(|v| v.pos.x)
            .collect();
        xs.sort_by(f32::total_cmp);
        let expected: Vec<_> = [7, 10, 11, 12, 15, 17]
            .into_iter()
            .flat_map(|i| [painted.pos_from_cursor(CCursor::new(i)).left(); 2])
            .collect();
        assert_eq!(xs, expected);
        out.drop_without_applying_deltas();
        h.frame(doc, true, &[], 0., vec![Event::Text("x".into())])
            .1
            .drop_without_applying_deltas();
        assert_eq!(doc.text(), text.replacen("לום مر", "x", 1));
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn offscreen_direction_ranges_rebase_across_empty_lines_and_equal_byte_edits() {
    use egui::accesskit::TextDirection;
    for probe in [false, true] {
        let mut h = Harness::new(probe);
        h.ctx.set_fonts(crate::fonts::system_fallbacks());
        h.ctx.enable_accesskit();
        let body = format!(
            "{}A שלום B\n{}C مرحبا D\n",
            "é 🌊\n".repeat(90),
            "\n".repeat(32)
        );
        let mut docs = Documents::new(Path::new("rebase"));
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: body.clone(),
        });
        let id = Id::new(doc.session()).accesskit_id();
        let shifted = format!("🌊\n{}{body}", "\n".repeat(16));
        for text in [
            body.clone(),
            format!("added é 🌊{body}"),
            format!("{}{body}", "more ".repeat(80)),
            shifted.clone(),
            shifted.replace("שלום", "éééé"),
            shifted,
            body,
        ] {
            doc.edit(doc.revision(), |s| *s = text.clone()).unwrap();
            for (scale, y) in [(1., 0.), (1., 1450.), (1.5, 0.), (1., 0.)] {
                h.ctx.set_pixels_per_point(scale);
                let (galley, out) = h.frame(doc, true, &[], y, vec![]);
                assert_eq!(galley.end().index.0, text.chars().count());
                let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
                let get = |id| &nodes.iter().find(|(k, _)| *k == id).unwrap().1;
                let mut source = String::new();
                let mut found = vec![];
                for &child in get(id).children() {
                    let node = get(child);
                    let value = node.value().unwrap();
                    if node.text_direction() == Some(TextDirection::RightToLeft) {
                        found.push((source.len(), value));
                    }
                    source.push_str(value);
                }
                assert_eq!(source, text);
                let expected = ["שלום", "مرحبا"]
                    .into_iter()
                    .filter_map(|w| text.find(w).map(|i| (i, w)))
                    .collect::<Vec<_>>();
                assert_eq!(found, expected);
                out.drop_without_applying_deltas();
            }
        }
    }
}

#[test]
#[ignore = "requires Hebrew and Arabic system fonts with descending clusters"]
fn directional_reuse_keeps_current_ink_when_only_theme_changes() {
    for probe in [false, true] {
        let mut h = Harness::new(probe);
        h.ctx.set_fonts(crate::fonts::system_fallbacks());
        let mut docs = Documents::new(Path::new("ink"));
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: "A שלום مرحبا end\n".repeat(80),
        });
        for color in [
            egui::Color32::WHITE,
            egui::Color32::BLACK,
            egui::Color32::WHITE,
        ] {
            let mut visuals = egui::Visuals::dark();
            visuals.override_text_color = Some(color);
            visuals.widgets.inactive.fg_stroke.color = color;
            h.ctx.set_visuals(visuals);
            let (galley, out) = h.frame(doc, true, &[], 0., vec![]);
            let row = &galley.rows[0];
            assert_eq!(row.text(), "A שלום مرحبا end");
            assert!(!row.visuals.mesh.vertices.is_empty());
            assert!(row.visuals.mesh.vertices.iter().all(|v| v.color == color));
            out.drop_without_applying_deltas();
        }
    }
}

#[test]
fn long_wrapped_paragraph_draws_only_visible_rows() {
    let mut docs = Documents::new(Path::new("test"));
    for writing in [true, false] {
        let text = (0..500)
            .map(|i| {
                format!(
                    "Station {i} — The café lights crossed the valley. A distant bell rang twice. "
                )
            })
            .collect::<String>();
        let doc = docs.open(EditorFile {
            path: if writing { "chapter.md" } else { "draft.rs" }.into(),
            contents: text.clone(),
        });
        let mut normal = Harness::new(false);
        let mut probe = Harness::new(true);
        probe.ctx.enable_accesskit();
        let spans = if writing {
            vec![]
        } else {
            // The fixture is prose, so parsing it as invalid Rust can exhaust
            // the highlighter budget before the viewport is exercised.
            text.match_indices("Station ")
                .map(|(offset, prefix)| {
                    let start = offset + prefix.len();
                    let end = start + text[start..].find(' ').unwrap();
                    (start..end, highlight::Role::Number)
                })
                .collect()
        };
        for y in [0., 1500., 3200.] {
            let (full, out) = normal.frame(doc, writing, &spans, y, vec![]);
            out.drop_without_applying_deltas();
            let (window, out) = probe.frame(doc, writing, &spans, y, vec![]);
            assert_eq!(window.rows.len(), full.rows.len());
            assert!(
                window.num_vertices < full.num_vertices / 4,
                "writing={writing}, y={y}"
            );
            for (a, b) in window.rows.iter().zip(&full.rows) {
                assert_eq!((a.pos, a.text()), (b.pos, b.text()));
                if b.rect().bottom() >= y && b.rect().top() < y + 480. {
                    assert_eq!(a.visuals.mesh, b.visuals.mesh);
                }
            }
            let tree = out.platform_output.accesskit_update.as_ref().unwrap();
            assert!(
                tree.nodes
                    .iter()
                    .filter_map(|(_, n)| n.value())
                    .collect::<String>()
                    .contains("Station 499")
            );
            out.drop_without_applying_deltas();
        }
    }
}

#[cfg(feature = "editor-load-probe")]
#[test]
#[ignore = "timing comparison, run serially with --nocapture"]
fn compare_wrapped_scrolling() {
    let mut docs = Documents::new(Path::new("benchmark"));
    let text = fixtures().1.replace('\n', " ");
    let doc = docs.open(EditorFile {
        path: "paragraph.md".into(),
        contents: text.clone(),
    });
    for probe in [false, true, true, false] {
        let mut h = Harness::new(probe);
        let (galley, out) = h.frame(doc, true, &[], 0., vec![]);
        out.drop_without_applying_deltas();
        let mut times = vec![];
        let mut peak = 0;
        for i in 1..=40 {
            let y = (galley.rect.height() - 480.) * i as f32 / 40.;
            let start = Instant::now();
            let (scrolled, out) = h.frame(doc, true, &[], y, vec![]);
            out.drop_without_applying_deltas();
            times.push(start.elapsed().as_micros());
            assert_eq!(scrolled.rows.len(), galley.rows.len());
            peak = peak.max(scrolled.num_vertices);
        }
        println!("viewport={probe} peak vertices={peak}");
        report(probe, "paragraph.md", text.len(), "scroll", times);
    }
}

#[test]
fn large_windows_bound_line_count_width_and_source_bytes() {
    assert!(eligible(&format!("{}\n", "x".repeat(128)).repeat(8200)));
    assert!(!eligible(&"x".repeat(513 * 1024)));
    assert!(!eligible(&"0123456789abcdef\n".repeat(32769)));
    assert!(!eligible(&format!("{}\n", "x".repeat(128)).repeat(11000)));
}

#[test]
fn offscreen_measurement_does_not_cache_the_whole_document_as_ink() {
    let mut docs = Documents::new(Path::new("measure"));
    let text: String = (0..1024)
        .map(|i| format!("pub fn buoy_{i}() {{}}\n"))
        .collect();
    let doc = docs.open(EditorFile {
        path: "buoys.rs".into(),
        contents: text,
    });
    let styles = highlight::spans(Grammar::Rust, doc.text(), || false).unwrap();
    let mut probe = Harness::new(true);
    for (offset, spans) in [(0., &[][..]), (12000., styles.as_slice())] {
        let (galley, output) = probe.frame(doc, false, spans, offset, vec![]);
        output.drop_without_applying_deltas();
        assert_eq!(galley.text(), doc.text());
        let cached = probe.ctx.fonts(|fonts| fonts.num_galleys_in_cache());
        // Allow two generations of visible and overscan blocks. Retaining
        // every measured paragraph would require at least 1024 entries.
        assert!(cached < 256, "cached {cached} layouts for a 480-point view");
        assert!(
            galley
                .rows
                .iter()
                .any(|row| row.rect().y_range().contains(offset + 50.)
                    && !row.visuals.mesh.vertices.is_empty())
        );
    }
}

#[test]
fn moving_syntax_window_releases_old_ink_metrics_but_pending_edits_reuse_them() {
    let mut docs = Documents::new(Path::new("pages"));
    let text = (0..1024)
        .map(|i| format!("pub fn buoy_{i}() {{}}\n"))
        .collect();
    let doc = docs.open(EditorFile {
        path: "buoys.rs".into(),
        contents: text,
    });
    let spans = highlight::spans(Grammar::Rust, doc.text(), || false).unwrap();
    let mut probe = Harness::new(true);
    let render = |h: &mut Harness, doc: &mut Document, roles: &[Span], top| {
        let (galley, output) = h.frame(doc, false, roles, top, vec![]);
        output.drop_without_applying_deltas();
        galley
    };
    let alternates = |h: &Harness| {
        h.viewport.as_ref().unwrap().recent[0]
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.alternate.is_some().then_some(i))
            .collect::<Vec<_>>()
    };
    render(&mut probe, doc, &[], 0.);
    let first = render(&mut probe, doc, &spans[..24], 0.);
    let styled = alternates(&probe);
    assert_eq!(styled.first(), Some(&0));
    render(&mut probe, doc, &[], 0.);
    assert_eq!(alternates(&probe), styled);
    render(&mut probe, doc, &spans[spans.len() - 24..], 12000.);
    let distant = alternates(&probe);
    assert!(!distant.is_empty() && distant.iter().all(|i| !styled.contains(i)));
    let back = render(&mut probe, doc, &spans[..24], 0.);
    assert_eq!(alternates(&probe), styled);
    assert_eq!(first.rows[0].visuals.mesh, back.rows[0].visuals.mesh);
    assert_eq!(first.rect, back.rect);
}

#[test]
fn whole_line_colour_changes_preserve_wrapping_ink_and_cursor_positions() {
    let mut docs = Documents::new(Path::new("pages"));
    let source = (0..64)
        .map(|i| match i {
            25 => "pub fn signal() {}\n".to_owned(),
            39 => "// שלום beacon\n".to_owned(),
            _ => format!("// {i} — 🌐 {}\n", "west ".repeat(22)),
        })
        .collect();
    let doc = docs.open(EditorFile {
        path: "harbour.rs".into(),
        contents: source,
    });
    let roles = highlight::spans(Grammar::Rust, doc.text(), || false).unwrap();
    let mut full = Harness::new(false);
    let mut probe = Harness::new(true);
    for spans in [&[][..], roles.as_slice(), &[], &roles] {
        for top in [0., 840., 1680.] {
            let (expected, output) = full.frame(doc, false, spans, top, vec![]);
            output.drop_without_applying_deltas();
            let (actual, output) = probe.frame(doc, false, spans, top, vec![]);
            output.drop_without_applying_deltas();
            assert_eq!(actual.rect, expected.rect);
            assert_eq!(actual.rows.len(), expected.rows.len());
            for (a, b) in actual.rows.iter().zip(&expected.rows) {
                assert_eq!((a.pos, a.size, a.text()), (b.pos, b.size, b.text()));
                if b.rect().bottom() >= top && b.rect().top() < top + 480. {
                    assert_eq!(a.visuals.mesh, b.visuals.mesh);
                }
            }
            for i in (0..doc.text().chars().count()).step_by(29) {
                let c = CCursor::new(i);
                assert_eq!(actual.pos_from_cursor(c), expected.pos_from_cursor(c));
            }
            let blocks = &probe.viewport.as_ref().unwrap().recent[0].blocks;
            assert!(blocks[0].alternate.is_none());
            if !spans.is_empty() {
                for block in blocks {
                    let text = block.metrics.galley.text();
                    assert_eq!(
                        block.alternate.is_some(),
                        text.contains("signal") || text.contains("שלום")
                    );
                }
            }
        }
    }
}
