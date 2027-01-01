//! Exercise the production picker and editor without a window or OS input.
use super::*;
use egui::{
    Event,
    accesskit::{Action, ActionRequest, Role, TreeId, TreeUpdate},
};

fn command(key: Key, alt: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            command: true,
            ctrl: !cfg!(target_os = "macos"),
            mac_cmd: cfg!(target_os = "macos"),
            alt,
            shift: false,
        },
    }
}

fn click(tree: &TreeUpdate, label: &str) -> Option<Event> {
    let (id, _) = tree.nodes.iter().find(|(_, n)| {
        n.label() == Some(label) && !n.is_disabled() && n.supports_action(Action::Click)
    })?;
    Some(Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: *id,
        data: None,
    }))
}

#[test]
fn picture_from_accessible_controls_preserves_source_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let draft = Path::new("chapters/draft.md");
    let asset = "art/Sea chart (2).png";
    let picture = root.join("chapters").join(asset);
    std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(4, 2, image::Rgb([12, 80, 140]))
        .save(&picture)
        .unwrap();
    let raw = "Café **tide**.\r\n\r\nNext.\r\n";
    std::fs::write(root.join(draft), raw).unwrap();
    let access = EditorFiles::open(root).unwrap();
    let engine = qt_core::Engine::builder(qt_core::config::AgentHome::new(root.join("home")), root)
        .startup_migrations(false)
        .build()
        .unwrap();
    let mut docs = Documents::new(root);
    let doc = docs.open(access.load(draft).unwrap());
    let id = Id::new(("document", doc.id(), doc.session()));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut page = Presentation::default();
    let mut selection = [2; 2];
    let mut first = true;
    let mut frame = |event: Option<Event>| {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720., 600.),
            )),
            events: event.into_iter().collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            if std::mem::take(&mut first) {
                ui.memory_mut(|m| m.request_focus(id));
            }
            let restore = page.toolbar(ui, doc, &mut selection, &engine, Some(&access));
            selection = page
                .edit(ui, id, doc, egui::vec2(680., 420.), selection, restore)
                .selection;
            if restore {
                ui.memory_mut(|m| m.request_focus(id));
            }
        });
        let tree = out.platform_output.accesskit_update.take().unwrap();
        out.drop_without_applying_deltas();
        (tree, doc.text().to_owned(), selection)
    };
    assert!(click(&frame(None).0, "Picture").is_some());
    frame(Some(command(Key::J, true)));
    frame(None);
    frame(Some(Event::Text("海 chart".into())));
    let expected = raw.replace("Next.", &format!("![海 chart](<{asset}>)\r\n\r\nNext."));
    for label in [asset, "Insert picture"] {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let (tree, text, _) = frame(None);
            assert_eq!(text, raw);
            if let Some(action) = click(&tree, label) {
                frame(Some(action));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "missing {label}: {:?}",
                tree.nodes
                    .iter()
                    .filter_map(|(_, n)| n.label())
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    let selected = loop {
        let (tree, text, selected) = frame(None);
        if text == expected && tree.focus == id.accesskit_id() {
            let editor = tree.nodes.iter().find(|(k, _)| *k == tree.focus).unwrap();
            assert_eq!(editor.1.role(), Role::MultilineTextInput);
            break selected;
        }
        assert!(
            Instant::now() < deadline,
            "Unexpected draft {text:?} or missing editor focus"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let start = expected.split('海').next().unwrap().chars().count();
    assert_eq!(selected, [start, start + "海 chart".chars().count()]);
    assert_eq!(frame(Some(command(Key::Z, false))).1, raw);
    assert_eq!(frame(Some(command(Key::Y, false))).1, expected);
    assert_eq!(std::fs::read(root.join(draft)).unwrap(), raw.as_bytes());
}
