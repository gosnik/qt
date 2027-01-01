//! A disposable browser belongs to one visible manuscript dock. Only typed
//! actions reach it. Story JavaScript never gets an editor or filesystem API.
mod browser;
mod diagnostic;
mod direct;
use diagnostic::Diagnostic;
#[cfg(test)]
mod glass_test;
mod route;
use super::*;
use anyhow::Context;
use browser::Browser;
use std::{
    sync::{Arc, Weak, mpsc},
    time::Duration,
};

#[derive(serde::Deserialize)]
struct Field {
    label: String,
    value: String,
    selected: i32,
    options: Vec<String>,
    multiline: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    Start,
    Move,
    End,
}

const MAX_WHEEL_PIXELS: i32 = 4 * 640;

enum Action {
    Hold(Hold, [f32; 2]),
    HoldPath(Vec<[f32; 2]>, [f32; 2], bool),
    Direct(bool),
    Gesture(Vec<[f32; 2]>),
    Hover([f32; 2]),
    Leave,
    Scroll(i32),
    Wheel([f32; 2], i32),
    Insert(String),
    Text(usize, String),
    Select(usize, usize),
    Key(&'static str, u8),
    Review,
    ChangePin(Box<route::Change>),
    Source,
    Locate(diagnostic::Lookup),
    Reload,
    Refresh,
    Choice(usize),
    Back,
    Restart,
    Save,
    Resume,
}

struct Frame {
    insertion: Option<browser::Insertion>,
    direct: bool,
    temporary: Vec<[String; 3]>,
    fields: Vec<Field>,
    review: Option<route::Review>,
    source: Option<Issue>,
    lookup_failed: bool,
    options: Option<diagnostic::Options>,
    pixels: Option<egui::ColorImage>,
    links: Vec<Vec<[f32; 4]>>,
    clipped: bool,
    page: Page,
    history: Vec<String>,
    errors: Vec<Diagnostic>,
    back: bool,
    saved: bool,
}

pub(super) enum Runtime {
    SugarCube(Option<qt_novel::SugarCubeTheme>),
    Harlowe(Arc<qt_novel::HarloweReview>, Option<String>),
}

struct Game {
    insertion: Option<browser::Insertion>,
    direct: bool,
    origin: Option<f64>,
    route: route::Route,
    harlowe: bool,
    browser: Browser,
    width: u32,
    saved: bool,
}

fn held_path(
    browser: &mut Browser,
    width: u32,
    path: Vec<[f32; 2]>,
    endpoint: [f32; 2],
    end: bool,
) -> Result<()> {
    anyhow::ensure!(path.len() <= 64, "Gesture too long");
    for point in path {
        browser.hold(width, point, Hold::Move)?;
    }
    if end {
        browser.hold(width, endpoint, Hold::End)?;
        browser.ready()?;
    }
    Ok(())
}

impl Game {
    #[cfg(test)]
    fn new(html: String, width: u32, harlowe: bool) -> Result<Self> {
        Self::open(html, width, harlowe, None)
    }

    fn open(html: String, width: u32, harlowe: bool, owner: Option<Weak<()>>) -> Result<Self> {
        Ok(Self {
            insertion: None,
            direct: false,
            origin: None,
            route: Default::default(),
            browser: Browser::open(html, width, harlowe, owner)?,
            harlowe,
            width,
            saved: false,
        })
    }
    fn step(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Direct(enabled) => {
                anyhow::ensure!(self.harlowe, "Direct input requires Harlowe");
                if !enabled {
                    self.browser.leave()?;
                }
                self.direct = enabled;
            }
            Action::Leave
            | Action::Hold(..)
            | Action::HoldPath(..)
            | Action::Gesture(_)
            | Action::Hover(_)
            | Action::Scroll(_)
            | Action::Wheel(..)
            | Action::Insert(_)
                if !self.direct =>
            {
                anyhow::bail!("Open the direct story viewport first")
            }
            Action::Hold(phase, point) => {
                self.browser.hold(self.width, point, phase)?;
                if phase == Hold::End {
                    self.browser.ready()?;
                }
            }
            Action::HoldPath(path, endpoint, end) => {
                held_path(&mut self.browser, self.width, path, endpoint, end)?;
            }
            Action::Gesture(path) => {
                self.browser.pointer(self.width, &path, true)?;
                std::thread::sleep(Duration::from_millis(100));
                self.browser.ready()?;
            }
            Action::Leave => self.browser.leave()?,
            Action::Hover(point) => self.browser.pointer(self.width, &[point], false)?,
            Action::Scroll(delta) => {
                self.browser
                    .scroll(self.width, [self.width as f32 / 2., 320.], delta)?
            }
            Action::Wheel(point, delta) => self.browser.scroll(self.width, point, delta)?,
            Action::Insert(text) => self.insertion = Some(self.browser.insert(&text)?),
            Action::ChangePin(..)
            | Action::Locate(..)
            | Action::Source
            | Action::Review
            | Action::Refresh => return Ok(()),
            Action::Text(i, text) => self.browser.type_text(i, &text)?,
            Action::Key(key, code) => self.browser.key(key, code)?,
            Action::Select(i, option) => {
                self.browser.eval(&format!("(()=>{{const e=window.__qtFields[{i}]; if(!e?.isConnected || e.disabled || !e.options?.[{option}] || e.options[{option}].disabled)throw Error(); e.focus(); e.selectedIndex={option}; for(const type of ['input','change'])e.dispatchEvent(new Event(type,{{bubbles:true}}))}})()"))?;
            }
            Action::Reload => return self.browser.reload(),
            Action::Choice(index) if self.harlowe => {
                self.browser.eval(&format!("(()=>{{const node=window.__qtChoices[{index}];if(!node?.isConnected)throw Error();node.click()}})()"))?;
                std::thread::sleep(Duration::from_millis(150));
                self.browser.ready()?;
            }
            Action::Back if self.harlowe => {
                self.browser
                    .eval("document.querySelector('tw-sidebar tw-icon[title=Undo]').click()")?;
                std::thread::sleep(Duration::from_millis(150));
            }
            Action::Restart if self.harlowe => {
                self.route = Default::default();
                self.browser
                    .eval("sessionStorage.removeItem('Saved Session')")?;
                self.browser.reload()?;
            }
            Action::Save | Action::Resume if self.harlowe => {
                anyhow::bail!("Use this story's save and load links.")
            }
            Action::Choice(index) => {
                self.browser.eval(&format!(
                    "document.querySelectorAll('.passage a')[{index}].click()"
                ))?;
            }
            Action::Back => {
                self.browser
                    .eval("document.querySelector('#history-backward').click()")?;
            }
            Action::Save => {
                self.browser.eval("SugarCube.Save.browser.slot.save(0)")?;
                self.saved = true;
            }
            Action::Resume => {
                self.browser.eval("(async()=>{await SugarCube.Save.browser.slot.load(0); SugarCube.Engine.show()})()")?;
            }
            Action::Restart => {
                self.browser.eval("SugarCube.State.reset()")?;
                self.browser.eval("sessionStorage.clear()")?;
                self.browser.reload()?;
            }
        }
        Ok(())
    }
    #[cfg(test)]
    fn frame(&mut self) -> Result<Frame> {
        self.capture_frame(None)
    }

    fn capture_frame(&mut self, input: Option<browser::DuringCapture<'_>>) -> Result<Frame> {
        let result = self.browser.eval(if self.harlowe {
            include_str!("player/harlowe.js")
        } else {
            include_str!("player/frame.js")
        })?;
        let page = Page {
            passage: result["passage"]
                .as_str()
                .context("Missing passage")?
                .into(),
            prose: result["prose"].as_str().context("Missing text")?.into(),
            variables: serde_json::from_value(result["variables"].clone())?,
            choices: serde_json::from_value(result["choices"].clone())?,
        };
        let height = result["height"]
            .as_u64()
            .context("Missing height")?
            .clamp(64, 2048) as u32;
        let pixels = self
            .browser
            .capture(height, self.width, self.direct, input)?;
        if self.harlowe {
            let depth = result["depth"].as_u64().context("No visit index")? as usize;
            let origin = result["origin"].as_f64();
            if origin != self.origin && depth == 0 {
                self.route = Default::default();
            }
            self.origin = origin;
            self.route.observe(
                depth,
                &page,
                result["truncated"].as_bool() != Some(false)
                    || result["errors"].as_array().is_none_or(|e| !e.is_empty()),
            );
        }
        Ok(Frame {
            insertion: self.insertion.take(),
            direct: self.direct,
            temporary: serde_json::from_value(result["temporary"].clone()).unwrap_or_default(),
            fields: if self.harlowe {
                serde_json::from_value(result["fields"].clone())?
            } else {
                Vec::new()
            },
            review: None,
            source: None,
            lookup_failed: false,
            options: None,
            pixels: Some(pixels),
            history: serde_json::from_value(result["history"].clone()).unwrap_or_default(),
            errors: serde_json::from_value(result["errors"].clone()).unwrap_or_default(),
            clipped: result["height"].as_u64().is_some_and(|h| h > 2048),
            links: serde_json::from_value(result["links"].clone())?,
            page,
            back: result["back"] == true,
            saved: self.saved,
        })
    }
}

pub(super) struct Player {
    // The browser holds only a weak reference. Closing a tab interrupts
    // startup and reload even before the worker begins reading commands.
    lifetime: Arc<()>,
    controls: direct::Controls,
    sampling: bool,
    pointer_pending: bool,
    last_sample: Option<std::time::Instant>,
    pub(super) jump: Option<Issue>,
    expanded: bool,
    harlowe: bool,
    testing: bool,
    worker: std::thread::JoinHandle<()>,
    commands: mpsc::SyncSender<Action>,
    // Acknowledgements without pixels release the passive input slot while
    // keeping the last verified view. Release always produces a full frame.
    frames: mpsc::Receiver<Result<Option<Frame>>>,
    view: Option<(Frame, egui::TextureHandle)>,
    waiting: bool,
    notice: String,
}
impl Player {
    pub(super) fn start(
        ui: &egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &Files,
        draft: Draft,
        runtime: Runtime,
    ) -> Result<Self> {
        let reservation = files
            .reserve_version()
            .context("Save open edits and wait for pending changes first.")?;
        // One passive frame, one press/motion and one final release.
        let (commands, rx) = mpsc::sync_channel(3);
        let (tx, frames) = mpsc::channel();
        let width = ui.available_width().clamp(240., 900.) as u32;
        let ctx = ui.ctx().clone();
        let engine = engine.clone();
        let binding = binding.clone();
        let harlowe = matches!(runtime, Runtime::Harlowe(..));
        let testing = matches!(runtime, Runtime::Harlowe(_, Some(_)));
        let lifetime = Arc::new(());
        let owner = Arc::downgrade(&lifetime);
        let worker = std::thread::Builder::new()
            .name("qt-story-player".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let check = || {
                        authorize(&engine, &binding, ActionKind::Publishing)()
                            .map_err(anyhow::Error::msg)
                    };
                    let html = {
                        let _lease = check()?;
                        let _reservation = reservation;
                        match &runtime {
                            Runtime::Harlowe(review, entry) => draft.source.harlowe_player_html(
                                &draft.path,
                                &draft.edits,
                                review,
                                entry.as_deref(),
                            )?,
                            Runtime::SugarCube(theme) => draft.source.sugarcube_player_html(
                                &draft.path,
                                &draft.edits,
                                theme.as_ref(),
                            )?,
                        }
                    };
                    let mut game = Game::open(html, width, harlowe, Some(owner))?;
                    let validate = || -> Result<_> {
                        let lease = check()?;
                        match &runtime {
                            Runtime::Harlowe(review, _) => {
                                review.check_playback_files(&draft.source, &draft.path)?
                            }
                            Runtime::SugarCube(Some(theme)) => {
                                theme.check_playback_files(&draft.source, &draft.path)?
                            }
                            Runtime::SugarCube(None) => anyhow::ensure!(
                                draft.source.matches_disk(&draft.path)?,
                                "Story changed. Reimport before continuing."
                            ),
                        }
                        Ok(lease)
                    };
                    let mut held = false;
                    let mut reviewing = false;
                    let mut change = None;
                    let mut source = false;
                    let mut locate: Option<diagnostic::Lookup> = None;
                    let mut refresh = false;
                    loop {
                        let mut deferred = None;
                        // Only passive direct screenshots can overlap pointer input.
                        // Keep all browser operations on this worker and revalidate
                        // each action. Other commands retain their FIFO positions.
                        let mut service = |browser: &mut Browser| -> Result<()> {
                            if deferred.is_some() {
                                return Ok(());
                            }
                            let action = match rx.try_recv() {
                                Ok(a) => a,
                                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    anyhow::bail!("Player closed")
                                }
                            };
                            let _lease = validate()?;
                            match action {
                                Action::Hold(Hold::Start, point) => {
                                    browser.hold(width, point, Hold::Start)?;
                                    held = true;
                                }
                                Action::HoldPath(path, endpoint, end) => {
                                    held_path(browser, width, path, endpoint, end)?;
                                    held = !end;
                                    if end {
                                        // Release needs a fresh, post-input frame.
                                        deferred = Some(Action::Refresh);
                                        return Ok(());
                                    }
                                }
                                other => {
                                    deferred = Some(other);
                                    return Ok(());
                                }
                            }
                            tx.send(Ok(None))
                                .map_err(|_| anyhow::anyhow!("Player closed"))?;
                            ctx.request_repaint();
                            Ok(())
                        };
                        let input: Option<browser::DuringCapture<'_>> = if refresh && game.direct {
                            Some(&mut service)
                        } else {
                            None
                        };
                        let mut frame = game.capture_frame(input)?;
                        {
                            let _lease = validate()?;
                            if source {
                                frame.source = Some(Issue {
                                    passage: Some(frame.page.passage.as_str().into()),
                                    line: None,
                                    span: None,
                                    choice: None,
                                    message: String::new(),
                                });
                            }
                            if let Some(request) = locate.take()
                                && testing
                            {
                                request.resolve(&mut frame, &draft);
                            }
                            if reviewing {
                                frame.review = Some(route::Review::new(
                                    &game.route,
                                    &engine,
                                    &draft,
                                    &runtime,
                                    change.take(),
                                    _lease.require(ActionKind::StoryContext).is_ok(),
                                ));
                            }
                            if tx.send(Ok(Some(frame))).is_err() {
                                return Ok(());
                            }
                        }
                        ctx.request_repaint();
                        loop {
                            match deferred
                                .take()
                                .map(Ok)
                                .unwrap_or_else(|| rx.recv_timeout(Duration::from_secs(1)))
                            {
                                Ok(action) => {
                                    let _lease = validate()?;
                                    match &action {
                                        Action::Hold(phase, _) => held = *phase != Hold::End,
                                        Action::HoldPath(_, _, end) => held = !end,
                                        _ => {}
                                    }
                                    let input_only = matches!(
                                        action,
                                        Action::Hold(Hold::Start | Hold::Move, _)
                                            | Action::HoldPath(_, _, false)
                                    );
                                    refresh = matches!(action, Action::Refresh);
                                    source = matches!(action, Action::Source);
                                    reviewing = matches!(action, Action::Review);
                                    if let Action::ChangePin(request) = action {
                                        reviewing = true;
                                        change = Some(*request);
                                    } else if let Action::Locate(request) = action {
                                        locate = Some(request);
                                    } else {
                                        game.step(action)?;
                                    }
                                    // The next pointer event need not wait for a PNG.
                                    // Each command still runs under its own validated lease.
                                    if input_only {
                                        if tx.send(Ok(None)).is_err() {
                                            return Ok(());
                                        }
                                        ctx.request_repaint();
                                        continue;
                                    }
                                    break;
                                }
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    // A visible hold sends periodic samples. Stop the
                                    // private browser if the UI stops servicing it.
                                    anyhow::ensure!(
                                        !held,
                                        "Story input interrupted. Reopen the player."
                                    );
                                    drop(validate()?);
                                }
                                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                            }
                        }
                    }
                };
                if let Err(e) = run() {
                    let _ = tx.send(Err(e));
                    ctx.request_repaint();
                }
            })?;
        Ok(Self {
            lifetime,
            controls: Default::default(),
            sampling: false,
            pointer_pending: false,
            last_sample: None,
            jump: None,
            expanded: false,
            worker,
            harlowe,
            testing,
            commands,
            frames,
            view: None,
            waiting: true,
            notice: String::new(),
        })
    }
    /// Only a name from the active source may leave the private player.
    pub(super) fn location(&self, draft: &Draft) -> String {
        let mode = if self.testing { "Test" } else { "Play" };
        let name = self.view.as_ref().and_then(|(frame, _)| {
            draft
                .source
                .passages()
                .iter()
                .find(|p| p.name == frame.page.passage)
        });
        match name {
            Some(p) => format!("{} / {mode} / {}", draft.source.title(), p.name),
            None => format!("{} / {mode}", draft.source.title()),
        }
    }

    // Only called from desktop shutdown. Ordinary tab changes simply drop
    // the sender so the browser closes asynchronously.
    pub(super) fn shutdown(self) {
        drop(self.lifetime);
        drop(self.commands);
        drop(self.frames);
        let _ = self.worker.join();
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Result<bool> {
        // Cancel by disposing the private player, never by synthesizing a
        // successful click in an unfocused story.
        if self.controls.cancel_live_gesture(ui) {
            return Ok(false);
        }
        match self.frames.try_recv() {
            Ok(result) => {
                if let Some(mut frame) = result? {
                    if frame.source.is_some() {
                        self.jump = frame.source.take();
                        return Ok(false);
                    }
                    if let Some(result) = frame.insertion {
                        self.controls.inserted(result);
                    }
                    let pixels = frame.pixels.take().context("Missing browser image")?;
                    self.view = Some((
                        frame,
                        ui.ctx()
                            .load_texture("Twine", pixels, egui::TextureOptions::LINEAR),
                    ));
                    // Breadcrumb and Companion render before the player receives its frame.
                    ui.ctx().request_repaint();
                    if !std::mem::take(&mut self.sampling) {
                        self.waiting = false;
                    }
                } else {
                    // An input acknowledgement may overtake a passive frame.
                    self.pointer_pending = false;
                    ui.ctx().request_repaint();
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("Twine player stopped"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if !self.expanded {
            if ui
                .add_enabled(
                    !self.controls.active_live_gesture(),
                    egui::Button::new("Expand player"),
                )
                .clicked()
            {
                self.expanded = true;
            }
            return self.surface(ui);
        }
        let mut open = true;
        let mut result = Ok(true);
        let shown = egui::Window::new("Story player")
            .id(ui.id().with("story-window"))
            .open(&mut open)
            .default_size(egui::vec2(650., 660.))
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                result = self.surface(ui);
            });
        if self.controls.active_live_gesture() && (!open || shown.and_then(|r| r.inner).is_none()) {
            return Ok(false);
        }
        self.expanded = open;
        result
    }

    fn surface(&mut self, ui: &mut egui::Ui) -> Result<bool> {
        ui.strong(if self.testing {
            "Harlowe 3.3.9 · Test"
        } else if self.harlowe {
            "Harlowe 3.3.9 · Play"
        } else {
            "SugarCube 2.37.3 · private playtest"
        });
        if ui.button("Back to passage").clicked() {
            return Ok(false);
        }
        let interactive = ui.is_enabled();
        // Keep the scroll extent and link positions stable until the next capture.
        if self.waiting {
            if self.view.is_none() {
                ui.spinner();
                return Ok(true);
            }
            ui.disable();
        }
        let Some((frame, texture)) = &mut self.view else {
            return Ok(true);
        };
        let mut action = None;
        let holding = self.controls.active_live_gesture();
        ui.horizontal_wrapped(|ui| {
            if holding {
                ui.disable();
            }
            if ui
                .add_enabled(frame.back, egui::Button::new("Back"))
                .clicked()
            {
                action = Some(Action::Back);
            }
            if ui.button("Restart").clicked() {
                action = Some(Action::Restart);
            }
            if self.harlowe {
                if ui.button("Reload").clicked() {
                    action = Some(Action::Reload);
                }
                if ui
                    .button(if frame.direct {
                        "Standard view"
                    } else {
                        "Interact directly"
                    })
                    .clicked()
                {
                    self.controls = Default::default();
                    action = Some(Action::Direct(!frame.direct));
                }
                if ui.button("Refresh view").clicked() {
                    action = Some(Action::Refresh);
                }
                return;
            }
            if ui.button("Save position").clicked() {
                action = Some(Action::Save);
            }
            if ui
                .add_enabled(frame.saved, egui::Button::new("Resume"))
                .clicked()
            {
                action = Some(Action::Resume);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if holding {
                ui.disable();
            }
            ui.label(&frame.page.passage);
            if self.harlowe && ui.button("Open passage source").clicked() {
                action = Some(Action::Source);
            }
        });
        if frame.direct {
            if let Some(input) = self.controls.show(
                ui,
                texture,
                &frame.page.prose,
                interactive && self.waiting,
                !self.sampling && !self.pointer_pending && action.is_none(),
                !self.pointer_pending && action.is_none(),
            ) && action.is_none()
            {
                action = Some(input);
            }
        } else {
            if self.harlowe {
                ui.weak("Use the story’s save links. Closing the player clears this private browser and its slots.");
                if ui.button("Review route for Story Memory").clicked() {
                    action = Some(Action::Review);
                }
                if let Some(route) = &mut frame.review
                    && let Some(change) = route.ui(ui)
                {
                    action = Some(Action::ChangePin(Box::new(change)));
                }
                for (i, field) in frame.fields.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        if field.selected < 0 && field.options.is_empty() {
                            ui.label(&field.label);
                            let input = if field.multiline {
                                egui::TextEdit::multiline(&mut field.value)
                            } else {
                                egui::TextEdit::singleline(&mut field.value)
                            };
                            let response =
                                ui.add(input.desired_width(ui.available_width()).char_limit(16384));
                            if ui.button("Apply text").clicked()
                                || (response.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                action = Some(Action::Text(i, field.value.clone()));
                            }
                        } else {
                            egui::ComboBox::from_id_salt("option")
                                .selected_text(
                                    field
                                        .options
                                        .get(field.selected as usize)
                                        .unwrap_or(&field.label),
                                )
                                .show_ui(ui, |ui| {
                                    for (index, label) in field.options.iter().enumerate() {
                                        if ui
                                            .selectable_label(index as i32 == field.selected, label)
                                            .clicked()
                                        {
                                            action = Some(Action::Select(i, index));
                                        }
                                    }
                                });
                        }
                    });
                }
                ui.collapsing("Story keyboard", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (name, code) in [
                            ("Tab", 9),
                            ("Enter", 13),
                            ("Escape", 27),
                            ("ArrowUp", 38),
                            ("ArrowDown", 40),
                        ] {
                            if ui.button(name).clicked() {
                                action = Some(Action::Key(name, code));
                            }
                        }
                    });
                });
                if self.testing {
                    ui.collapsing("Test · temporary variables", |ui| {
                        if frame.temporary.is_empty() {
                            ui.weak("No scoped values reported by Harlowe.");
                        }
                        for [scope, name, value] in &frame.temporary {
                            ui.monospace(format!("_{name} · {scope} = {value}"));
                        }
                    });
                }
                for error in &frame.errors {
                    ui.colored_label(ui.visuals().error_fg_color, &error.message);
                    if self.testing {
                        for (enclosing, text, label) in [
                            (false, &error.expression, "Find expression in source"),
                            (true, &error.enclosing, "Find enclosing expression"),
                        ] {
                            if !text.is_empty() {
                                if enclosing {
                                    ui.weak("Rendered inside");
                                }
                                ui.monospace(text);
                                if ui.button(label).clicked() {
                                    action = Some(Action::Locate(
                                        error.lookup(&frame.page.passage, enclosing),
                                    ));
                                }
                            }
                        }
                    } else {
                        ui.weak("Use Test to inspect expressions.");
                    }
                }
                if frame.lookup_failed {
                    ui.weak("The error changed or this expression has no exact match. Check the enclosing expression or open the passage.");
                }
                if let Some(options) = &frame.options
                    && let Some(selection) = options.ui(ui)
                {
                    action = Some(selection);
                }
                if !frame.history.is_empty() {
                    ui.collapsing("Visit history", |ui| ui.label(frame.history.join(" → ")));
                }
            }
            if self.harlowe {
                ui.horizontal_wrapped(|ui| {
                    for (i, label) in frame.page.choices.iter().enumerate() {
                        if ui.button(label).clicked() {
                            action = Some(Action::Choice(i));
                        }
                    }
                });
            }
            let image = ui.add(
                egui::Image::new(&*texture)
                    .fit_to_exact_size(
                        texture.size_vec2()
                            * (ui.available_width() / texture.size_vec2().x).min(1.6),
                    )
                    .alt_text(&frame.page.prose),
            );
            let scale = image.rect.size() / texture.size_vec2();
            for (index, rects) in frame.links.iter().enumerate() {
                let Some(label) = frame.page.choices.get(index) else {
                    continue;
                };
                for (line, [x, y, w, h]) in rects.iter().copied().enumerate() {
                    let bounds = egui::Rect::from_min_size(
                        image.rect.min + egui::vec2(x, y) * scale,
                        egui::vec2(w, h) * scale,
                    )
                    .intersect(image.rect);
                    if !bounds.is_positive() {
                        continue;
                    }
                    let hit = ui
                        .interact(bounds, image.id.with((index, line)), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    hit.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Link, true, label)
                    });
                    if hit.hovered() || hit.has_focus() {
                        ui.painter().line_segment(
                            [bounds.left_bottom(), bounds.right_bottom()],
                            egui::Stroke::new(1., ui.visuals().hyperlink_color),
                        );
                    }
                    if hit.clicked() {
                        action = Some(Action::Choice(index));
                    }
                }
            }
            if frame.clipped {
                ui.weak("Long passage · expand full text for all choices.");
            }
            egui::CollapsingHeader::new("Full text, choices and variables")
                .default_open(frame.clipped)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(&frame.page.prose).wrap());
                    for (i, label) in frame.page.choices.iter().enumerate() {
                        if ui.button(label).clicked() {
                            action = Some(Action::Choice(i));
                        }
                    }
                    for (key, value) in &frame.page.variables {
                        ui.monospace(format!("${key} = {value}"));
                    }
                });
        }
        if holding && (!self.controls.visible || !ui.is_enabled()) {
            return Ok(false);
        }
        if !self.notice.is_empty() {
            ui.weak(&self.notice);
        }
        if let Some(action) = action {
            self.notice = if matches!(action, Action::Save) {
                "Saved until you leave this player".into()
            } else {
                String::new()
            };
            // Disabling the image for hover loses the next click and can
            // trigger a leave/re-enter loop when egui enables it again.
            // A motion acknowledgement has no pixels and owns its own slot.
            let pointer = matches!(
                action,
                Action::Hold(Hold::Start | Hold::Move, _) | Action::HoldPath(_, _, false)
            );
            let passive = (holding && matches!(action, Action::Refresh))
                || matches!(action, Action::Hover(_) | Action::Leave);
            if matches!(action, Action::Hold(..) | Action::HoldPath(..)) {
                self.last_sample = Some(std::time::Instant::now());
            }
            self.commands
                .try_send(action)
                .map_err(|_| anyhow::anyhow!("Player unavailable"))?;
            if pointer {
                self.pointer_pending = true;
            } else if passive {
                self.sampling = true;
            } else {
                self.waiting = true;
            }
        } else if frame.direct
            && self.controls.sampling()
            && ui.is_enabled()
            && self.controls.visible
            && !self.waiting
            && !self.sampling
            && !self.pointer_pending
            && ui.input(|i| i.focused && !i.pointer.any_down())
        {
            let interval = self.controls.interval();
            let remaining = self.last_sample.map_or(Duration::ZERO, |last| {
                interval.saturating_sub(last.elapsed())
            });
            if remaining.is_zero() {
                self.commands
                    .try_send(Action::Refresh)
                    .map_err(|_| anyhow::anyhow!("Player unavailable"))?;
                self.sampling = true;
                self.last_sample = Some(std::time::Instant::now());
            } else {
                ui.ctx().request_repaint_after(remaining);
            }
        }
        Ok(true)
    }
}

#[test]
#[ignore = "requires a sandboxed Chrome or Chromium installation"]
fn stock_trace_in_private_player() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/sugarcube-roundtrip.twee")
        .canonicalize()?;
    let source = TwineSource::open(&path)?;
    let html = source.sugarcube_player_html(&path, &BTreeMap::new(), None)?;
    let mut game = Game::new(html.clone(), 280, false)?;
    let read_saves = "[localStorage.getItem('qt-test'),sessionStorage.getItem('qt-test')]";
    let saves = serde_json::json!(["qt-local-quiet-bay-42790", "qt-session-reef-52018"]);
    assert_eq!(
        game.browser.eval(read_saves)?,
        serde_json::json!([null, null])
    );
    let trace: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../qt-novel/tests/fixtures/sugarcube-original.json"
    ))?;
    let mut choices = Vec::<String>::new();
    for visit in trace["trace"].as_array().unwrap() {
        match visit["action"].as_str().unwrap() {
            "Start" => (),
            "Restart" => game.step(Action::Restart)?,
            "Back" => game.step(Action::Back)?,
            "Resume" => game.step(Action::Resume)?,
            label => {
                if label == "Unlock" {
                    game.step(Action::Save)?;
                }
                game.step(Action::Choice(
                    choices
                        .iter()
                        .position(|s| s == label)
                        .context("Missing choice")?,
                ))?;
            }
        }
        let frame = game.frame()?;
        let p = frame.page;
        assert_eq!(p.passage, visit["passage"]);
        assert_eq!(p.prose, visit["prose"]);
        assert_eq!(p.variables["coins"], visit["coins"]);
        assert_eq!(p.variables["key"], visit["key"]);
        assert_eq!(serde_json::json!(p.choices), visit["choices"]);
        assert_eq!(frame.links.len(), p.choices.len());
        for link in &frame.links {
            assert!(!link.is_empty(), "Link not visible at {}", p.passage);
            for [_, y, w, h] in link {
                assert!(
                    *w > 0. && *h > 0. && y + h <= frame.pixels.as_ref().unwrap().height() as f32,
                    "Clipped choice at {}",
                    p.passage
                );
            }
        }
        choices = p.choices;
    }
    let home = game.browser.profile().to_owned();
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    #[cfg(unix)]
    assert_eq!(home.metadata()?.permissions().mode() & 0o777, 0o700);
    assert_eq!(
        game.browser.eval("location.origin")?,
        "https://qt-story.invalid"
    );
    assert_eq!(game.browser.eval("Promise.all(['https://example.invalid/', 'file:///etc/hosts','http://127.0.0.1/'].map(url=>fetch(url).then(()=>false,()=>true)))")?,serde_json::json!([true,true,true]));
    // SugarCube Restart deliberately clears session storage. Probe a plain
    // reload after that part of the stock trace has completed.
    game.browser.eval("localStorage.setItem('qt-test','qt-local-quiet-bay-42790');sessionStorage.setItem('qt-test','qt-session-reef-52018');true")?;
    game.browser.reload()?;
    assert_eq!(game.browser.eval(read_saves)?, saves);
    // The fixture owns this fresh profile. Check Web Storage while the
    // browser is running so successful TempDir cleanup cannot mask writes.
    std::thread::sleep(Duration::from_secs(7));
    let mut profile = home.clone();
    #[cfg(windows)]
    profile.push("player");
    profile.push("profile/Default");
    assert!(profile.is_dir(), "Expected the test browser profile");
    assert_eq!(game.browser.eval(read_saves)?, saves);
    for folder in ["Local Storage/leveldb", "Session Storage"] {
        let db = profile.join(folder);
        if !db.try_exists()? {
            continue;
        }
        for entry in std::fs::read_dir(db)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && matches!(
                    entry.path().extension().and_then(|ext| ext.to_str()),
                    Some("log" | "ldb")
                )
            {
                let bytes = std::fs::read(entry.path())?;
                for marker in saves.as_array().unwrap() {
                    let value = marker.as_str().unwrap().as_bytes();
                    assert!(
                        !bytes.windows(value.len()).any(|chunk| chunk == value),
                        "Private test value persisted in {folder}"
                    );
                }
            }
        }
    }
    drop(game);
    assert!(
        !home.try_exists()?,
        "Private player profile remained after closing"
    );
    let mut fresh = Game::new(html, 280, false)?;
    assert_eq!(
        fresh.browser.eval(read_saves)?,
        serde_json::json!([null, null])
    );
    let profile = fresh.browser.profile().to_owned();
    drop(fresh);
    assert!(!profile.try_exists()?);
    Ok(())
}

#[test]
#[ignore = "requires a sandboxed Chrome or Chromium installation"]
fn harlowe_trace_in_private_player() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/harlowe-roundtrip.twee")
        .canonicalize()?;
    let story = TwineSource::open(&path)?;
    let gate = &story
        .passages()
        .iter()
        .find(|p| p.name == "Signal Gate")
        .unwrap()
        .body;
    for (changes, expected) in [
        (
            BTreeMap::new(),
            include_str!("../../../../qt-novel/tests/fixtures/harlowe-stock-reference.json"),
        ),
        (
            BTreeMap::from([(
                "Signal Gate".into(),
                gate.replace("_threshold to 2", "_threshold to 3")
                    .replace("glows by", "shines above"),
            )]),
            include_str!("../../../../qt-novel/tests/fixtures/harlowe-edited.json"),
        ),
    ] {
        let trace: serde_json::Value = serde_json::from_str(expected)?;
        let review = story.review_harlowe(&path, &changes)?;
        let html = story.harlowe_player_html(&path, &changes, &review, None)?;
        let mut game = Game::new(html, 380, true)?;
        let profile = game.browser.profile().to_owned();
        let mut choices = Vec::<String>::new();
        for visit in trace["trace"].as_array().unwrap() {
            let action = visit["action"].as_str().unwrap();
            match action {
                "Start" => (),
                "Reload session" => game.step(Action::Reload)?,
                _ => {
                    let label = match action {
                        "Restart" => "Restart story",
                        "Signal again without lantern" => "Signal again",
                        "Leave without lantern" | "Leave with lantern" => "Leave",
                        other => other,
                    };
                    let index = choices
                        .iter()
                        .position(|c| c == label)
                        .with_context(|| format!("Missing {label} after {choices:?}"))?;
                    game.step(Action::Choice(index))?;
                }
            }
            let frame = game.frame().with_context(|| format!("After {action}"))?;
            assert!(frame.errors.is_empty(), "{action}: {:?}", frame.errors);
            assert_eq!(
                serde_json::json!(frame.page.choices),
                visit["links"],
                "{action}"
            );
            assert_eq!(frame.page.prose, visit["prose"], "{action}");
            if !visit["signals"].is_null() {
                assert_eq!(
                    frame.page.variables["signals"], visit["signals"],
                    "{action}"
                );
            }
            let counts = game.route.counts();
            match action {
                "Start" | "Restart" => assert_eq!(counts, [1]),
                "Take the lantern" | "Walk past" => assert_eq!(counts, [1, 1]),
                "Read the sign" => assert_eq!(counts, [1, 2]),
                "Undo crossing" => assert_eq!(
                    counts.len(),
                    trace["threshold"].as_u64().unwrap() as usize + 2
                ),
                _ => (),
            }
            assert_eq!(frame.links.len(), frame.page.choices.len());
            choices = frame.page.choices;
        }
        drop(game);
        assert!(!profile.exists());
        let html = story.harlowe_player_html(&path, &changes, &review, Some("Quay"))?;
        let mut test = Game::new(html, 480, true)?;
        let frame = test.frame()?;
        assert_eq!(frame.page.passage, "Quay");
        assert!(!frame.page.choices.iter().any(|c| c == "Load test slot"));
        assert_eq!(
            test.browser
                .eval("!!document.querySelector('tw-debugger')")?,
            true
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires sandboxed Chromium"]
fn reviewed_inline_image_in_private_player() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("story.twee");
    std::fs::write(
        &path,
        include_str!("../../../../qt-novel/tests/fixtures/sugarcube-roundtrip.twee"),
    )?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([37, 91, 142]))
        .save(dir.path().join("lamp.png"))?;
    let source = TwineSource::open(&path)?;
    let quay = source.passages().iter().find(|p| p.name == "Quay").unwrap();
    let changes = BTreeMap::from([("Quay".into(), format!("[img[lamp.png]]\n{}", quay.body))]);
    let review = source.review_theme(&path, &changes)?;
    let html = source.sugarcube_player_html(&path, &changes, Some(&review))?;
    let mut game = Game::new(html, 320, false)?;
    let frame = game.frame()?;
    assert_eq!(
        game.browser
            .eval("document.querySelector('.passage img').naturalWidth")?,
        4
    );
    let wreck = frame
        .page
        .choices
        .iter()
        .position(|c| c == "Search the wreck")
        .context("Missing choice beside PNG")?;
    game.step(Action::Choice(wreck))?;
    assert_eq!(game.frame()?.page.passage, "Gate");
    Ok(())
}

#[cfg(all(test, windows))]
pub(super) fn with_test_slot(save: bool, while_open: impl FnOnce() -> Result<()>) -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/harlowe-roundtrip.twee")
        .canonicalize()?;
    let story = TwineSource::open(&path)?;
    let changes = BTreeMap::new();
    let review = story.review_harlowe(&path, &changes)?;
    let html = story.harlowe_player_html(&path, &changes, &review, None)?;
    let mut game = Game::new(html, 480, true)?;
    let mut frame = game.frame()?;
    ensure!(frame.page.passage == "Quay" && frame.errors.is_empty());
    ensure!(!frame.page.choices.iter().any(|c| c == "Load test slot"));
    ensure!(
        game.browser
            .eval("localStorage.getItem('qt-exit-check') === null")?
            == true
    );
    if save {
        for label in ["Take the lantern", "Save test slot"] {
            let index = frame
                .page
                .choices
                .iter()
                .position(|c| c == label)
                .with_context(|| format!("Missing {label}"))?;
            game.step(Action::Choice(index))?;
            frame = game.frame()?;
            ensure!(frame.errors.is_empty());
        }
        ensure!(frame.page.passage == "Signal Gate" && frame.page.prose.contains("Saved."));
        ensure!(game.browser.eval("localStorage.setItem('qt-exit-check','saved'); localStorage.getItem('qt-exit-check')")? == "saved");
    }
    while_open()
}
