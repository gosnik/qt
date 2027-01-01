//! Explicit, inert story inspection and guarded creation. The project index is
//! used only to list paths. Reading a story requires a separate user action.
use super::*;

#[derive(Default)]
pub(super) struct Chooser {
    pub(super) inspection: Option<Inspection>,
    new_path: String,
    title: String,
    format: NewFormat,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum NewFormat {
    #[default]
    Harlowe,
    SugarCube,
}

impl NewFormat {
    fn label(self) -> &'static str {
        match self {
            Self::Harlowe => "Harlowe 3.3.9",
            Self::SugarCube => "SugarCube 2.37.3",
        }
    }
}

pub(super) struct Inspection {
    pub(super) input: String,
    title: String,
    format: String,
    supported: bool,
    revision: String,
}

fn open_source(root: &Path, input: &str) -> Result<(PathBuf, TwineSource)> {
    let target = path(root, input)?;
    ensure!(
        target
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| {
                matches!(
                    v.to_ascii_lowercase().as_str(),
                    "twee" | "tw" | "html" | "htm"
                )
            }),
        "Choose a Twee or HTML file"
    );
    let source = TwineSource::open(&target)?;
    Ok((target, source))
}

impl Panel {
    fn inspect_story(
        &mut self,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &Files,
    ) {
        let input = self.input.trim().to_owned();
        self.job(engine, binding, files, move |root| {
            let (_, source) = open_source(root, &input)?;
            let format = source.format_label();
            Ok(Reply::Inspected(Inspection {
                input,
                title: source.title().chars().take(160).collect(),
                format: format.chars().take(120).collect(),
                supported: source.format() != TwineFormat::Other,
                revision: qt_novel::writer_profile::digest(source.original()),
            }))
        });
    }

    fn open_story(&mut self, engine: &qt_core::Engine, binding: &Option<UiBinding>, files: &Files) {
        let input = self.input.trim().to_owned();
        let reviewed = self
            .chooser
            .inspection
            .as_ref()
            .filter(|i| i.input == input)
            .map(|i| i.revision.clone());
        self.job(engine, binding, files, move |root| {
            let (target, source) = open_source(root, &input)?;
            if let Some(revision) = reviewed {
                ensure!(
                    qt_novel::writer_profile::digest(source.original()) == revision,
                    "Story changed. Inspect its format again before opening."
                );
            }
            loaded(source, target)
        });
    }

    pub(super) fn story_chooser(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &Files,
    ) {
        ui.heading("Open a branching story");
        ui.weak("Inspect a file's format without running story code.");
        let mut open = false;
        let mut inspect = false;
        egui::ScrollArea::vertical()
            .id_salt("project-stories")
            .max_height(140.)
            .show(ui, |ui| {
                for candidate in files.atlas_paths().iter().filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            matches!(
                                ext.to_ascii_lowercase().as_str(),
                                "tw" | "twee" | "html" | "htm"
                            )
                        })
                }) {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(format!("Open {}", candidate.display())).clicked()
                            && let Some(name) = candidate.to_str()
                        {
                            self.input = name.to_owned();
                            open = true;
                        }
                        if ui
                            .small_button("Inspect")
                            .on_hover_text(candidate.display().to_string())
                            .clicked()
                            && let Some(name) = candidate.to_str()
                        {
                            self.input = name.to_owned();
                            inspect = true;
                        }
                    });
                }
            });
        ui.label("Twee or Twine HTML in this project");
        ui.add(egui::TextEdit::singleline(&mut self.input).hint_text("story.twee"));
        ui.horizontal_wrapped(|ui| {
            open |= ui.button("Open story…").clicked();
            inspect |= ui.button("Inspect format").clicked();
        });
        if let Some(info) = self
            .chooser
            .inspection
            .as_ref()
            .filter(|i| i.input == self.input.trim())
        {
            ui.group(|ui| {
                ui.strong(&info.title);
                if info.format.is_empty() {
                    ui.weak("Format not specified");
                } else {
                    ui.label(&info.format);
                }
                if !info.supported {
                    ui.weak("This format is available as source only.");
                }
                ui.weak("Inspection does not open or run the story.");
            });
        }
        if inspect {
            self.inspect_story(engine, binding, files);
            return;
        }
        if open {
            self.open_story(engine, binding, files);
            return;
        }
        ui.separator();
        ui.collapsing("New branching story…", |ui| {
            ui.label("New Twee file");
            ui.add(
                egui::TextEdit::singleline(&mut self.chooser.new_path).hint_text("new-story.twee"),
            );
            ui.label("Story title");
            ui.add(egui::TextEdit::singleline(&mut self.chooser.title).hint_text("Story title"));
            ui.label("Story format");
            egui::ComboBox::from_id_salt("new-story-format")
                .selected_text(self.chooser.format.label())
                .show_ui(ui, |ui| {
                    for format in [NewFormat::Harlowe, NewFormat::SugarCube] {
                        ui.selectable_value(&mut self.chooser.format, format, format.label());
                    }
                });
            ui.weak("Creates a new file with a Start passage. Existing files are kept.");
            if ui
                .add_enabled(
                    !self.chooser.new_path.trim().is_empty()
                        && !self.chooser.title.trim().is_empty(),
                    egui::Button::new("Create branching story"),
                )
                .clicked()
            {
                let input = self.chooser.new_path.clone();
                let title = self.chooser.title.clone();
                let format = self.chooser.format;
                self.job(engine, binding, files, move |root| {
                    let target = path(root, &input)?;
                    let source = match format {
                        NewFormat::Harlowe => TwineSource::create_harlowe(&target, &title)?,
                        NewFormat::SugarCube => TwineSource::create_sugarcube(&target, &title)?,
                    };
                    loaded(source, target)
                });
            }
        });
        if ui.button("Browse Twine archive").clicked() {
            let input = self.input.clone();
            self.job(engine, binding, files, move |root| {
                let path = path(root, &input)?;
                ensure!(
                    path.extension()
                        .and_then(|v| v.to_str())
                        .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "html" | "htm")),
                    "Choose an HTML archive"
                );
                Ok(Reply::Archive(Arc::new(TwineArchive::open(&path)?)))
            });
        }
        if ui.button("Combine Twee files").clicked() {
            self.message.clear();
            self.picker = Some(parts::Picker::default());
        }
        ui.weak("Edit passages and play locally. Export a new Twee file or playable HTML.");
    }
}
