//! Windows-only native clipboard check. Run by exact name in its own process.
use super::*;
use bevy::input::{
    ButtonState::{Pressed, Released},
    keyboard::{Key as NativeKey, KeyCode, KeyboardInput},
};
use windows::Win32::{
    Foundation::GENERIC_ALL, System::StationsAndDesktops::*,
    UI::WindowsAndMessaging::CWF_CREATE_ONLY,
};
use windows::core::{HSTRING, PCWSTR, w};

#[test]
#[ignore = "requires a dedicated Windows process with permission to create a window station"]
fn private_paste() {
    // Changing the window station is process-wide. Never run alongside other
    // tests, never switch the visible desktop and never fall back to its clipboard.
    const NAME: &str = "files::page::windows_clipboard::private_paste";
    let args: Vec<_> = std::env::args().collect();
    assert!(args.iter().any(|a| a == "--exact") && args.iter().any(|a| a == NAME));
    let name = HSTRING::from(format!("qt-private-{}", std::process::id()));
    // SAFETY: CREATE_ONLY bars reuse. The process owns both handles until
    // exit. No clipboard client exists until both isolation checks succeed.
    unsafe {
        let original = GetProcessWindowStation().unwrap();
        let private = CreateWindowStationW(&name, CWF_CREATE_ONLY, GENERIC_ALL.0, None).unwrap();
        assert_ne!(original, private);
        SetProcessWindowStation(private).unwrap();
        assert_eq!(GetProcessWindowStation().unwrap(), private);
        let desktop = CreateDesktopW(
            w!("ClipboardTest"),
            PCWSTR::null(),
            None,
            DESKTOP_CONTROL_FLAGS(0),
            GENERIC_ALL.0,
            None,
        )
        .unwrap();
        SetThreadDesktop(desktop).unwrap();
    }
    let mut owner = arboard::Clipboard::new().unwrap();
    let (mut app, window) = crate::shortcut_tests::keyboard();
    app.init_resource::<bevy_egui::EguiClipboard>();
    let mut paste = |value: &str| {
        owner.set_text(value.to_owned()).unwrap();
        for (key_code, logical_key, state) in [
            (KeyCode::ControlLeft, NativeKey::Control, Pressed),
            (KeyCode::KeyV, NativeKey::Character("v".into()), Pressed),
            (KeyCode::KeyV, NativeKey::Character("v".into()), Released),
            (KeyCode::ControlLeft, NativeKey::Control, Released),
        ] {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key,
                state,
                window,
                repeat: false,
                text: None,
            });
        }
        let events = crate::shortcut_tests::events(&mut app);
        assert!(
            matches!(events.as_slice(), [
            egui::Event::Key { key: Key::V, pressed: true, .. },
            egui::Event::Paste(s),
            egui::Event::Key { key: Key::V, pressed: false, .. }
        ] if s == value),
            "{events:?}"
        );
        events
    };

    for (value, expected, cursor) in [
        ("\n", "海\r\n霧\r\n", 2),
        ("\r\n", "海\r\n霧\r\n", 2),
        ("🌊\r\nÉ", "海🌊\r\nÉ霧\r\n", 4),
    ] {
        let mut docs = Documents::new(Path::new("test"));
        let original = "海 霧\r\n";
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: original.into(),
        });
        let mut page = Presentation::default();
        let mut selection = [1, 2];
        let mut entering = true;
        let ctx = egui::Context::default();
        let id = Id::new("private paste");
        let mut frame = |events, bytes: &str| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    if entering {
                        ui.memory_mut(|mem| mem.request_focus(id));
                    }
                    selection = page
                        .edit(ui, id, doc, egui::vec2(450., 180.), selection, entering)
                        .selection;
                    entering = false;
                },
            )
            .drop_without_applying_deltas();
            assert_eq!(doc.text(), bytes);
            selection.map(|at| Page::parse(bytes).unwrap().display(at))
        };
        frame(vec![], original);
        assert_eq!(frame(paste(value), expected), [cursor; 2]);
        assert_eq!(
            frame(
                vec![egui::Event::Text("X".into())],
                &expected.replace('霧', "X霧")
            ),
            [cursor + 1; 2]
        );
    }
    let mut query = String::new();
    let ctx = egui::Context::default();
    let id = Id::new("search");
    for events in [vec![], paste("海\n霧")] {
        ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.memory_mut(|mem| mem.request_focus(id));
                ui.add(egui::TextEdit::singleline(&mut query).id(id));
            },
        )
        .drop_without_applying_deltas();
    }
    assert_eq!(query, "海 霧");
}
