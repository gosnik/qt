//! Reading controls are local to the project. They never select a tool profile.
use super::*;

pub(super) struct Reading {
    zoom: i8,
    code_zoom: i8,
    sans: bool,
    wide: bool,
    autosave: bool,
    words: Option<(Revision, Revision, bool, usize)>,
    typewriter: bool,
    preferences: Option<async_channel::Sender<bool>>,
    preference_rx: Option<async_channel::Receiver<Result<bool, String>>>,
    preference_changed: bool,
    progress_key: Option<(PathBuf, chrono::NaiveDate, Arc<qt_novel::Book>)>,
    progress_rx: Option<async_channel::Receiver<Result<qt_novel::Progress, String>>>,
    progress: Option<qt_novel::Progress>,
    progress_error: Option<String>,
    live_counts: HashMap<PathBuf, (Revision, usize)>,
    pub(super) last_caret: Option<(Revision, usize)>,
    pub(super) closed: Vec<PathBuf>,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            zoom: 0,
            code_zoom: 0,
            sans: false,
            wide: false,
            autosave: true,
            words: None,
            typewriter: false,
            preferences: None,
            preference_rx: None,
            preference_changed: false,
            progress_key: None,
            progress_rx: None,
            progress: None,
            progress_error: None,
            live_counts: HashMap::new(),
            last_caret: None,
            closed: Vec::new(),
        }
    }
}

impl Reading {
    pub(super) fn invalidate_progress(&mut self) {
        self.progress_key = None;
    }

    pub(super) fn typewriter(&self) -> bool {
        self.typewriter
    }

    // One worker serializes preference writes. Preferences live in the agent
    // home, so toggling a writing aid never creates project metadata.
    fn preferences(&mut self, engine: &qt_core::Engine, ui: &egui::Ui) {
        if self.preferences.is_none() {
            let path = engine.home().root().join("writing-preferences.json");
            let (tx, rx) = async_channel::unbounded();
            let (result_tx, result_rx) = async_channel::bounded(1);
            self.preferences = Some(tx);
            self.preference_rx = Some(result_rx);
            let ctx = ui.ctx().clone();
            engine.spawn(async move {
                let loaded = tokio::task::spawn_blocking({
                    let path = path.clone();
                    move || -> Result<bool, String> {
                        match std::fs::read(path) {
                            Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
                                .map(|v| v["typewriter"].as_bool().unwrap_or(false))
                                .map_err(|e| e.to_string()),
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                            Err(e) => Err(e.to_string()),
                        }
                    }
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                let _ = result_tx.send(loaded).await;
                ctx.request_repaint();
                while let Ok(enabled) = rx.recv().await {
                    let path = path.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        qt_core::config::write_json_atomic(
                            &path,
                            &serde_json::json!({"typewriter": enabled}),
                            true,
                        )
                        .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                    if let Err(error) = result {
                        eprintln!("Could not save writing preferences: {error}");
                    }
                }
            });
        }
        if let Some(rx) = &self.preference_rx
            && let Ok(result) = rx.try_recv()
        {
            if !self.preference_changed
                && let Ok(enabled) = result
            {
                self.typewriter = enabled;
            }
            self.preference_rx = None;
        }
    }

    pub(super) fn autosave_enabled(&self) -> bool {
        self.autosave
    }

    fn count(&mut self, doc: &Document, page: &mut page::Presentation) -> usize {
        let projected = !page.source && is_markdown(doc.path());
        if let Some((session, revision, visible, words)) = self.words
            && session == doc.session()
            && revision == doc.revision()
            && visible == projected
        {
            return words;
        }
        let words = if projected {
            page.projection(doc).word_count()
        } else {
            qt_novel::words(doc.text())
        };
        self.words = Some((doc.session(), doc.revision(), projected, words));
        words
    }

    /// The shell checks the last painted text area before advancing the camera.
    /// Only the editor owning the gesture changes size, never the surrounding dock.
    pub(super) fn zoom_at(&mut self, ui: &mut egui::Ui, bounds: egui::Rect, writing: bool) {
        let bounds = bounds.intersect(ui.clip_rect());
        let delta = ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new("reading-bounds"), bounds);
            data.remove_temp::<i8>(egui::Id::new("reading-zoom"))
        });
        let zoom = if writing {
            &mut self.zoom
        } else {
            &mut self.code_zoom
        };
        if let Some(delta) = delta {
            *zoom = (*zoom + delta).clamp(-3, 8);
        }
        if !writing
            && *zoom != 0
            && let Some(font) = ui
                .style_mut()
                .text_styles
                .get_mut(&egui::TextStyle::Monospace)
        {
            font.size *= 1. + f32::from(*zoom) / 10.;
        }
    }

    pub(super) fn column(&self, bounds: egui::Rect) -> egui::Rect {
        let width = if self.wide { 1040. } else { 740. };
        egui::Rect::from_center_size(
            bounds.center(),
            egui::vec2(bounds.width().min(width + 40.), bounds.height()),
        )
    }

    pub(super) fn font(&self, ui: &mut egui::Ui) -> f32 {
        let size = 19. * (1. + f32::from(self.zoom) / 10.);
        let family = if self.sans
            || !ui.fonts(|f| {
                f.families()
                    .contains(&egui::FontFamily::Name("Manuscript".into()))
            }) {
            egui::FontFamily::Proportional
        } else {
            egui::FontFamily::Name("Manuscript".into())
        };
        ui.style_mut().override_font_id = Some(egui::FontId::new(size, family));
        ui.spacing_mut().extra_text_line_spacing = size * 0.32;
        size
    }
}

impl Files {
    fn writing_progress(&mut self, ui: &mut egui::Ui) -> Option<(i128, usize)> {
        let (root, book) = (self.root.as_ref()?, self.novel.as_ref()?);
        self.tool(ActionKind::Chapters)?;
        let day = chrono::Local::now().date_naive();
        if self
            .reading
            .progress_key
            .as_ref()
            .is_none_or(|(r, d, b)| r != root || *d != day || !Arc::ptr_eq(b, book))
        {
            self.reading.progress_key = Some((root.clone(), day, book.clone()));
            self.reading.progress = None;
            self.reading.progress_error = None;
            self.reading.live_counts.clear();
            let (tx, rx) = async_channel::bounded(1);
            self.reading.progress_rx = Some(rx);
            let (root, book, ctx) = (root.clone(), book.clone(), ui.ctx().clone());
            let authorize =
                crate::manuscript::authorize(&self.engine, &self.binding, ActionKind::Chapters);
            self.engine.spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let _lease = authorize()?;
                    qt_novel::with_book_lock(&root, |root| {
                        anyhow::ensure!(
                            qt_novel::Book::load(root)? == *book,
                            "Manuscript changed. Reload before counting."
                        );
                        qt_novel::Progress::load_for_day(root, &book, day)
                    })
                    .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                let _ = tx.send(result).await;
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.reading.progress_rx
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(progress) => {
                    if progress.baseline.is_none() {
                        self.reading.progress_error =
                            Some("Could not read or create today's word baseline.".into());
                    }
                    self.reading.progress = Some(progress);
                }
                Err(error) => self.reading.progress_error = Some(error),
            }
            self.reading.progress_rx = None;
        }
        let progress = self.reading.progress.as_ref()?;
        let baseline = progress.baseline?;
        let mut total: i128 = progress.counts.values().map(|&n| n as i128).sum();
        // Include unsaved scene edits without touching the manuscript on disk.
        for (path, &saved) in &progress.counts {
            if let Some(doc) = self.documents.get(path) {
                let live = match self.reading.live_counts.get(path) {
                    Some(&(revision, count)) if revision == doc.revision() => count,
                    _ => {
                        let count = if self.selected.as_ref() == Some(path) {
                            self.page.projection(doc).word_count()
                        } else {
                            qt_novel::prose_words(doc.text())
                        };
                        self.reading
                            .live_counts
                            .insert(path.clone(), (doc.revision(), count));
                        count
                    }
                };
                total += live as i128 - saved as i128;
            }
        }
        Some((total - baseline as i128, book.daily_target))
    }

    pub fn overview(&mut self, ui: &mut egui::Ui, writing: bool, structure: bool) -> bool {
        let mut open = None;
        let mut created = false;
        let book = self
            .novel
            .clone()
            .filter(|_| self.tool(ActionKind::Chapters).is_some());
        let name = book
            .as_ref()
            .map(|b| b.title.clone())
            .filter(|t| !t.is_empty())
            .or_else(|| self.root.as_ref()?.file_name()?.to_str().map(str::to_owned))
            .unwrap_or_else(|| "Workspace".to_string());
        let title = |files: &Files, path: &Path| {
            book.as_ref()
                .filter(|_| writing && !structure)
                .and_then(|b| b.scenes.get(*files.scene_paths.get(path)?))
                .map(|scene| scene.title.clone())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| path.display().to_string())
        };
        let resume = self
            .selected
            .clone()
            .or_else(|| self.reading.closed.first().cloned());
        egui::ScrollArea::vertical()
            .id_salt(("overview", structure, &self.root))
            .show(ui, |ui| {
                let margin = ((ui.available_width() - 850.) * 0.5).clamp(12., 125.);
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(margin as i8, 24))
                    .show(ui, |ui| {
                        let accent = ui.visuals().hyperlink_color;
                        ui.label(
                            egui::RichText::new(if structure {
                                "PROJECT STRUCTURE"
                            } else {
                                "PROJECT OVERVIEW"
                            })
                            .small()
                            .strong()
                            .color(accent),
                        );
                        ui.add_space(6.);
                        ui.label(egui::RichText::new(name).size(27.).strong());
                        ui.add_space(16.);
                        if !structure {
                            if let Some(path) = resume.as_ref() {
                                ui.weak("Resume where you left off");
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(title(self, path))
                                                .strong()
                                                .color(accent),
                                        )
                                        .min_size(egui::vec2(0., 34.)),
                                    )
                                    .on_hover_text(path.display().to_string())
                                    .clicked()
                                {
                                    open = Some(path.clone());
                                }
                                ui.add_space(10.);
                            }
                            ui.horizontal_wrapped(|ui| {
                                if writing {
                                    ui.menu_button("Open draft…", |ui| {
                                        let mut paths = self.atlas_paths().iter().filter(|path| is_markdown(path)).peekable();
                                        if paths.peek().is_none() {
                                            ui.weak("No Markdown drafts here yet. Use New draft to start writing.");
                                        } else {
                                            egui::ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                                                for path in paths {
                                                    if ui.button(title(self, path)).on_hover_text(path.display().to_string()).clicked() {
                                                        open = Some(path.clone());
                                                        ui.close();
                                                    }
                                                }
                                            });
                                        }
                                    });
                                    if book.as_ref().is_none_or(|b| b.scenes.is_empty()) && self.tool(ActionKind::NewScene).is_some() {
                                        created |= self.scene_menu(ui, "Write first scene");
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        self.access.is_some(),
                                        egui::Button::new("+ New draft"),
                                    )
                                    .on_hover_text("Create a plain Markdown file")
                                    .clicked()
                                {
                                    self.create_draft();
                                    created = true;
                                }
                                ui.weak("Ctrl K   Search files and commands");
                            });
                            ui.add_space(16.);
                        }
                        if let Some(book) = &book
                            && !book.scenes.is_empty()
                        {
                            let count = book.scenes.len();
                            let unit = if count == 1 { "scene" } else { "scenes" };
                            ui.strong(format!("Manuscript   ·   {count} {unit}"));
                            ui.separator();
                            let mut chapter = None;
                            for (i, scene) in book.scenes.iter().enumerate() {
                                if chapter != Some(&scene.chapter) {
                                    chapter = Some(&scene.chapter);
                                    if !scene.chapter.is_empty() {
                                        ui.add_space(6.);
                                        ui.strong(&scene.chapter);
                                    }
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.weak(format!("{:02}", i + 1));
                                    if ui
                                        .selectable_label(
                                            self.selected.as_ref() == Some(&scene.path()),
                                            &scene.title,
                                        )
                                        .clicked()
                                    {
                                        open = Some(scene.path());
                                    }
                                    ui.weak(&scene.status);
                                });
                            }
                            ui.add_space(12.);
                        }
                        if !structure {
                            let mut recent = self.reading.closed.iter()
                                .filter(|path| Some(*path) != resume.as_ref() && self.documents.get(path).is_none())
                                .peekable();
                            if recent.peek().is_some() {
                                ui.strong("Recent documents");
                                for path in recent {
                                    if ui.selectable_label(false, title(self, path))
                                        .on_hover_text(path.display().to_string()).clicked() {
                                        open = Some(path.clone());
                                    }
                                }
                                ui.add_space(12.);
                            }
                        }
                        let listed_scene = |path: &Path| writing && !structure && book.is_some() && self.scene_paths.contains_key(path);
                        let mut parked = self.parked.iter().rev().filter(|path| !listed_scene(path)).peekable();
                        if !structure && parked.peek().is_some() {
                            ui.strong("Open documents");
                            for path in parked.take(8) {
                                if ui.selectable_label(false, path.display().to_string()).clicked() {
                                    open = Some(path.clone());
                                }
                            }
                        }
                        let mut paths = self.atlas_paths().iter().filter(|path| {
                            !writing || structure || (is_markdown(path) && !listed_scene(path) && self.documents.get(path).is_none())
                        }).peekable();
                        if paths.peek().is_some() {
                            ui.strong(if writing && !structure { "Project drafts" } else { "Project files" });
                            ui.separator();
                            for path in paths.take(if structure { 200 } else { 12 }) {
                                if ui.selectable_label(false, path.display().to_string()).clicked() {
                                    open = Some(path.clone());
                                }
                            }
                        } else if !writing || structure || (self.tab_order.is_empty() && book.is_none()) {
                            ui.weak(if writing {
                                "Start a draft or browse Files in the Navigator."
                            } else {
                                "Open a folder with Ctrl O or create a Markdown draft."
                            });
                        }
                        if !self.notice.is_empty() {
                            ui.add_space(10.);
                            ui.weak(&self.notice);
                        }
                    });
            });
        if let Some(path) = open {
            self.revisit(&path);
            return true;
        }
        created
    }

    pub(super) fn reading_surface(&mut self, ui: &mut egui::Ui, label: egui::Id) {
        self.reading.preferences(&self.engine, ui);
        let progress = self.writing_progress(ui);
        let mut refocus = false;
        if let Some(path) = self.selected.as_ref().filter(|p| is_markdown(p))
            && let Some(doc) = self.documents.get(path)
            && self.page.toolbar(
                ui,
                doc,
                self.recovery.cursors.entry(path.clone()).or_default(),
                &self.engine,
                self.access.as_ref(),
            )
        {
            refocus = true;
            self.recovery.restore.insert(path.clone());
            self.keyboard_target = Some(crate::layouts::Pane::Editor);
        }
        let mut bounds = ui.available_rect_before_wrap();
        let mut footer = bounds;
        footer.min.y =
            (bounds.max.y - if bounds.width() < 520. { 58. } else { 28. }).max(bounds.min.y);
        bounds.max.y = (footer.min.y - 6.).max(bounds.min.y);
        let mut controls = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer)
                .id_salt("reading-controls"),
        );
        if let Some(doc) = self.selected.as_ref().and_then(|p| self.documents.get(p)) {
            let count = self.reading.count(doc, &mut self.page);
            controls.horizontal_wrapped(|ui| {
                ui.weak(format!(
                    "{count} {}",
                    if count == 1 { "word" } else { "words" }
                ));
                if let Some((delta, target)) = progress {
                    ui.weak(format!("· Today {delta:+} / {target}"))
                        .on_hover_text("Change in visible manuscript words since today's baseline");
                } else if let Some(error) = &self.reading.progress_error {
                    ui.weak("Daily progress unavailable").on_hover_text(error);
                }
                if let Some(path) = &self.selected
                    && let Some(i) = self.scene_paths.get(path)
                {
                    ui.weak(format!("·  Scene {} of {}", i + 1, self.scene_paths.len()));
                }
                ui.menu_button("View", |ui| {
                    if ui.small_button("+").on_hover_text("Larger text").clicked() {
                        self.reading.zoom = (self.reading.zoom + 1).min(8);
                    }
                    if ui
                        .small_button(format!("{}%", 100 + i32::from(self.reading.zoom) * 10))
                        .on_hover_text("Reset text size")
                        .clicked()
                    {
                        self.reading.zoom = 0;
                    }
                    if ui.small_button("−").on_hover_text("Smaller text").clicked() {
                        self.reading.zoom = (self.reading.zoom - 1).max(-3);
                    }
                    if ui
                        .small_button(if self.reading.sans { "Sans" } else { "Serif" })
                        .on_hover_text("Switch reading font")
                        .clicked()
                    {
                        self.reading.sans = !self.reading.sans;
                    }
                    ui.checkbox(&mut self.reading.wide, "Wide page")
                        .on_hover_text("Use a wider column when there is room");
                    ui.checkbox(&mut self.reading.autosave, "Autosave")
                        .on_hover_text("Save local Markdown drafts after a quiet period");
                });
                let mut typewriter = self.reading.typewriter;
                if ui.checkbox(&mut typewriter, "Typewriter").changed() {
                    self.reading.typewriter = typewriter;
                    self.reading.preference_changed = true;
                    self.reading.last_caret = None;
                    if let Some(tx) = &self.reading.preferences {
                        let _ = tx.try_send(typewriter);
                    }
                }
            });
        }
        self.reading.zoom_at(ui, bounds, true);
        let column = self.reading.column(bounds);
        ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
            self.reading.font(ui);
            let fill = ui.visuals().faint_bg_color;
            ui.visuals_mut().extreme_bg_color = fill;
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    self.edit_surface(ui, true, label);
                });
        });
        if refocus {
            // The toolbar receives pointer focus after TextEdit on this pass.
            // Return it to the same visible selection on the next pass.
            self.keyboard_target = Some(crate::layouts::Pane::Editor);
            ui.ctx().request_repaint();
        }
    }
}
