//! Project-local audio editing and reuse tools.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use egui::Ui;
use qt_runtime::Runtime;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SoundSpace {
    Builder,
    Editor,
    Soundscape,
    Spatial,
    Library,
}

#[derive(Clone)]
struct Layer {
    path: Option<PathBuf>,
    gain: f32,
    delay: f32,
    pan: f32,
    motion: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            path: None,
            gain: 0.8,
            delay: 0.0,
            pan: 0.0,
            motion: 0.3,
        }
    }
}

enum ResultMessage {
    Wave(PathBuf, Vec<f32>, f32),
    Listed(PathBuf, Vec<PathBuf>),
    Saved(Result<PathBuf, String>, Option<tempfile::TempDir>),
    Played(u64, Result<(), String>),
}

pub(super) struct SoundTools {
    layers: Vec<Layer>,
    scape_layers: Vec<Layer>,
    selected: Option<PathBuf>,
    files: Vec<PathBuf>,
    directory: Option<PathBuf>,
    search: String,
    import_path: String,
    rename: String,
    start: f32,
    end: f32,
    gain: f32,
    fade: f32,
    normalize: bool,
    pan: f32,
    depth: f32,
    height: f32,
    duration: f32,
    wave: Vec<f32>,
    wave_seconds: f32,
    trim_anchor: Option<f32>,
    message: String,
    saving: bool,
    listing: bool,
    invalidate: bool,
    wave_pending: bool,
    playing: Option<CancellationToken>,
    play_id: u64,
    sender: Sender<ResultMessage>,
    receiver: Receiver<ResultMessage>,
}

impl Default for SoundTools {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            layers: vec![Layer::default(), Layer::default()],
            scape_layers: vec![Layer::default(), Layer::default()],
            selected: None,
            files: vec![],
            directory: None,
            search: String::new(),
            import_path: String::new(),
            rename: String::new(),
            start: 0.0,
            end: 0.0,
            gain: 1.0,
            fade: 0.0,
            normalize: false,
            pan: 0.0,
            depth: 0.0,
            height: 0.0,
            duration: 20.0,
            wave: vec![],
            wave_seconds: 0.0,
            trim_anchor: None,
            message: String::new(),
            saving: false,
            listing: false,
            invalidate: false,
            wave_pending: false,
            playing: None,
            play_id: 0,
            sender,
            receiver,
        }
    }
}

impl SoundTools {
    pub(super) fn invalidate_library(&mut self) {
        self.invalidate = true;
    }

    fn refresh(&mut self, dir: &Path, runtime: &Runtime) {
        if self.listing {
            self.invalidate = true;
            return;
        }
        self.invalidate = false;
        self.listing = true;
        let dir = dir.to_owned();
        let tx = self.sender.clone();
        runtime.engine().spawn(async move {
            let listed_dir = dir.clone();
            let files = tokio::task::spawn_blocking(move || {
                if fs::symlink_metadata(&listed_dir).is_ok_and(|m| m.file_type().is_symlink()) {
                    return vec![];
                }
                let mut files: Vec<_> = fs::read_dir(listed_dir)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .filter_map(|entry| {
                        let path = entry.path();
                        (entry.file_type().ok()?.is_file()
                            && !entry
                                .file_name()
                                .to_string_lossy()
                                .starts_with(".qt-audio-")
                            && path.extension()?.eq_ignore_ascii_case("wav"))
                        .then_some(path)
                    })
                    .collect();
                files.sort();
                files
            })
            .await
            .unwrap_or_default();
            let _ = tx.send(ResultMessage::Listed(dir, files));
        });
    }

    fn select(&mut self, path: PathBuf, runtime: &Runtime) {
        if self.selected.as_ref() == Some(&path) {
            return;
        }
        self.selected = Some(path.clone());
        self.wave_pending = true;
        self.wave.clear();
        self.wave_seconds = 0.0;
        self.trim_anchor = None;
        let tx = self.sender.clone();
        runtime.engine().spawn(async move {
            let wave_path = path.clone();
            let (wave, seconds) = tokio::task::spawn_blocking(move || waveform(&wave_path))
                .await
                .unwrap_or_default();
            let _ = tx.send(ResultMessage::Wave(path, wave, seconds));
        });
    }

    fn preview(&mut self, path: PathBuf, runtime: &Runtime, temporary: Option<tempfile::TempDir>) {
        if let Some(stop) = self.playing.take() {
            stop.cancel();
        }
        let stop = CancellationToken::new();
        self.play_id = self.play_id.wrapping_add(1);
        let id = self.play_id;
        self.playing = Some(stop.clone());
        let tx = self.sender.clone();
        runtime.engine().spawn(async move {
            let result = super::play_wav(&path, stop).await;
            if let Some(temporary) = temporary {
                let _ = tokio::task::spawn_blocking(move || temporary.close()).await;
            }
            let _ = tx.send(ResultMessage::Played(id, result));
        });
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, runtime: &Runtime, project: &Path, space: SoundSpace) {
        let dir = project.join("sounds");
        if self.directory.as_ref() != Some(&dir) {
            if let Some(stop) = self.playing.take() {
                stop.cancel();
            }
            self.directory = Some(dir.clone());
            self.listing = false;
            self.selected = None;
            self.files.clear();
            self.wave.clear();
            for layer in self.layers.iter_mut().chain(self.scape_layers.iter_mut()) {
                layer.path = None;
            }
            self.refresh(&dir, runtime);
        }
        while let Ok(msg) = self.receiver.try_recv() {
            match msg {
                ResultMessage::Listed(listed_dir, files) => {
                    if listed_dir == dir {
                        self.listing = false;
                        if self.invalidate {
                            continue;
                        }
                        self.files = files;
                        if self
                            .selected
                            .as_ref()
                            .is_some_and(|path| !self.files.contains(path))
                        {
                            self.selected = None;
                            self.wave.clear();
                            self.wave_seconds = 0.0;
                            self.wave_pending = false;
                        }
                        for layer in self.layers.iter_mut().chain(self.scape_layers.iter_mut()) {
                            if layer
                                .path
                                .as_ref()
                                .is_some_and(|path| !self.files.contains(path))
                            {
                                layer.path = None;
                            }
                        }
                    }
                }
                ResultMessage::Wave(path, wave, seconds) => {
                    if self.selected.as_ref() == Some(&path) {
                        self.wave_pending = false;
                        self.wave = wave;
                        self.wave_seconds = seconds;
                    }
                }
                ResultMessage::Saved(result, temporary) => {
                    self.saving = false;
                    match result {
                        Ok(path) if temporary.is_some() => {
                            self.message = "Playing spatial preview".into();
                            self.preview(path, runtime, temporary);
                        }
                        Ok(path) if path.parent() != Some(dir.as_path()) => {}
                        Ok(path) => {
                            self.message = format!("Saved {}", path.display());
                            self.refresh(&dir, runtime);
                            self.select(path, runtime);
                        }
                        Err(error) => self.message = error,
                    }
                }
                ResultMessage::Played(id, result) => {
                    if id != self.play_id {
                        continue;
                    }
                    self.playing = None;
                    if let Err(error) = result {
                        self.message = error;
                    }
                }
            }
        }
        if self.invalidate && !self.listing {
            self.refresh(&dir, runtime);
        }
        if self.saving || self.playing.is_some() || self.wave_pending || self.listing {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        ui.horizontal(|ui| {
            if ui.button("Refresh sounds").clicked() {
                self.refresh(&dir, runtime);
            }
            if let Some(path) = self.selected.clone()
                && ui.button("Play selected").clicked()
            {
                self.preview(path, runtime, None);
            }
            if ui.button("Stop").clicked()
                && let Some(stop) = self.playing.take()
            {
                stop.cancel();
            }
        });
        if space == SoundSpace::Library {
            ui.heading("Asset Library");
            ui.text_edit_singleline(&mut self.search);
            let files = self.files.clone();
            for path in files {
                let label = filename(&path);
                if label.to_lowercase().contains(&self.search.to_lowercase())
                    && ui
                        .selectable_label(self.selected.as_ref() == Some(&path), label)
                        .clicked()
                {
                    self.select(path, runtime);
                }
            }
            ui.separator();
            ui.label("Import a WAV file");
            ui.text_edit_singleline(&mut self.import_path);
            if ui
                .add_enabled(
                    !self.saving && !self.import_path.is_empty(),
                    egui::Button::new("Import"),
                )
                .clicked()
            {
                let source = PathBuf::from(&self.import_path);
                self.render(runtime, false, move |dir| import_wav(&dir, &source));
            }
            if let Some(source) = self.selected.clone() {
                ui.label("New name");
                ui.text_edit_singleline(&mut self.rename);
                if ui
                    .add_enabled(
                        !self.saving && valid_stem(&self.rename),
                        egui::Button::new("Rename selected"),
                    )
                    .clicked()
                {
                    let name = self.rename.clone();
                    self.render(runtime, false, move |dir| rename_wav(&dir, &source, &name));
                }
            }
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            return;
        }
        if matches!(space, SoundSpace::Builder | SoundSpace::Soundscape) {
            ui.heading(if space == SoundSpace::Builder {
                "Sound Builder"
            } else {
                "Soundscape Designer"
            });
            let files = self.files.clone();
            let draft = if space == SoundSpace::Soundscape {
                &mut self.scape_layers
            } else {
                &mut self.layers
            };
            let mut remove = None;
            for (i, layer) in draft.iter_mut().enumerate() {
                ui.group(|ui| {
                    ui.label(format!("Layer {}", i + 1));
                    egui::ComboBox::from_id_salt(("sound_layer", i))
                        .selected_text(
                            layer
                                .path
                                .as_deref()
                                .map(filename)
                                .unwrap_or_else(|| "Choose WAV".into()),
                        )
                        .show_ui(ui, |ui| {
                            for path in &files {
                                ui.selectable_value(
                                    &mut layer.path,
                                    Some(path.clone()),
                                    filename(path),
                                );
                            }
                        });
                    ui.add(egui::Slider::new(&mut layer.gain, 0.0..=2.0).text("Gain"));
                    ui.add(egui::Slider::new(&mut layer.delay, 0.0..=60.0).text("Start (s)"));
                    ui.add(egui::Slider::new(&mut layer.pan, -1.0..=1.0).text("Pan"));
                    if space == SoundSpace::Soundscape {
                        ui.add(egui::Slider::new(&mut layer.motion, 0.0..=1.0).text("Movement"));
                    }
                    if ui.button("Remove layer").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                draft.remove(i);
            }
            if draft.len() < 8 && ui.button("Add layer").clicked() {
                draft.push(Layer::default());
            }
            if space == SoundSpace::Soundscape {
                ui.add(egui::Slider::new(&mut self.duration, 1.0..=600.0).text("Loop length (s)"));
            }
            if ui
                .add_enabled(
                    !self.saving && draft.iter().any(|l| l.path.is_some()),
                    egui::Button::new("Render WAV"),
                )
                .clicked()
            {
                let layers = draft.clone();
                let duration = (space == SoundSpace::Soundscape).then_some(self.duration);
                self.render(runtime, false, move |dir| mix(dir, layers, duration));
            }
        } else {
            ui.heading(if space == SoundSpace::Editor {
                "Audio Editor"
            } else {
                "Spatial Lab"
            });
            let files = self.files.clone();
            let mut selection = self.selected.clone();
            egui::ComboBox::from_id_salt("sound_source")
                .selected_text(
                    selection
                        .as_deref()
                        .map(filename)
                        .unwrap_or_else(|| "Choose WAV".into()),
                )
                .show_ui(ui, |ui| {
                    for path in files {
                        ui.selectable_value(&mut selection, Some(path.clone()), filename(&path));
                    }
                });
            if selection != self.selected
                && let Some(path) = selection
            {
                self.select(path, runtime);
            }
            if space == SoundSpace::Editor {
                waveform_ui(
                    ui,
                    &self.wave,
                    self.wave_seconds,
                    &mut self.trim_anchor,
                    &mut self.start,
                    &mut self.end,
                );
            } else {
                waveform_ui(ui, &self.wave, 0.0, &mut None, &mut 0.0, &mut 0.0);
            }
            if space == SoundSpace::Editor {
                let limit = if self.wave_seconds > 0.0 {
                    self.wave_seconds
                } else {
                    3600.0
                };
                ui.add(egui::Slider::new(&mut self.start, 0.0..=limit).text("Start (s)"));
                ui.add(egui::Slider::new(&mut self.end, 0.0..=limit).text("End (s, 0 = full)"));
                ui.add(egui::Slider::new(&mut self.gain, 0.0..=3.0).text("Gain"));
                ui.add(egui::Slider::new(&mut self.fade, 0.0..=10.0).text("Fade in (s)"));
                ui.checkbox(&mut self.normalize, "Loudness normalize");
            } else {
                spatial_plot(ui, &mut self.pan, &mut self.depth, self.height);
                ui.add(egui::Slider::new(&mut self.pan, -10.0..=10.0).text("Left / right"));
                ui.add(egui::Slider::new(&mut self.depth, -10.0..=10.0).text("Front / back"));
                ui.add(egui::Slider::new(&mut self.height, -10.0..=10.0).text("Height"));
            }
            let preview_render = space == SoundSpace::Spatial
                && ui
                    .add_enabled(
                        self.selected.is_some() && !self.saving,
                        egui::Button::new("Preview spatial mix"),
                    )
                    .clicked();
            let valid_trim =
                space != SoundSpace::Editor || self.end == 0.0 || self.end > self.start;
            if !valid_trim {
                ui.label("End must be after start, or 0 for the full remaining audio.");
            }
            let export = ui
                .add_enabled(
                    self.selected.is_some() && !self.saving && valid_trim,
                    egui::Button::new("Export processed WAV"),
                )
                .clicked();
            if (export || preview_render)
                && let Some(path) = self.selected.clone()
            {
                let (start, end, gain, fade, norm, pan, depth, height) = (
                    self.start,
                    self.end,
                    self.gain,
                    self.fade,
                    self.normalize,
                    self.pan,
                    self.depth,
                    self.height,
                );
                let options = ProcessOptions {
                    space,
                    start,
                    end,
                    gain,
                    fade,
                    norm,
                    pan,
                    depth,
                    height,
                };
                self.render(runtime, preview_render, move |dir| {
                    process(dir, &path, options)
                });
            }
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }

    fn render<F>(&mut self, runtime: &Runtime, play: bool, job: F)
    where
        F: FnOnce(PathBuf) -> Result<PathBuf, String> + Send + 'static,
    {
        self.saving = true;
        self.message = "Processing audio…".into();
        let tx = self.sender.clone();
        let dir = self.directory.clone().unwrap_or_default();
        runtime.engine().spawn(async move {
            let (result, temporary) = tokio::task::spawn_blocking(move || {
                if play {
                    let temporary = match tempfile::tempdir() {
                        Ok(temporary) => temporary,
                        Err(error) => return (Err(error.to_string()), None),
                    };
                    (job(temporary.path().to_owned()), Some(temporary))
                } else {
                    (job(dir), None)
                }
            })
            .await
            .unwrap_or_else(|_| (Err("Audio render failed.".into()), None));
            let _ = tx.send(ResultMessage::Saved(result, temporary));
        });
    }
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn waveform(path: &Path) -> (Vec<f32>, f32) {
    use std::io::{BufReader, Read};

    // Keep at most 256 peak buckets while decoding the entire file. As the
    // recording grows, merge adjacent buckets and double their time span.
    let Ok(mut child) = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-ac", "1", "-ar", "8000", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return (vec![], 0.0);
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return (vec![], 0.0);
    };
    let mut reader = BufReader::with_capacity(64 * 1024, stdout);
    let mut peaks: Vec<f32> = Vec::with_capacity(256);
    let mut bucket_samples = 800u64;
    let mut current_samples = 0u64;
    let mut total_samples = 0u64;
    let mut peak = 0.0f32;
    let mut bytes = [0u8; 4];
    while reader.read_exact(&mut bytes).is_ok() {
        peak = peak.max(f32::from_le_bytes(bytes).abs());
        current_samples += 1;
        total_samples += 1;
        if current_samples == bucket_samples {
            peaks.push(peak);
            current_samples = 0;
            peak = 0.0;
            if peaks.len() == 256 {
                for i in 0..128 {
                    peaks[i] = peaks[2 * i].max(peaks[2 * i + 1]);
                }
                peaks.truncate(128);
                bucket_samples *= 2;
            }
        }
    }
    drop(reader);
    if !child.wait().is_ok_and(|status| status.success()) || total_samples == 0 {
        return (vec![], 0.0);
    }
    if current_samples > 0 {
        peaks.push(peak);
    }
    // Rebin to equal time intervals so dragging maps to the full duration,
    // including the final partial bucket.
    let count = 256usize.min(peaks.len());
    let overview = (0..count)
        .map(|i| {
            let first = ((i as u128 * total_samples as u128 / count as u128)
                / bucket_samples as u128) as usize;
            let end_sample = ((i + 1) as u128 * total_samples as u128).div_ceil(count as u128);
            let last = end_sample.div_ceil(bucket_samples as u128) as usize;
            peaks[first.min(peaks.len() - 1)..last.min(peaks.len()).max(first + 1).min(peaks.len())]
                .iter()
                .copied()
                .fold(0.0, f32::max)
        })
        .collect();
    (overview, total_samples as f32 / 8000.0)
}

fn waveform_ui(
    ui: &mut Ui,
    wave: &[f32],
    seconds: f32,
    anchor: &mut Option<f32>,
    start: &mut f32,
    end: &mut f32,
) {
    if wave.is_empty() {
        ui.label("Waveform unavailable until a WAV is selected and ffmpeg is installed.");
        return;
    }
    let sense = if seconds > 0.0 {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 80.0), sense);
    if seconds > 0.0 {
        let position = response
            .interact_pointer_pos()
            .map(|p| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * seconds);
        if response.drag_started() || response.clicked() {
            *anchor = position;
        }
        if let (Some(from), Some(to)) = (*anchor, position) {
            *start = from.min(to);
            *end = from.max(to);
        }
        if response.drag_stopped() || response.clicked() {
            *anchor = None;
        }
        let left = rect.left() + (*start / seconds).clamp(0.0, 1.0) * rect.width();
        let right = rect.left()
            + (if *end == 0.0 {
                1.0
            } else {
                (*end / seconds).clamp(0.0, 1.0)
            }) * rect.width();
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(left, rect.top()),
                egui::pos2(right.max(left), rect.bottom()),
            ),
            0.0,
            egui::Color32::from_rgba_unmultiplied(70, 140, 230, 45),
        );
    }
    let step = rect.width() / wave.len() as f32;
    for (i, peak) in wave.iter().enumerate() {
        let x = rect.left() + i as f32 * step;
        let height = peak.clamp(0.0, 1.0) * rect.height() * 0.5;
        ui.painter().line_segment(
            [
                egui::pos2(x, rect.center().y - height),
                egui::pos2(x, rect.center().y + height),
            ],
            egui::Stroke::new(1.0, egui::Color32::LIGHT_BLUE),
        );
    }
}

fn output_path(dir: &Path, kind: &str) -> Result<PathBuf, String> {
    if fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("The sounds folder must not be a symbolic link.".into());
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(dir.join(format!("{kind}-{stamp}.wav")))
}

fn run(mut cmd: Command, output: PathBuf) -> Result<PathBuf, String> {
    let folder = output.parent().ok_or("Choose an audio output folder.")?;
    let staging = tempfile::Builder::new()
        .prefix(".qt-audio-")
        .suffix(".wav")
        .tempfile_in(folder)
        .map_err(|e| format!("Could not stage audio: {e}"))?
        .into_temp_path();
    let result = cmd
        .args(["-y", "-v", "error"])
        .arg(&staging)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    staging
        .persist_noclobber(&output)
        .map_err(|e| format!("Could not publish audio: {e}"))?;
    Ok(output)
}

struct ProcessOptions {
    space: SoundSpace,
    start: f32,
    end: f32,
    gain: f32,
    fade: f32,
    norm: bool,
    pan: f32,
    depth: f32,
    height: f32,
}

fn process(dir: PathBuf, path: &Path, options: ProcessOptions) -> Result<PathBuf, String> {
    let ProcessOptions {
        space,
        start,
        end,
        gain,
        fade,
        norm,
        pan,
        depth,
        height,
    } = options;
    if space == SoundSpace::Editor && end > 0.0 && end <= start {
        return Err("End must be after start, or 0 for the full remaining audio.".into());
    }
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-i").arg(path);
    let mut filters = vec![];
    if space == SoundSpace::Spatial {
        let distance = (1.0 + pan * pan + depth * depth + height * height).sqrt();
        let azimuth = (pan / distance).clamp(-1.0, 1.0);
        let left = ((1.0 - azimuth) * 0.5).sqrt() / distance;
        let right = ((1.0 + azimuth) * 0.5).sqrt() / distance;
        let cutoff = 12000.0 + height * 400.0 + depth * 300.0;
        filters.push(format!(
            "aformat=channel_layouts=mono,aresample=48000,lowpass=f={cutoff},pan=stereo|c0={left}*c0|c1={right}*c0"
        ));
    } else {
        let trim = if end > start {
            format!("atrim=start={start}:end={end}")
        } else {
            format!("atrim=start={start}")
        };
        filters.push(trim);
        filters.push("asetpts=PTS-STARTPTS".into());
        filters.push(format!("volume={gain}"));
        if fade > 0.0 {
            filters.push(format!("afade=t=in:st=0:d={fade}"));
        }
        if norm {
            filters.push("loudnorm=I=-16:TP=-1.5:LRA=11".into());
        }
    }
    cmd.args([
        "-af",
        &filters.join(","),
        "-ar",
        "48000",
        "-c:a",
        "pcm_s16le",
    ]);
    run(cmd, output_path(&dir, "processed")?)
}

fn mix(dir: PathBuf, layers: Vec<Layer>, duration: Option<f32>) -> Result<PathBuf, String> {
    let layers: Vec<_> = layers.into_iter().filter(|l| l.path.is_some()).collect();
    if layers.is_empty() {
        return Err("Choose at least one layer.".into());
    }
    let mut cmd = Command::new("ffmpeg");
    let mut filters = vec![];
    for (i, layer) in layers.iter().enumerate() {
        if duration.is_some() {
            cmd.args(["-stream_loop", "-1"]);
        }
        cmd.arg("-i").arg(layer.path.as_ref().unwrap());
        let left = ((1.0 - layer.pan) * 0.5).sqrt() * layer.gain;
        let right = ((1.0 + layer.pan) * 0.5).sqrt() * layer.gain;
        let motion = if duration.is_some() && layer.motion > 0.0 {
            format!(",tremolo=f={}:d={}", 0.1 + i as f32 * 0.07, layer.motion)
        } else {
            String::new()
        };
        filters.push(format!("[{i}:a]aformat=channel_layouts=mono,pan=stereo|c0={left}*c0|c1={right}*c0{motion},adelay={}:all=1[a{i}]", (layer.delay*1000.0) as u32));
    }
    let inputs = (0..layers.len())
        .map(|i| format!("[a{i}]"))
        .collect::<String>();
    filters.push(format!(
        "{inputs}amix=inputs={}:duration=longest:normalize=1[out]",
        layers.len()
    ));
    cmd.args(["-filter_complex", &filters.join(";"), "-map", "[out]"]);
    if let Some(duration) = duration {
        cmd.args(["-t", &duration.to_string()]);
    }
    cmd.args(["-ar", "48000", "-c:a", "pcm_s16le"]);
    run(cmd, output_path(&dir, "mix")?)
}

fn valid_stem(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
}

fn import_wav(dir: &Path, source: &Path) -> Result<PathBuf, String> {
    use std::io::{Read, Write};
    let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
    if !input.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Choose a regular WAV file.".into());
    }
    let mut header = [0u8; 12];
    input.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err("The selected file is not a WAV file.".into());
    }
    let output = output_path(dir, "import")?;
    let mut dest = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    dest.write_all(&header).map_err(|e| e.to_string())?;
    std::io::copy(&mut input, &mut dest).map_err(|e| e.to_string())?;
    dest.persist_noclobber(&output).map_err(|e| e.to_string())?;
    Ok(output)
}

fn rename_wav(dir: &Path, source: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_stem(name) || source.parent() != Some(dir) {
        return Err("Invalid sound name or source.".into());
    }
    if fs::symlink_metadata(dir)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
        || !fs::symlink_metadata(source)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_file()
    {
        return Err("Sound must be a regular project file.".into());
    }
    let target = dir.join(format!("{}.wav", name.trim()));
    if source == target {
        return Ok(target);
    }
    // Hard linking first provides no-overwrite behavior on the same filesystem.
    fs::hard_link(source, &target).map_err(|e| format!("Could not rename sound: {e}"))?;
    if let Err(error) = fs::remove_file(source) {
        let _ = fs::remove_file(&target);
        return Err(error.to_string());
    }
    Ok(target)
}

impl Drop for SoundTools {
    fn drop(&mut self) {
        if let Some(stop) = self.playing.take() {
            stop.cancel();
        }
    }
}

fn spatial_plot(ui: &mut Ui, x: &mut f32, depth: &mut f32, height: f32) {
    ui.label("Top view · click or drag to position");
    let size = ui.available_width().clamp(80.0, 260.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    if let Some(pointer) = response.interact_pointer_pos() {
        let px = ((pointer.x - rect.center().x) / (rect.width() * 0.5)).clamp(-1.0, 1.0);
        let py = ((rect.center().y - pointer.y) / (rect.height() * 0.5)).clamp(-1.0, 1.0);
        *x = px * 10.0;
        *depth = py * 10.0;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, egui::Color32::from_gray(32));
    let center = rect.center();
    let stroke = egui::Stroke::new(1.0, egui::Color32::GRAY);
    painter.line_segment(
        [
            egui::pos2(rect.left(), center.y),
            egui::pos2(rect.right(), center.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(center.x, rect.top()),
            egui::pos2(center.x, rect.bottom()),
        ],
        stroke,
    );
    painter.circle_filled(center, 4.0, egui::Color32::WHITE);
    let source = egui::pos2(
        center.x + *x / 10.0 * rect.width() * 0.5,
        center.y - *depth / 10.0 * rect.height() * 0.5,
    );
    painter.line_segment(
        [center, source],
        egui::Stroke::new(1.5, egui::Color32::LIGHT_BLUE),
    );
    painter.circle_filled(
        source,
        (5.0 + height * 0.25).max(2.0),
        egui::Color32::LIGHT_BLUE,
    );
}
