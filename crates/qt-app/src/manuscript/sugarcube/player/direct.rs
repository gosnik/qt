//! Author-controlled input for the sandboxed page. No global input hooks or
//! clipboard bridge. On-demand drags replay on release. Live holds span frames.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Playback {
    #[default]
    OnDemand,
    Live,
    Continuous,
}

#[derive(Default)]
pub(super) struct Controls {
    playback: Playback,
    motion_sent: bool,
    pub(super) visible: bool,
    pub(super) held: Option<(std::time::Instant, [f32; 2])>,
    path: Vec<[f32; 2]>,
    inside: bool,
    wheel: f32,
    scrolling: bool,
    hover: Option<([f32; 2], f64)>,
    text: String,
    insertion_hint: Option<&'static str>,
}

fn pressed_in(events: &[egui::Event], rect: egui::Rect) -> Option<(usize, egui::Pos2)> {
    events
        .iter()
        .enumerate()
        .find_map(|(index, event)| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } if rect.contains(*pos) => Some((index, *pos)),
            _ => None,
        })
}

// Stop at the first release. Preserve the origin until a queued press
// actually reaches Chromium, then keep the most recent 64 positions.
fn append_motion(
    path: &mut Vec<[f32; 2]>,
    previous: [f32; 2],
    events: &[egui::Event],
    point: impl Fn(egui::Pos2) -> [f32; 2],
    keep_origin: bool,
) -> bool {
    // A capture or press acknowledgement may span multiple UI passes.
    // Compare against the newest queued move, not just the last sent point.
    let mut previous = path.last().copied().unwrap_or(previous);
    for event in events {
        let (pos, released) = match event {
            egui::Event::PointerMoved(pos) => (*pos, false),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => (*pos, true),
            _ => continue,
        };
        let next = point(pos);
        if next != previous {
            if path.len() == 64 {
                path.remove(usize::from(keep_origin));
            }
            path.push(next);
            previous = next;
        }
        if released {
            return true;
        }
    }
    false
}

impl Controls {
    pub(super) fn inserted(&mut self, result: browser::Insertion) {
        use browser::Insertion;
        self.insertion_hint = match result {
            Insertion::NoField => {
                Some("Select a text field in the story, then choose Insert text.")
            }
            Insertion::Unconfirmed => {
                Some("Check the story field. It may have accepted only part of your text.")
            }
            Insertion::Inserted => {
                self.text.clear();
                None
            }
        };
    }

    pub(super) fn sampling(&self) -> bool {
        self.playback != Playback::OnDemand
    }

    pub(super) fn interval(&self) -> Duration {
        Duration::from_millis(if self.playback == Playback::Continuous {
            50
        } else {
            250
        })
    }

    pub(super) fn active_live_gesture(&self) -> bool {
        self.held.is_some() || (self.sampling() && !self.path.is_empty())
    }

    pub(super) fn cancel_live_gesture(&self, ui: &egui::Ui) -> bool {
        self.active_live_gesture()
            && !ui.input(|i| {
                i.focused && i.pointer.interact_pos().is_some() && !i.key_pressed(egui::Key::Escape)
            })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        texture: &egui::TextureHandle,
        prose: &str,
        waiting: bool,
        can_sample: bool,
        can_move: bool,
    ) -> Option<Action> {
        let mut action = None;
        let holding = self.active_live_gesture();
        ui.horizontal_wrapped(|ui| {
            for (mode, label, help) in [
                (Playback::Live, "Live view", "Sample delayed effects up to four times a second while visible."),
                (Playback::Continuous, "Continuous", "Follow motion up to 20 times a second while visible. Uses more power. Uncheck to pause."),
            ] {
                let mut enabled = self.playback == mode;
                if ui.add_enabled(!holding, egui::Checkbox::new(&mut enabled,label)).on_hover_text(help).changed() {
                    self.playback = if enabled { mode } else { Playback::OnDemand };
                }
            }
        });
        match self.playback {
            Playback::Live => {
                ui.weak("Sampling visible changes · pause to inspect a frame. The story clock keeps running.");
            }
            Playback::Continuous => {
                ui.weak("Following motion · brief changes may be missed. Pausing keeps the story clock running.");
            }
            Playback::OnDemand => {}
        }
        ui.weak(if self.sampling() {
            "Press and hold in the story. Drags update while held. Losing focus ends a held playtest."
        } else {
            "Click, drag or scroll in the story. Pause over an item to hover. Drags replay on release."
        });
        ui.horizontal_wrapped(|ui| {
            if holding {
                ui.disable();
            }
            if ui.button("Scroll up").clicked() {
                action = Some(Action::Scroll(-440));
            }
            if ui.button("Scroll down").clicked() {
                action = Some(Action::Scroll(440));
            }
            if ui.button("Tab").clicked() {
                action = Some(Action::Key("Tab", 9));
            }
            if ui.button("Enter").clicked() {
                action = Some(Action::Key("Enter", 13));
            }
        });
        ui.collapsing("Text and keys", |ui| {
            if holding {
                ui.disable();
            }
            if let Some(hint) = self.insertion_hint {
                ui.colored_label(ui.visuals().warn_fg_color, hint);
            } else {
                ui.weak("Focus a story field first. Only text you send here reaches the story.");
            }
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.text)
                        .char_limit(4096)
                        .hint_text("Text for focused control"),
                )
                .changed()
            {
                self.insertion_hint = None;
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.text.is_empty(), egui::Button::new("Insert text"))
                    .clicked()
                {
                    action = Some(Action::Insert(self.text.clone()));
                }
                for (label, key, code) in [
                    ("Space", " ", 32),
                    ("Backspace", "Backspace", 8),
                    ("Escape", "Escape", 27),
                    ("Left", "ArrowLeft", 37),
                    ("Up", "ArrowUp", 38),
                    ("Right", "ArrowRight", 39),
                    ("Down", "ArrowDown", 40),
                ] {
                    if ui.button(label).clicked() {
                        action = Some(Action::Key(key, code));
                    }
                }
            });
        });
        let size = texture.size_vec2();
        let response = ui.add(
            egui::Image::new(texture)
                .fit_to_exact_size(size * (ui.available_width() / size.x).min(1.6))
                .sense(egui::Sense::click_and_drag())
                .alt_text(prose),
        );
        self.visible = ui.is_rect_visible(response.rect);
        let point = |p: egui::Pos2| {
            let local = ((p - response.rect.min) / response.rect.size() * size)
                .clamp(egui::Vec2::ZERO, size - egui::Vec2::splat(1.));
            [local.x, local.y]
        };
        // Take only the vertical component before the enclosing dock consumes
        // it. egui has already normalized line/page units and separated zoom.
        // The image is disabled until Chromium returns the previous capture.
        // Keep at most four viewport heights during that wait, with subpixel
        // motion carried over instead of rounded away on every trackpad event.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        if (ui.is_enabled() || (waiting && self.scrolling))
            && action.is_none()
            && !holding
            && response.contains_pointer()
            && ui.input(|i| i.focused && !i.pointer.any_down() && !i.pointer.any_released())
            && let Some(pos) = pointer
            && response.rect.intersect(ui.clip_rect()).contains(pos)
        {
            let delta = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            self.wheel = (self.wheel - delta * size.y / response.rect.height())
                .clamp(-MAX_WHEEL_PIXELS as f32, MAX_WHEEL_PIXELS as f32);
            if !waiting && self.wheel.abs() >= 1. {
                let pixels = self.wheel.trunc();
                self.wheel -= pixels;
                self.scrolling = true;
                self.hover = None;
                self.inside = true;
                return Some(Action::Wheel(point(pos), pixels as i32));
            }
        } else {
            self.wheel = 0.;
        }
        if !ui.is_enabled() {
            return action;
        }
        self.scrolling = false;
        let primary = egui::PointerButton::Primary;
        if let Some((last, previous)) = self.held {
            // Process only this press. The same frame can also contain
            // movement over a different control after the release.
            let released = ui.input(|i| {
                append_motion(&mut self.path, previous, &i.events, point, false)
                    || !i.pointer.primary_down()
            });
            let xy = self.path.last().copied().unwrap_or(previous);
            if released {
                self.held = None;
                return Some(Action::HoldPath(std::mem::take(&mut self.path), xy, true));
            }
            let remaining = self.interval().saturating_sub(last.elapsed());
            if can_move {
                // Keep captures on their own clock. A motion acknowledgement
                // schedules another UI pass, so a due capture follows promptly.
                // When a screenshot takes longer than the interval, alternating
                // queued motion and capture keeps either from starving the other.
                if can_sample && remaining.is_zero() && (self.path.is_empty() || self.motion_sent) {
                    self.motion_sent = false;
                    self.held = Some((std::time::Instant::now(), previous));
                    return Some(Action::Refresh);
                }
                if !self.path.is_empty() {
                    self.motion_sent = true;
                    self.held = Some((last, xy));
                    return Some(Action::HoldPath(std::mem::take(&mut self.path), xy, false));
                }
            }
            if !remaining.is_zero() {
                ui.ctx().request_repaint_after(remaining);
            }
            return None;
        }
        if self.sampling() && ui.input(|i| i.focused) {
            // When a capture is in flight, remember the press even before it
            // crosses egui's drag threshold. A release can arrive before the
            // capture reply, when press_origin() is no longer available.
            if response.is_pointer_button_down_on()
                && ui.input(|i| i.pointer.primary_down())
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                && response.rect.contains(origin)
            {
                let start = point(origin);
                self.hover = None;
                self.inside = true;
                if self.path.first() != Some(&start) {
                    self.path.clear();
                    self.path.push(start);
                }
                if let Some(pos) = response.interact_pointer_pos() {
                    let next = point(pos);
                    if self.path.last() != Some(&next) {
                        if self.path.len() == 64 {
                            self.path.remove(1);
                        }
                        self.path.push(next);
                    }
                }
                if !can_move {
                    return None;
                }
                self.motion_sent = false;
                self.held = Some((std::time::Instant::now(), start));
                self.path.remove(0);
                return Some(Action::Hold(Hold::Start, start));
            }
            if ui.input(|i| i.pointer.primary_released()) {
                // A whole drag can be delivered in one egui update. Only use
                // this widget's own gesture, never a press on a nearby control.
                let owns_gesture =
                    response.drag_stopped_by(primary) || response.clicked_by(primary);
                let viewport = response.rect.intersect(ui.clip_rect());
                ui.input(|i| {
                    let mut events = i.events.as_slice();
                    if self.path.is_empty()
                        && owns_gesture
                        && let Some((index, origin)) = pressed_in(events, viewport)
                    {
                        self.path.push(point(origin));
                        events = &events[index + 1..];
                    }
                    if let Some(previous) = self.path.last().copied() {
                        append_motion(&mut self.path, previous, events, point, true);
                    }
                });
                if !self.path.is_empty() {
                    return Some(Action::Gesture(std::mem::take(&mut self.path)));
                }
            }
        }
        if response.clicked_by(primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                action = Some(Action::Gesture(vec![point(pos)]));
            }
        } else if response.dragged_by(primary) || response.drag_stopped_by(primary) {
            if response.drag_started_by(primary)
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            {
                self.path = vec![point(origin)];
            }
            if let Some(pos) = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                && !self.path.is_empty()
            {
                if self.path.len() >= 64 {
                    self.path.remove(1);
                }
                self.path.push(point(pos));
            }
            if response.drag_stopped_by(primary) && !self.path.is_empty() {
                action = Some(Action::Gesture(std::mem::take(&mut self.path)));
            }
        } else if response.hovered()
            && !ui.input(|i| i.pointer.any_down())
            && let Some(pos) = response.hover_pos()
        {
            let xy = point(pos);
            let now = ui.input(|i| i.time);
            match self.hover {
                Some((old, due)) if old == xy => {
                    if now >= due && can_sample {
                        action = Some(Action::Hover(xy));
                        self.hover = Some((xy, f64::INFINITY));
                    } else if due.is_finite() && now < due {
                        ui.ctx()
                            .request_repaint_after(Duration::from_secs_f64(due - now));
                    }
                }
                _ => {
                    self.hover = Some((xy, now + 0.32));
                    ui.ctx().request_repaint_after(Duration::from_millis(325));
                }
            }
        } else {
            self.hover = None;
            self.path.clear();
            if self.inside
                && can_sample
                && !response.hovered()
                && action.is_none()
                && !ui.input(|i| i.pointer.any_down())
            {
                self.inside = false;
                action = Some(Action::Leave);
            }
        }
        if matches!(action, Some(Action::Hover(_) | Action::Gesture(_))) {
            self.inside = true;
        }
        action
    }
}

#[test]
fn wheel_over_scaled_story_preserves_parent_input_and_bounds_pending_motion() {
    let ctx = egui::Context::default();
    let texture = ctx.load_texture(
        "story",
        egui::ColorImage::filled([800, 640], egui::Color32::BLACK),
        Default::default(),
    );
    let mut controls = Controls::default();
    let mut frame = |pos: egui::Pos2, focused, waiting, delta| {
        let input = egui::RawInput {
            focused,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400., 900.),
            )),
            events: vec![egui::Event::PointerMoved(pos)],
            ..Default::default()
        };
        let mut result = None;
        let mut output = ctx.run_ui(input, |ui| {
            ui.input_mut(|i| i.smooth_scroll_delta = egui::vec2(3., delta));
            if waiting {
                ui.disable();
            }
            let action = controls.show(ui, &texture, "", waiting, true, true);
            let remaining = ui.input(|i| i.smooth_scroll_delta());
            result = Some((action, remaining));
        });
        output.textures_delta.clear();
        result.unwrap()
    };
    let inside = egui::pos2(100., 320.);
    frame(inside, true, false, 0.);
    let (action, left) = frame(inside, true, false, -20.);
    assert_eq!(left, egui::vec2(3., 0.));
    let Some(Action::Wheel([x, y], amount)) = action else {
        panic!("expected wheel");
    };
    assert!((160.0..230.).contains(&x) && (100.0..640.).contains(&y));
    assert!((40..=45).contains(&amount));
    let (waiting, left) = frame(inside, true, true, -10000.);
    assert!(waiting.is_none());
    assert_eq!(left.y, 0.);
    assert!(matches!(
        frame(inside, true, false, 0.).0,
        Some(Action::Wheel(_, MAX_WHEEL_PIXELS))
    ));
    frame(inside, true, true, 20.);
    assert_eq!(frame(inside, false, true, 20.).1.y, 20.);
    assert!(!matches!(
        frame(inside, true, false, 0.).0,
        Some(Action::Wheel(..))
    ));
    assert_eq!(frame(egui::pos2(100., 800.), true, false, 20.).1.y, 20.);
}

#[test]
fn unfocused_pending_live_release_cancels_before_dispatch() {
    let ctx = egui::Context::default();
    let mut controls = Controls {
        playback: Playback::Live,
        path: vec![[10., 5.]],
        ..Default::default()
    };
    let input = egui::RawInput {
        focused: false,
        events: vec![egui::Event::PointerButton {
            pos: egui::pos2(20., 5.),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        assert!(controls.cancel_live_gesture(ui));
        // The player returns before invoking show or dispatching any action.
        assert_eq!(controls.path, [[10., 5.]]);
        controls.playback = Playback::OnDemand;
        assert!(!controls.cancel_live_gesture(ui));
    });
    output.textures_delta.clear();
}

#[test]
fn pending_motion_stops_at_first_release_and_preserves_press_origin() {
    fn button(x: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: egui::pos2(x, 5.),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    let viewport = egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(100., 100.));
    let events = vec![
        button(10., true),
        egui::Event::PointerMoved(egui::pos2(20., 5.)),
        button(30., false),
        egui::Event::PointerMoved(egui::pos2(90., 5.)),
    ];
    let (index, origin) = pressed_in(&events, viewport).unwrap();
    let map = |p: egui::Pos2| [p.x, p.y];
    let mut path = vec![map(origin)];
    assert!(append_motion(
        &mut path,
        map(origin),
        &events[index + 1..],
        map,
        true
    ));
    assert_eq!(path, [[10., 5.], [20., 5.], [30., 5.]]);
    assert!(pressed_in(&[button(101., true), button(10., false)], viewport).is_none());

    // While the previous capture was pending the pointer moved once.
    // Release at that point must not replay the move. A return to the
    // original press, on the other hand, is a real second movement.
    for x in [50., 10.] {
        let mut pending = vec![[50., 5.]];
        assert!(append_motion(
            &mut pending,
            [10., 5.],
            &[button(x, false)],
            map,
            false
        ));
        assert_eq!(pending.len(), if x == 50. { 1 } else { 2 });
        assert_eq!(pending.last(), Some(&[x, 5.]));
    }

    let mut path = vec![[10., 5.]];
    let mut long: Vec<_> = (11..=90)
        .map(|x| egui::Event::PointerMoved(egui::pos2(x as f32, 5.)))
        .collect();
    long.push(button(95., false));
    long.push(egui::Event::PointerMoved(egui::pos2(99., 5.)));
    assert!(append_motion(&mut path, [10., 5.], &long, map, true));
    assert_eq!(path.len(), 64);
    assert_eq!(path[0], [10., 5.]);
    assert_eq!(path.last(), Some(&[95., 5.]));
    assert!(!path.contains(&[99., 5.]));
}

#[test]
#[ignore = "requires sandboxed Chromium"]
fn direct_viewport_uses_native_coordinates_and_stays_private() -> Result<()> {
    fn center(game: &mut Game, id: &str) -> Result<[f32; 2]> {
        let pos=game.browser.eval(&format!("(()=>{{const r=document.getElementById('{id}').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]}})()"))?;
        Ok(serde_json::from_value(pos)?)
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/harlowe-instruments.twee")
        .canonicalize()?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let review = source.review_harlowe(&path, &edits)?;
    let html = source.harlowe_player_html(&path, &edits, &review, None)?;
    let mut game = Game::new(html, 320, true)?;
    assert!(game.step(Action::Gesture(vec![[10., 10.]])).is_err());
    assert!(game.step(Action::Wheel([1., 1.], 1)).is_err());
    game.step(Action::Direct(true))?;
    game.step(Action::Insert("no field".into()))?;
    assert_eq!(game.frame()?.insertion, Some(browser::Insertion::NoField));
    assert!(game.step(Action::Wheel([320., 10.], 1)).is_err());
    assert!(game.step(Action::Wheel([1., 1.], i32::MIN)).is_err());
    let frame = game.frame()?;
    assert_eq!(frame.pixels.unwrap().size, [320, 640]);
    assert!(frame.errors.is_empty(), "{:?}", frame.errors);
    let lamp = center(&mut game, "beacon")?;
    game.step(Action::Hover(lamp))?;
    assert!(game.frame()?.page.prose.contains("Lens ready"));
    game.step(Action::Leave)?;
    assert!(game.frame()?.page.prose.contains("Lens resting"));
    game.step(Action::Gesture(vec![lamp]))?;
    assert!(game.frame()?.page.prose.contains("Lamp lit"));
    game.step(Action::Key("Enter", 13))?;
    assert!(game.frame()?.page.prose.contains("Lens rotated"));
    let [x, y] = center(&mut game, "aperture")?;
    game.step(Action::Gesture(vec![[x - 80., y], [x, y], [x + 80., y]]))?;
    let reading = game
        .browser
        .eval("Number(document.getElementById('aperture').value)")?;
    assert!(reading.as_u64().unwrap() > 70, "{reading}");
    let field = center(&mut game, "note")?;
    game.step(Action::Gesture(vec![field]))?;
    assert_eq!(game.frame()?.insertion, None);
    game.step(Action::Insert(" 🌊 Étoile".into()))?;
    assert_eq!(game.frame()?.insertion, Some(browser::Insertion::Inserted));
    assert!(game.frame()?.page.prose.contains("Étoile"));
    game.browser.eval(
        "(()=>{const e=document.getElementById('note'); e.addEventListener('beforeinput', ev=>ev.preventDefault(), {once:true})})()",
    )?;
    game.step(Action::Insert(" blocked".into()))?;
    assert_eq!(
        game.frame()?.insertion,
        Some(browser::Insertion::Unconfirmed)
    );
    game.step(Action::Insert(" again".into()))?;
    assert_eq!(game.frame()?.insertion, Some(browser::Insertion::Inserted));
    let result = game.frame()?;
    assert_eq!(result.insertion, None);
    assert!(result.page.prose.contains("again") && !result.page.prose.contains("blocked"));
    let offscreen = center(&mut game, "signal")?;
    assert!(offscreen[1] > 640.);
    assert!(game.step(Action::Gesture(vec![lamp, offscreen])).is_err());
    for _ in 0..2 {
        game.step(Action::Scroll(440))?;
        let _ = game.frame()?;
    }
    let signal = center(&mut game, "signal")?;
    assert!((0.0..640.).contains(&signal[1]), "{signal:?}");
    game.step(Action::Gesture(vec![signal]))?;
    assert!(game.frame()?.page.prose.contains("Ship answered"));
    assert_eq!(
        game.browser.eval("window.open('about:blank') === null")?,
        true
    );
    game.step(Action::Direct(false))?;
    let restored = game.frame()?;
    assert!(restored.page.prose.contains("Ship answered"));
    assert_eq!(restored.page.choices, ["Leave"]);
    game.step(Action::Choice(0))?;
    assert_eq!(game.frame()?.page.passage, "Shore");
    Ok(())
}

#[test]
#[ignore = "requires sandboxed Chromium"]
fn direct_reveal_native_coordinates() -> Result<()> {
    fn link(game: &mut Game, label: &str) -> Result<serde_json::Value> {
        let label = serde_json::to_string(label)?;
        game.browser.eval(&format!(
            r#"(()=>{{
                const el = Array.from(document.querySelectorAll('tw-passage tw-link'))
                    .find(e => e.textContent.trim() === {label});
                if (!el) throw Error('Missing link');
                const r = el.getBoundingClientRect();
                const x = r.x + r.width/2, y = r.y + r.height/2;
                return {{x,y,left:r.left,top:r.top,width:r.width,height:r.height,
                    html:el.outerHTML.slice(0,512),
                    center:document.elementFromPoint(x,y)?.outerHTML.slice(0,256)}};
            }})()"#
        ))
    }

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/harlowe-roundtrip.twee")
        .canonicalize()?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let review = source.review_harlowe(&path, &edits)?;
    let html = source.harlowe_player_html(&path, &edits, &review, None)?;
    let mut results = Vec::new();
    for case in ["center", "left", "inside", "above"] {
        let mut game = Game::new(html.clone(), 730, true)?;
        game.step(Action::Direct(true))?;
        let take = link(&mut game, "Take the lantern")?;
        let point = |r: &serde_json::Value| -> Result<[f32; 2]> {
            Ok([
                r["x"].as_f64().context("Missing x")? as f32,
                r["y"].as_f64().context("Missing y")? as f32,
            ])
        };
        game.step(Action::Gesture(vec![point(&take)?]))?;
        let gate = game.frame()?;
        assert_eq!(gate.page.passage, "Signal Gate");
        assert!(
            !gate
                .page
                .prose
                .contains("The last ferry is called Bracken.")
        );
        let bounds = link(&mut game, "Read the sign")?;
        let mut target = point(&bounds)?;
        match case {
            "left" => target[0] = bounds["left"].as_f64().context("Missing left")? as f32 + 1.,
            "inside" => target = [172., 199.],
            "above" => target = [172., 175.],
            _ => {}
        }
        eprintln!("case={case} bounds={bounds} target={target:?}");
        game.step(Action::Gesture(vec![target]))?;
        let frame = game.frame()?;
        eprintln!(
            "passage={} prose={:?} variables={:?}",
            frame.page.passage, frame.page.prose, frame.page.variables
        );
        results.push(
            frame
                .page
                .prose
                .contains("The last ferry is called Bracken."),
        );
    }
    assert_eq!(
        results,
        [true, true, true, false],
        "native reveal at tested coordinates"
    );
    Ok(())
}

#[test]
#[ignore = "requires sandboxed Chromium"]
fn live_hold_keeps_native_pointer_down_until_release() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/harlowe-instruments.twee")
        .canonicalize()?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let review = source.review_harlowe(&path, &edits)?;
    let html = source.harlowe_player_html(&path, &edits, &review, None)?;
    let mut game = Game::new(html, 320, true)?;
    game.step(Action::Direct(true))?;
    let point: [f32; 2] = serde_json::from_value(game.browser.eval("(()=>{const r=document.getElementById('hold-control').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()")?)?;
    assert!(game.browser.hold(320, point, Hold::End).is_err());
    assert!(game.browser.hold(320, point, Hold::Move).is_err());
    assert!(
        game.browser
            .hold(320, [320., point[1]], Hold::Start)
            .is_err()
    );
    game.step(Action::Hold(Hold::Start, point))?;
    assert!(game.browser.hold(320, point, Hold::Start).is_err());
    assert!(game.browser.pointer(320, &[point], true).is_err());
    assert!(game.browser.leave().is_err());
    assert!(game.browser.hold(321, point, Hold::Move).is_err());
    game.step(Action::Hold(Hold::Move, [point[0] + 1., point[1]]))?;
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(game.frame()?.page.prose.contains("Held"));
    game.step(Action::Hold(Hold::End, point))?;
    assert!(game.frame()?.page.prose.contains("Released"));
    assert!(game.browser.hold(320, point, Hold::End).is_err());

    game.browser.eval("window.__qtDragEvents=[];document.addEventListener('mousemove', e => {if(e.buttons===1) window.__qtDragEvents.push([e.clientX,e.clientY])})")?;
    game.step(Action::Hold(Hold::Start, point))?;
    let first = [point[0].floor() + 2., point[1].floor()];
    let last = [point[0].floor() + 5., point[1].floor()];
    game.step(Action::HoldPath(vec![first, last], last, true))?;
    let events: Vec<[f32; 2]> =
        serde_json::from_value(game.browser.eval("window.__qtDragEvents")?)?;
    assert_eq!(events, vec![first, last]);
    game.browser.eval("window.__qtDragEvents=[]")?;
    game.step(Action::Hold(Hold::Start, point))?;
    game.step(Action::HoldPath(vec![], point, true))?;
    let stationary: Vec<[f32; 2]> =
        serde_json::from_value(game.browser.eval("window.__qtDragEvents")?)?;
    assert!(stationary.is_empty());
    Ok(())
}
