//! Desktop controls for the Qt gateway's media and background jobs.

mod sound_tools;
mod voice_cast;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use egui::{ComboBox, Context, DragValue, ScrollArea, TextEdit, Ui};
use qt_runtime::Runtime;
use serde_json::{Value, json};
use sound_tools::{SoundSpace, SoundTools};
use tokio_util::sync::CancellationToken;
use voice_cast::Character;

use crate::{
    model_jobs_client::Config,
    projects::picker::{Kind, Picker},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Video,
    Speech,
    SoundEffect,
    Image,
    Edit,
    Model3d,
    Custom,
}

impl Operation {
    const ALL: [Self; 6] = [
        Self::Video,
        Self::Speech,
        Self::Image,
        Self::Edit,
        Self::Model3d,
        Self::Custom,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Speech => "Speech",
            Self::SoundEffect => "Sound effects",
            Self::Image => "Image",
            Self::Edit => "Image edit",
            Self::Model3d => "3D model",
            Self::Custom => "Custom request",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Video => "/v1/videos/generations",
            Self::Speech => "/v1/audio/speech",
            Self::SoundEffect => "/v1/audio/sound-effects",
            Self::Image => "/v1/images/generations",
            Self::Edit => "/v1/images/edits",
            Self::Model3d => "/v1/3d/generations",
            Self::Custom => "/v1/chat/completions",
        }
    }

    fn matches(self, model: &Value) -> bool {
        let worker = model["worker"].as_str().unwrap_or_default();
        match self {
            Self::Video => worker == "magi2",
            Self::Speech => {
                model["media"]["endpoint"] == self.path() || matches!(worker, "speech" | "voxcpm")
            }
            Self::SoundEffect => {
                model["media"]["endpoint"] == self.path() || worker == "stable-audio-3"
            }
            Self::Image | Self::Edit => matches!(
                worker,
                "image" | "flux2" | "pornworks-sdxl" | "pornworks-pony"
            ),
            Self::Model3d => matches!(worker, "hunyuan3d-2.1" | "trellis2" | "pixal3d"),
            Self::Custom => true,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Video => "mp4",
            Self::Speech | Self::SoundEffect => "wav",
            Self::Model3d => "glb",
            _ => "json",
        }
    }
}

#[derive(Clone, Copy)]
struct EffectDuration {
    min: f32,
    max: f32,
    default: f32,
}

impl EffectDuration {
    fn advertised(model: &Value) -> Option<Self> {
        let duration = &model["media"]["duration"];
        let min = duration["min"].as_f64()? as f32;
        let max = duration["max"].as_f64()? as f32;
        if !(min.is_finite() && max.is_finite() && min > 0.0 && min <= max) {
            return None;
        }
        let default = duration["default"].as_f64().unwrap_or(3.0) as f32;
        Some(Self {
            min,
            max,
            default: default.clamp(min, max),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    FirstFrame,
    GuideAudio,
    ReferenceImage,
    ReferenceVideo,
    ReferenceAudio,
    Voice,
    Continuation,
    Image,
    Mask,
    File,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Self::FirstFrame => "First frame",
            Self::GuideAudio => "Guide audio",
            Self::ReferenceImage => "Reference image",
            Self::ReferenceVideo => "Reference video",
            Self::ReferenceAudio => "Reference audio",
            Self::Voice => "Voice reference",
            Self::Continuation => "Continuation audio",
            Self::Image => "Image",
            Self::Mask => "Mask",
            Self::File => "Attachment",
        }
    }
}

struct Attachment {
    path: PathBuf,
    role: Role,
    video_audio: bool,
}

struct Job {
    id: String,
    model: String,
    state: String,
    error: Option<String>,
    config: Config,
    save_as: String,
    busy: bool,
}

impl Job {
    fn active(&self) -> bool {
        matches!(self.state.as_str(), "queued" | "running" | "cancelling")
    }
}

enum Event {
    Models(u64, Result<Value, String>),
    Submitted(Result<Job, String>),
    Statuses(Vec<(String, Result<Value, String>)>),
    Cancelled(String, Result<(), String>),
    Saved(String, PathBuf, Result<(), String>),
    Previewed(Result<(), String>),
    Cast(Result<Vec<Character>, String>, bool),
}

pub(super) struct ModelJobs {
    open: bool,
    config: Config,
    operation: Operation,
    models: Vec<Value>,
    model: String,
    prompt: String,
    prompt_text: String,
    voice: String,
    language: String,
    instructions: String,
    seed: String,
    seconds: f32,
    width: u32,
    height: u32,
    steps: u32,
    path: String,
    custom: String,
    files: Vec<Attachment>,
    picker: Picker,
    manual: String,
    retrieval: Option<String>,
    jobs: Vec<Job>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    next_poll: Instant,
    refreshing: bool,
    editing: bool,
    notice: Option<(String, bool)>,
    model_request: u64,
    preview: Option<CancellationToken>,
    character: String,
    cast: Vec<Character>,
    cast_requested: bool,
    cast_busy: bool,
    exported_audio: bool,
}

impl Default for ModelJobs {
    fn default() -> Self {
        let (tx, rx) = async_channel::unbounded();
        Self {
            open: false,
            config: Config::from_env(),
            operation: Operation::Video,
            models: vec![],
            model: "magi-2".into(),
            prompt: String::new(),
            prompt_text: String::new(),
            voice: "Ryan".into(),
            language: "Auto".into(),
            instructions: String::new(),
            seed: String::new(),
            seconds: 2.0,
            width: 320,
            height: 192,
            steps: 4,
            path: Operation::Custom.path().into(),
            custom: "{\n  \"messages\": [{\"role\": \"user\", \"content\": \"\"}]\n}".into(),
            files: vec![],
            picker: Picker::default(),
            manual: String::new(),
            retrieval: None,
            jobs: vec![],
            tx,
            rx,
            next_poll: Instant::now(),
            refreshing: false,
            editing: false,
            notice: None,
            model_request: 0,
            preview: None,
            character: String::new(),
            cast: Vec::new(),
            cast_requested: false,
            cast_busy: false,
            exported_audio: false,
        }
    }
}

/// The workbench package owns access to the pane. Each project has separate
/// forms, local tools and job history.
pub(super) struct SoundWorkshop {
    selected: usize,
    effects: ModelJobs,
    voice: ModelJobs,
    tools: SoundTools,
}

impl SoundWorkshop {
    pub(super) fn new(runtime: &Runtime) -> Self {
        let config = Config::plex_defaults(&runtime.engine().global_settings());
        Self {
            selected: 0,
            effects: ModelJobs {
                config: config.clone(),
                operation: Operation::SoundEffect,
                model: "stable-audio-3-medium".into(),
                seconds: 3.0,
                ..ModelJobs::default()
            },
            voice: ModelJobs {
                config,
                operation: Operation::Speech,
                model: "qwen3-tts-1.7b".into(),
                ..ModelJobs::default()
            },
            tools: SoundTools::default(),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, runtime: &Runtime, project: &Path) {
        for jobs in [&mut self.effects, &mut self.voice] {
            jobs.tick(ui.ctx(), runtime);
            if std::mem::take(&mut jobs.exported_audio) {
                self.tools.invalidate_library();
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (index, label) in [
                "Sound Lab",
                "Voice Studio",
                "Sound Builder",
                "Audio Editor",
                "Soundscape Designer",
                "Spatial Lab",
                "Asset Library",
            ]
            .into_iter()
            .enumerate()
            {
                ui.selectable_value(&mut self.selected, index, label);
            }
        });
        ui.separator();
        ui.push_id(self.selected, |ui| {
            ScrollArea::vertical().show(ui, |ui| match self.selected {
                0 => Self::generation_ui(&mut self.effects, &mut self.voice, ui, runtime, project),
                1 => Self::generation_ui(&mut self.voice, &mut self.effects, ui, runtime, project),
                2 => self.tools.ui(ui, runtime, project, SoundSpace::Builder),
                3 => self.tools.ui(ui, runtime, project, SoundSpace::Editor),
                4 => self.tools.ui(ui, runtime, project, SoundSpace::Soundscape),
                5 => self.tools.ui(ui, runtime, project, SoundSpace::Spatial),
                _ => self.tools.ui(ui, runtime, project, SoundSpace::Library),
            });
        });
    }

    fn generation_ui(
        active: &mut ModelJobs,
        other: &mut ModelJobs,
        ui: &mut Ui,
        runtime: &Runtime,
        project: &Path,
    ) {
        active.sound_ui(ui, runtime, project);
        if active.config.endpoint != other.config.endpoint
            || active.config.api_key != other.config.api_key
        {
            other.config = active.config.clone();
            other.models.clear();
            other.model_request += 1;
        }
    }
}

impl Drop for SoundWorkshop {
    fn drop(&mut self) {
        for stop in [self.effects.preview.take(), self.voice.preview.take()]
            .into_iter()
            .flatten()
        {
            stop.cancel();
        }
    }
}

impl ModelJobs {
    pub(super) fn open(&mut self) {
        self.open = true;
    }

    pub(super) fn receive_file(&mut self, path: PathBuf) -> bool {
        if !self.open {
            return false;
        }
        let roles = self.roles();
        if roles.is_empty() {
            return false;
        }
        self.add_file(path, roles);
        true
    }

    pub(super) fn draw(&mut self, ctx: &Context, runtime: &Runtime, project: &Path) {
        self.receive();
        if self.open && Instant::now() >= self.next_poll && !self.refreshing {
            self.poll_jobs(ctx, runtime);
        }
        if !self.open {
            return;
        }
        if self.jobs.iter().any(Job::active) {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        let mut open = self.open;
        egui::Window::new("Model jobs")
            .id(egui::Id::new("qt-model-jobs"))
            .open(&mut open)
            .default_width(590.0)
            .default_height(540.0)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    self.connection(ui, runtime, false);
                    ui.separator();
                    self.request_ui(ui, runtime, project, false);
                    ui.separator();
                    self.jobs_ui(ui, runtime, project, false);
                    if let Some((message, error)) = &self.notice {
                        if *error {
                            ui.colored_label(ui.visuals().error_fg_color, message);
                        } else {
                            ui.label(message);
                        }
                    }
                });
            });
        self.open = open;
    }

    fn tick(&mut self, ctx: &Context, runtime: &Runtime) {
        self.receive();
        if Instant::now() >= self.next_poll && !self.refreshing {
            self.poll_jobs(ctx, runtime);
        }
        if self.jobs.iter().any(Job::active) {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    fn sound_ui(&mut self, ui: &mut Ui, runtime: &Runtime, project: &Path) {
        if self.operation == Operation::Speech && !self.cast_requested {
            self.update_cast(ui.ctx(), runtime, project, None);
        }
        self.connection(ui, runtime, true);
        ui.separator();
        self.request_ui(ui, runtime, project, true);
        ui.separator();
        self.jobs_ui(ui, runtime, project, true);
        if let Some((message, error)) = &self.notice {
            if *error {
                ui.colored_label(ui.visuals().error_fg_color, message);
            } else {
                ui.label(message);
            }
        }
    }

    fn connection(&mut self, ui: &mut Ui, runtime: &Runtime, sound: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Gateway");
            if ui
                .add(TextEdit::singleline(&mut self.config.endpoint).desired_width(210.0))
                .changed()
            {
                self.models.clear();
                self.model_request += 1;
                if sound {
                    self.config.api_key.clear();
                }
            }
            if ui
                .add(
                    TextEdit::singleline(&mut self.config.api_key)
                        .password(true)
                        .desired_width(125.0)
                        .hint_text("API key"),
                )
                .changed()
            {
                self.models.clear();
                self.model_request += 1;
            }
            if ui.button("Load models").clicked() {
                self.model_request += 1;
                let request = self.model_request;
                let config = self.config.clone();
                let tx = self.tx.clone();
                let ctx = ui.ctx().clone();
                runtime.engine().spawn(async move {
                    let result = config.models().await;
                    let _ = tx.send(Event::Models(request, result)).await;
                    ctx.request_repaint();
                });
            }
        });
    }

    fn request_ui(&mut self, ui: &mut Ui, runtime: &Runtime, project: &Path, sound: bool) {
        ui.add_enabled_ui(!self.editing, |ui| {
            let before = self.operation;
            ui.horizontal_wrapped(|ui| {
                if !sound {
                    ComboBox::from_id_salt("operation")
                        .selected_text(self.operation.label())
                        .show_ui(ui, |ui| {
                            for operation in Operation::ALL {
                                ui.selectable_value(
                                    &mut self.operation,
                                    operation,
                                    operation.label(),
                                );
                            }
                        });
                }
                if before != self.operation {
                    let model = self
                        .models
                        .iter()
                        .find(|model| self.operation.matches(model))
                        .and_then(|model| model["id"].as_str());
                    self.model = model
                        .unwrap_or(match self.operation {
                            Operation::Video => "magi-2",
                            Operation::Speech => "voxcpm2",
                            Operation::SoundEffect => "stable-audio-3-medium",
                            Operation::Image | Operation::Edit => "flux2-klein",
                            Operation::Model3d => "trellis2-4b",
                            Operation::Custom => "",
                        })
                        .to_owned();
                    self.files.clear();
                }
                let previous = self.model.clone();
                ComboBox::from_id_salt("model")
                    .selected_text(if sound { self.model.as_str() } else { "Models" })
                    .show_ui(ui, |ui| {
                        if sound {
                            let builtins: &[_] = if self.operation == Operation::Speech {
                                &["qwen3-tts-1.7b", "voxcpm2"]
                            } else {
                                &["stable-audio-3-medium"]
                            };
                            for &id in builtins {
                                ui.selectable_value(&mut self.model, id.to_owned(), id);
                            }
                        }
                        for model in self
                            .models
                            .iter()
                            .filter(|model| self.operation.matches(model))
                        {
                            if let Some(id) = model["id"].as_str()
                                && (!sound
                                    || !matches!(
                                        id,
                                        "qwen3-tts-1.7b" | "voxcpm2" | "stable-audio-3-medium"
                                    ))
                            {
                                ui.selectable_value(&mut self.model, id.to_owned(), id);
                            }
                        }
                    });
                if !sound {
                    ui.add(TextEdit::singleline(&mut self.model).hint_text("Model ID"));
                } else if previous != self.model {
                    self.files.clear();
                    if self.operation == Operation::SoundEffect {
                        self.seconds = self.effect_duration().default;
                    }
                }
            });

            if sound && self.operation == Operation::Speech {
                self.characters(ui);
            }
            if self.operation == Operation::Custom {
                ui.add(TextEdit::singleline(&mut self.path).hint_text("Endpoint path"));
                ui.add(
                    TextEdit::multiline(&mut self.custom)
                        .code_editor()
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                );
            } else if self.operation != Operation::Model3d {
                ui.add(
                    TextEdit::multiline(&mut self.prompt)
                        .hint_text(if self.operation == Operation::Speech {
                            "Text to speak"
                        } else {
                            "Prompt"
                        })
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
            }
            if self.operation == Operation::Video {
                ui.horizontal(|ui| {
                    ui.add(
                        DragValue::new(&mut self.seconds)
                            .range(0.5..=30.0)
                            .speed(0.1)
                            .suffix(" s"),
                    );
                    ui.add(
                        DragValue::new(&mut self.width)
                            .range(64..=2048)
                            .speed(16)
                            .prefix("Width "),
                    );
                    ui.add(
                        DragValue::new(&mut self.height)
                            .range(64..=2048)
                            .speed(16)
                            .prefix("Height "),
                    );
                    ui.add(
                        DragValue::new(&mut self.steps)
                            .range(1..=32)
                            .prefix("Steps "),
                    );
                });
            }
            if sound && self.operation == Operation::Speech {
                if self.named_voice() {
                    ui.horizontal_wrapped(|ui| {
                        choice(
                            ui,
                            "Voice",
                            &mut self.voice,
                            &[
                                "Ryan", "Aiden", "Vivian", "Serena", "Dylan", "Eric", "Uncle_Fu",
                                "Ono_Anna", "Sohee",
                            ],
                        );
                        choice(
                            ui,
                            "Language",
                            &mut self.language,
                            &[
                                "Auto",
                                "Chinese",
                                "English",
                                "Japanese",
                                "Korean",
                                "German",
                                "French",
                                "Russian",
                                "Portuguese",
                                "Spanish",
                                "Italian",
                            ],
                        );
                    });
                }
                ui.add(
                    TextEdit::multiline(&mut self.instructions)
                        .hint_text("Voice and delivery instructions")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                if ui
                    .add_enabled(
                        !self.cast_busy && !self.character.trim().is_empty(),
                        egui::Button::new("Save character"),
                    )
                    .clicked()
                {
                    let character = Character {
                        name: self.character.trim().to_owned(),
                        model: self.model.clone(),
                        voice: self.voice.clone(),
                        language: self.language.clone(),
                        instructions: self.instructions.clone(),
                    };
                    self.update_cast(ui.ctx(), runtime, project, Some(character));
                }
            } else if self.operation == Operation::SoundEffect {
                let duration = self.effect_duration();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Duration");
                    ui.add(
                        DragValue::new(&mut self.seconds)
                            .range(duration.min..=duration.max)
                            .speed(0.1)
                            .suffix(" s"),
                    );
                    ui.add(TextEdit::singleline(&mut self.seed).hint_text("Seed (optional)"));
                });
            }
            let roles = self.roles();
            if !roles.is_empty() {
                self.attachments(ui, roles);
            }
            if self
                .files
                .iter()
                .any(|file| file.role == Role::Continuation)
            {
                ui.add(
                    TextEdit::singleline(&mut self.prompt_text)
                        .hint_text("Transcript of continuation audio"),
                );
            }
            if ui
                .button(if sound {
                    "Generate audio"
                } else {
                    "Submit job"
                })
                .clicked()
            {
                match self.prepare(sound) {
                    Ok((path, request)) => {
                        let destination = if sound {
                            project.join("sounds")
                        } else {
                            project.to_owned()
                        };
                        self.submit(ui.ctx(), runtime, project, (&destination, path, request));
                    }
                    Err(error) => self.notice = Some((error, true)),
                }
            }
        });
        if self.editing {
            ui.spinner();
        }
    }

    fn characters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut picked = None;
            ComboBox::from_id_salt("cast")
                .selected_text("Cast")
                .show_ui(ui, |ui| {
                    for (index, character) in self.cast.iter().enumerate() {
                        if ui.selectable_label(false, &character.name).clicked() {
                            picked = Some(index);
                        }
                    }
                });
            if let Some(index) = picked {
                let character = &self.cast[index];
                self.files.clear();
                self.character.clone_from(&character.name);
                self.model.clone_from(&character.model);
                self.voice.clone_from(&character.voice);
                self.language.clone_from(&character.language);
                self.instructions.clone_from(&character.instructions);
            }
            ui.add(TextEdit::singleline(&mut self.character).hint_text("Character name"));
        });
    }

    fn update_cast(
        &mut self,
        ctx: &Context,
        runtime: &Runtime,
        project: &Path,
        character: Option<Character>,
    ) {
        self.cast_requested = true;
        self.cast_busy = true;
        let tx = self.tx.clone();
        let project = project.to_owned();
        let ctx = ctx.clone();
        let saving = character.is_some();
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || match character {
                Some(character) => voice_cast::remember(&project, character),
                None => voice_cast::load(&project),
            })
            .await
            .unwrap_or_else(|_| Err("Could not read or update the cast.".into()));
            let _ = tx.send(Event::Cast(result, saving)).await;
            ctx.request_repaint();
        });
    }

    fn effect_duration(&self) -> EffectDuration {
        self.models
            .iter()
            .find(|model| model["id"] == self.model.trim())
            .and_then(EffectDuration::advertised)
            .unwrap_or(EffectDuration {
                min: 1.0,
                max: if self.model.trim() == "stable-audio-3-medium" {
                    380.0
                } else {
                    f32::MAX
                },
                default: 3.0,
            })
    }

    fn named_voice(&self) -> bool {
        self.model.trim() == "qwen3-tts-1.7b"
            || self
                .models
                .iter()
                .any(|model| model["id"] == self.model.trim() && model["media"]["voice"] == "named")
    }

    fn roles(&self) -> &'static [Role] {
        match self.operation {
            Operation::Video => &[
                Role::FirstFrame,
                Role::GuideAudio,
                Role::ReferenceImage,
                Role::ReferenceVideo,
                Role::ReferenceAudio,
            ],
            Operation::Speech
                if self.model.trim() == "voxcpm2"
                    || self.models.iter().any(|model| {
                        model["id"] == self.model.trim()
                            && model["media"]["reference_audio"] == "audio"
                    }) =>
            {
                &[Role::Voice, Role::Continuation]
            }
            Operation::Edit => &[Role::Image, Role::Mask],
            Operation::Model3d => &[Role::Image],
            Operation::Custom => &[Role::File],
            _ => &[],
        }
    }

    fn attachments(&mut self, ui: &mut Ui, roles: &[Role]) {
        ui.horizontal(|ui| {
            for path in self.picker.button(ui, Kind::Files) {
                self.add_file(PathBuf::from(path), roles);
            }
            let input = ui.add(TextEdit::singleline(&mut self.manual).hint_text("Local file path"));
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Attach").clicked() || enter) && !self.manual.trim().is_empty() {
                let path = PathBuf::from(std::mem::take(&mut self.manual).trim());
                self.add_file(path, roles);
            }
        });
        if self.operation == Operation::Custom && !self.files.is_empty() {
            ui.weak(r#"Use {"attachment":1} in JSON for the first file. Add "encoding":"base64" where required."#);
        }
        let mut move_file = None;
        let mut drop_file = None;
        let num_files = self.files.len();
        for (index, file) in self.files.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} · {}",
                        index + 1,
                        file.path
                            .file_name()
                            .unwrap_or(file.path.as_os_str())
                            .to_string_lossy()
                    ))
                    .on_hover_text(file.path.display().to_string());
                    if roles.len() > 1 {
                        ComboBox::from_id_salt("role")
                            .selected_text(file.role.label())
                            .show_ui(ui, |ui| {
                                for role in roles {
                                    ui.selectable_value(&mut file.role, *role, role.label());
                                }
                            });
                    }
                    if file.role == Role::ReferenceVideo {
                        ui.checkbox(&mut file.video_audio, "Include audio");
                    }
                    if index > 0
                        && ui
                            .small_button("↑")
                            .on_hover_text("Move attachment up")
                            .clicked()
                    {
                        move_file = Some((index, index - 1));
                    }
                    if index + 1 < num_files
                        && ui
                            .small_button("↓")
                            .on_hover_text("Move attachment down")
                            .clicked()
                    {
                        move_file = Some((index, index + 1));
                    }
                    if ui.small_button("Remove").clicked() {
                        drop_file = Some(index);
                    }
                });
            });
        }
        if let Some(index) = drop_file {
            self.files.remove(index);
        } else if let Some((index, to)) = move_file {
            self.files.swap(index, to);
        }
    }

    fn add_file(&mut self, path: PathBuf, roles: &[Role]) {
        if self.files.len() >= 70 {
            self.notice = Some(("A request can contain up to 70 attachments.".into(), true));
            return;
        }
        let role = if self.operation == Operation::Video {
            video_role(&path)
        } else {
            roles[0]
        };
        self.files.push(Attachment {
            path,
            role,
            video_audio: true,
        });
    }

    fn prepare(&self, sound: bool) -> Result<(String, Value), String> {
        let model = self.model.trim();
        if model.is_empty() {
            return Err("Enter a model ID.".into());
        }
        let prompt = self.prompt.trim();
        let mut request = match self.operation {
            Operation::Custom => serde_json::from_str(&self.custom)
                .map_err(|error| format!("Invalid JSON: {error}"))?,
            Operation::Video => {
                if !self.width.is_multiple_of(16) || !self.height.is_multiple_of(16) {
                    return Err("Video width and height must be multiples of 16.".into());
                }
                json!({"prompt": self.prompt.trim(), "seconds": self.seconds, "width": self.width, "height": self.height, "steps": self.steps})
            }
            Operation::Speech if sound => {
                if prompt.chars().count() > 4096 {
                    return Err("Use up to 4,096 characters of spoken text.".into());
                }
                let mut speech = json!({"input": prompt, "response_format": "wav"});
                if self.named_voice() {
                    speech["voice"] = json!(self.voice);
                    speech["language"] = json!(self.language);
                }
                if !self.instructions.trim().is_empty() {
                    speech["instructions"] = json!(self.instructions.trim());
                }
                speech
            }
            Operation::Speech => json!({"input": prompt}),
            Operation::SoundEffect => {
                let duration = self.effect_duration();
                if !(duration.min..=duration.max).contains(&self.seconds) {
                    return Err(format!(
                        "Duration must be between {} and {} seconds.",
                        duration.min, duration.max
                    ));
                }
                if prompt.chars().count() > 2000 {
                    return Err("Use up to 2,000 characters in the sound prompt.".into());
                }
                let mut effect =
                    json!({"prompt": prompt, "duration": self.seconds, "response_format": "wav"});
                if !self.seed.trim().is_empty() {
                    let seed: u32 = self
                        .seed
                        .trim()
                        .parse()
                        .map_err(|_| "Enter a seed from 0 to 4,294,967,295.")?;
                    effect["seed"] = json!(seed);
                }
                effect
            }
            Operation::Model3d => json!({}),
            Operation::Image | Operation::Edit => json!({"prompt": self.prompt.trim()}),
        };
        let map = request
            .as_object_mut()
            .ok_or("The request must be a JSON object.")?;
        map.insert("model".into(), json!(model));
        if self.operation != Operation::Custom
            && self.operation != Operation::Model3d
            && self.prompt.trim().is_empty()
        {
            return Err("Enter a prompt or text to speak.".into());
        }

        let mut images = Vec::new();
        let mut refs = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            if !self.roles().contains(&file.role) {
                return Err(format!(
                    "{} is unavailable for this model.",
                    file.role.label()
                ));
            }
            let upload = json!({"attachment": index + 1});
            match file.role {
                Role::FirstFrame => set_once(map, "first_frame", upload)?,
                Role::GuideAudio => set_once(map, "guide_audio", upload)?,
                Role::ReferenceImage => refs.push(json!({"image": upload})),
                Role::ReferenceVideo => {
                    refs.push(json!({"video": upload, "include_video_audio": file.video_audio}))
                }
                Role::ReferenceAudio => refs.push(json!({"audio": upload})),
                Role::Voice => set_once(map, "reference_audio", upload)?,
                Role::Continuation => {
                    if self.prompt_text.trim().is_empty() {
                        return Err("Enter the transcript of the continuation audio.".into());
                    }
                    if sound && self.prompt_text.trim().chars().count() > 4096 {
                        return Err("Use up to 4,096 characters of continuation transcript.".into());
                    }
                    set_once(map, "prompt_audio", upload)?;
                    map.insert("prompt_text".into(), json!(self.prompt_text.trim()));
                }
                Role::Image => images.push(upload),
                Role::Mask => set_once(map, "mask", upload)?,
                Role::File => {}
            }
        }
        if !refs.is_empty() {
            map.insert("references".into(), Value::Array(refs));
        }
        if matches!(self.operation, Operation::Model3d | Operation::Edit) {
            let image_count = images.len();
            match images.as_mut_slice() {
                [] => return Err("Attach an image.".into()),
                [one] => {
                    map.insert("image".into(), std::mem::take(one));
                }
                _ if self.operation == Operation::Model3d
                    && (self.model.trim() == "hunyuan3d-2.1" || image_count != 4) =>
                {
                    return Err(
                        "Use one image, or four ordered views for Pixal3D or TRELLIS.2.".into(),
                    );
                }
                _ => {
                    map.insert("images".into(), Value::Array(images));
                }
            }
        }
        let path = if self.operation == Operation::Custom {
            self.path.trim()
        } else {
            self.operation.path()
        };
        if path.is_empty() {
            return Err("Enter an endpoint path.".into());
        }
        resolve_attachments(&mut request.clone(), &vec![String::new(); self.files.len()])?;
        Ok((path.to_owned(), request))
    }

    fn submit(
        &mut self,
        ctx: &Context,
        runtime: &Runtime,
        project: &Path,
        (destination, path, mut request): (&Path, String, Value),
    ) {
        self.editing = true;
        self.notice = None;
        let config = self.config.clone();
        let model = self.model.trim().to_owned();
        let extension = self.operation.extension();
        let mut label = self
            .character
            .trim()
            .chars()
            .take(60)
            .map(|ch| if ch.is_alphanumeric() { ch } else { '-' })
            .collect::<String>();
        if label.trim_matches('-').is_empty() {
            label = "model-job".to_owned();
        }
        let destination = destination.to_owned();
        let files = self
            .files
            .iter()
            .map(|file| project.join(&file.path))
            .collect::<Vec<_>>();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        runtime.engine().spawn(async move {
            let mut assets = Vec::new();
            let result = async {
                for file in files {
                    assets.push(config.upload(&file).await?);
                }
                resolve_attachments(&mut request, &assets)?;
                let id = config.submit(&path, request).await?;
                let name = format!("{label}-{id}.{extension}");
                Ok(Job {
                    id,
                    model,
                    state: "queued".into(),
                    error: None,
                    config: config.clone(),
                    save_as: destination.join(name).display().to_string(),
                    busy: false,
                })
            }
            .await;
            if result.is_err() {
                for asset in &assets {
                    config.delete_asset(asset).await;
                }
            }
            let _ = tx.send(Event::Submitted(result)).await;
            ctx.request_repaint();
        });
    }

    fn poll_jobs(&mut self, ctx: &Context, runtime: &Runtime) {
        self.next_poll = Instant::now() + Duration::from_secs(2);
        let jobs: Vec<_> = self
            .jobs
            .iter()
            .filter(|job| job.active())
            .map(|job| (job.id.clone(), job.config.clone()))
            .collect();
        if jobs.is_empty() {
            return;
        }
        self.refreshing = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        runtime.engine().spawn(async move {
            let mut statuses = tokio::task::JoinSet::new();
            for (id, config) in jobs {
                statuses.spawn(async move {
                    let result = config.status(&id).await;
                    (id, result)
                });
            }
            let mut completed = Vec::new();
            while let Some(status) = statuses.join_next().await {
                if let Ok(status) = status {
                    completed.push(status);
                }
            }
            let _ = tx.send(Event::Statuses(completed)).await;
            ctx.request_repaint();
        });
    }

    fn jobs_ui(&mut self, ui: &mut Ui, runtime: &Runtime, project: &Path, sound: bool) {
        ui.horizontal(|ui| {
            ui.heading(if sound { "Renders" } else { "Jobs" });
            if let Some(stop) = &self.preview
                && ui.button("Stop preview").clicked()
            {
                stop.cancel();
            }
            if ui.button("Open job by ID").clicked() {
                self.retrieval = Some(String::new());
            }
        });
        let mut selected = None;
        if let Some(id) = &mut self.retrieval {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(id).hint_text("Job ID"));
                if ui.button("Open").clicked() {
                    selected = Some(id.trim().to_owned());
                }
            });
        }
        if let Some(id) = selected {
            if id.is_empty()
                || id.len() > 64
                || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                self.notice = Some(("Enter a valid job ID.".into(), true));
            } else {
                if !self.jobs.iter().any(|job| job.id == id) {
                    let name = if sound {
                        format!("sounds/model-job-{id}.wav")
                    } else {
                        format!("model-job-{id}.bin")
                    };
                    let save_as = project.join(name).display().to_string();
                    self.jobs.insert(
                        0,
                        Job {
                            id,
                            model: "Model job".into(),
                            state: "queued".into(),
                            error: None,
                            config: self.config.clone(),
                            save_as,
                            busy: false,
                        },
                    );
                }
                self.retrieval = None;
                self.next_poll = Instant::now();
            }
        }
        for job in &mut self.jobs {
            ui.push_id(job.id.clone(), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{} · {}", job.model, job.state));
                    if ui.small_button("Copy job ID").clicked() {
                        ui.ctx().copy_text(job.id.clone());
                    }
                    if job.active()
                        && ui
                            .add_enabled(
                                !job.busy && job.state != "cancelling",
                                egui::Button::new("Cancel"),
                            )
                            .clicked()
                    {
                        job.busy = true;
                        let id = job.id.clone();
                        let config = job.config.clone();
                        let tx = self.tx.clone();
                        let ctx = ui.ctx().clone();
                        runtime.engine().spawn(async move {
                            let result = config.cancel(&id).await;
                            let _ = tx.send(Event::Cancelled(id, result)).await;
                            ctx.request_repaint();
                        });
                    }
                });
                if let Some(error) = &job.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if job.state == "succeeded" {
                    ui.horizontal_wrapped(|ui| {
                        if sound
                            && ui
                                .add_enabled(self.preview.is_none(), egui::Button::new("Preview"))
                                .clicked()
                        {
                            let stop = CancellationToken::new();
                            self.preview = Some(stop.clone());
                            let id = job.id.clone();
                            let config = job.config.clone();
                            let tx = self.tx.clone();
                            let ctx = ui.ctx().clone();
                            runtime.engine().spawn(async move {
                                let result = preview_job(&config, &id, stop).await;
                                let _ = tx.send(Event::Previewed(result)).await;
                                ctx.request_repaint();
                            });
                        }
                        ui.add(
                            TextEdit::singleline(&mut job.save_as)
                                .hint_text("Save result to")
                                .desired_width(350.0),
                        );
                        if ui
                            .add_enabled(
                                !job.busy && !job.save_as.trim().is_empty(),
                                egui::Button::new("Save result"),
                            )
                            .clicked()
                        {
                            job.busy = true;
                            let id = job.id.clone();
                            let config = job.config.clone();
                            let destination = project.join(job.save_as.trim());
                            let tx = self.tx.clone();
                            let ctx = ui.ctx().clone();
                            runtime.engine().spawn(async move {
                                let result = if sound {
                                    save_sound(&config, &id, &destination).await
                                } else {
                                    config.download(&id, &destination).await
                                };
                                let _ = tx.send(Event::Saved(id, destination, result)).await;
                                ctx.request_repaint();
                            });
                        }
                    });
                }
            });
        }
    }

    fn receive(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Models(request, _) if request != self.model_request => {}
                Event::Models(_, Ok(value)) => {
                    self.models = value["data"].as_array().cloned().unwrap_or_default();
                    self.notice = Some((format!("Loaded {} models.", self.models.len()), false));
                }
                Event::Models(_, Err(error)) => self.notice = Some((error, true)),
                Event::Submitted(result) => {
                    self.editing = false;
                    match result {
                        Ok(job) => {
                            self.jobs.insert(0, job);
                            self.next_poll = Instant::now();
                        }
                        Err(error) => self.notice = Some((error, true)),
                    }
                }
                Event::Statuses(statuses) => {
                    self.refreshing = false;
                    for (id, result) in statuses {
                        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
                            continue;
                        };
                        match result {
                            Ok(value) => {
                                if let Some(state) = value["status"].as_str() {
                                    job.state = state.to_owned();
                                }
                                job.error = value["error"].as_str().map(str::to_owned);
                            }
                            Err(error) => {
                                if error == "The gateway returned HTTP 404." {
                                    job.state = "unavailable".into();
                                }
                                job.error = Some(error);
                            }
                        }
                    }
                }
                Event::Cancelled(id, result) => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                        job.busy = false;
                        match result {
                            Ok(()) if job.active() => job.state = "cancelling".into(),
                            Ok(()) => {}
                            Err(error) => job.error = Some(error),
                        }
                        self.next_poll = Instant::now();
                    }
                }
                Event::Cast(result, saved) => {
                    self.cast_busy = false;
                    match result {
                        Ok(cast) => {
                            self.cast = cast;
                            if saved {
                                self.notice = Some(("Saved character.".into(), false));
                            }
                        }
                        Err(error) => self.notice = Some((error, true)),
                    }
                }
                Event::Previewed(result) => {
                    self.preview = None;
                    if let Err(error) = result {
                        self.notice = Some((error, true));
                    }
                }
                Event::Saved(id, path, result) => {
                    self.exported_audio |= result.is_ok()
                        && matches!(self.operation, Operation::SoundEffect | Operation::Speech);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                        job.busy = false;
                    }
                    self.notice = Some(match result {
                        Ok(()) => (format!("Saved {}", path.display()), false),
                        Err(error) => (error, true),
                    });
                }
            }
        }
    }
}

fn choice(ui: &mut Ui, label: &str, selected: &mut String, options: &[&str]) {
    ui.label(label);
    ComboBox::from_id_salt(label)
        .selected_text(selected.as_str())
        .show_ui(ui, |ui| {
            for &option in options {
                ui.selectable_value(selected, option.to_owned(), option);
            }
        });
}

async fn save_sound(config: &Config, id: &str, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|_| "Could not create the audio output folder.")?;
    }
    config.download_wav(id, path).await
}

async fn preview_job(config: &Config, id: &str, stop: CancellationToken) -> Result<(), String> {
    let folder = tempfile::tempdir().map_err(|_| "Could not prepare an audio preview.")?;
    let path = folder.path().join("preview.wav");
    tokio::select! {
        _ = stop.cancelled() => return Ok(()),
        result = config.download_wav(id, &path) => result?,
    }
    play_wav(&path, stop).await
}

async fn play_wav(path: &Path, stop: CancellationToken) -> Result<(), String> {
    let mut player = tokio::process::Command::new("ffplay");
    player
        .args(["-nodisp", "-autoexit", "-loglevel", "error", "-i"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = player
        .spawn()
        .map_err(|_| "Could not start ffplay. Install FFmpeg to preview audio.")?;
    tokio::select! {
        _ = stop.cancelled() => {
            let _ = child.kill().await;
            Ok(())
        }
        status = child.wait() => {
            if status.is_ok_and(|status| status.success()) {
                Ok(())
            } else {
                Err("Audio playback failed.".into())
            }
        }
    }
}

fn set_once(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    value: Value,
) -> Result<(), String> {
    if map.insert(key.into(), value).is_some() {
        return Err(format!("Use one attachment for {key}."));
    }
    Ok(())
}

fn video_role(path: &Path) -> Role {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" | "flac" | "mp3" | "m4a" | "ogg" => Role::ReferenceAudio,
        "mp4" | "mov" | "webm" => Role::ReferenceVideo,
        _ => Role::ReferenceImage,
    }
}

fn resolve_attachments(value: &mut Value, ids: &[String]) -> Result<(), String> {
    match value {
        Value::Object(map) if map.contains_key("attachment") => {
            let index = map["attachment"]
                .as_u64()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| usize::try_from(i).ok())
                .filter(|i| *i < ids.len())
                .ok_or("Attachment references use their displayed number, starting at 1.")?;
            if map
                .keys()
                .any(|key| key != "attachment" && key != "encoding")
            {
                return Err(
                    "An attachment reference can contain only attachment and encoding.".into(),
                );
            }
            map.remove("attachment");
            map.insert("asset_id".into(), json!(ids[index]));
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                resolve_attachments(item, ids)?;
            }
        }
        Value::Array(list) => {
            for item in list {
                resolve_attachments(item, ids)?;
            }
        }
        _ => {}
    }
    Ok(())
}
