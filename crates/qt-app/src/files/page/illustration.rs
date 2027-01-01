//! A single explicitly requested image from the current local draft.
use super::*;
use image::{ImageDecoder, ImageReader};
use qt_core::documents::DocumentVersion;

struct Loaded {
    pixels: egui::ColorImage,
    bytes: Arc<[u8]>,
}

enum State {
    Loading(Receiver<anyhow::Result<Loaded>>),
    Ready(egui::TextureHandle, Arc<[u8]>),
    Failed,
}

pub(super) struct Illustration {
    version: DocumentVersion,
    caption: String,
    inline_start: Option<usize>,
    caption_len: usize,
    state: State,
}

fn decode(bytes: &[u8]) -> anyhow::Result<egui::ColorImage> {
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    anyhow::ensure!(
        matches!(
            reader.format(),
            Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
        ),
        "Unsupported illustration"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    anyhow::ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 16_000_000,
        "Image too large"
    );
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let pixels = if image.width() > 1200 || image.height() > 900 {
        image.thumbnail(1200, 900)
    } else {
        image
    }
    .into_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

impl Illustration {
    pub(super) fn open(
        ctx: &egui::Context,
        doc: &Document,
        caption: &str,
        destination: &str,
        inline_start: Option<usize>,
        engine: &qt_core::Engine,
        access: &EditorFiles,
    ) -> Self {
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let (tx, rx) = async_channel::bounded(1);
        let file = doc.path().to_owned();
        let link = destination.to_owned();
        let access = access.clone();
        let ctx = ctx.clone();
        let valid = doc.revision_marker();
        engine.runtime_handle().spawn_blocking(move || {
            if tx.is_closed() || valid.strong_count() == 0 {
                return;
            }
            let result = (|| {
                let _permit = SLOTS.try_acquire()?;
                let bytes = access.load_illustration(&file, &link)?;
                Ok(Loaded {
                    pixels: decode(&bytes)?,
                    bytes: bytes.into(),
                })
            })();
            if tx.try_send(result).is_ok() {
                ctx.request_repaint();
            }
        });
        Self {
            version: doc.version(),
            caption_len: caption.chars().count(),
            caption: caption.chars().take(256).collect(),
            inline_start,
            state: State::Loading(rx),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let State::Loading(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(Loaded { pixels, bytes })) => {
                    self.state = State::Ready(
                        ctx.load_texture(
                            "manuscript illustration",
                            pixels,
                            egui::TextureOptions::LINEAR,
                        ),
                        bytes,
                    );
                }
                Err(async_channel::TryRecvError::Empty) => {}
                _ => self.state = State::Failed,
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, doc: &Document) -> (bool, Option<Inline>) {
        if doc.version() != self.version {
            return (false, None);
        }
        self.poll(ctx);
        let size = ctx.content_rect().size() * 0.78;
        let mut inline = None;
        let modal = egui::Modal::new(Id::new(("illustration", self.version))).show(ctx, |ui| {
            ui.set_max_width(size.x.min(960.));
            ui.set_min_width(size.x.min(240.));
            ui.add(egui::Label::new(egui::RichText::new(&self.caption).heading()).truncate())
                .on_hover_text(&self.caption);
            ui.add_space(4.);
            match &self.state {
                State::Loading(_) => {
                    ui.weak("Opening image…");
                }
                State::Ready(texture, _) => {
                    let available = egui::vec2(ui.max_rect().width(), (size.y - 100.).max(40.));
                    let scale = (available / texture.size_vec2()).min_elem().min(1.);
                    ui.add(
                        egui::Image::new(texture)
                            .fit_to_exact_size(texture.size_vec2() * scale)
                            .alt_text(&self.caption),
                    );
                }
                State::Failed => {
                    ui.label("Image unavailable");
                    ui.weak("Check the image path in Markdown. Use a local PNG or JPEG up to 2 MiB and 16 megapixels.");
                }
            }
            if let (Some(start), State::Ready(texture, _)) = (self.inline_start, &self.state)
                && ui.button("Show on page")
                    .on_hover_text("Keep a snapshot above the description until you edit. Reopen to refresh it.")
                    .clicked()
            {
                inline = Some(Inline { version: self.version, start, caption_len: self.caption_len, texture: texture.clone() });
            }
            ui.button("Back to draft").clicked()
        });
        (
            !modal.inner && !modal.should_close() && inline.is_none(),
            inline,
        )
    }
}

pub(super) struct Inline {
    pub version: DocumentVersion,
    pub start: usize,
    pub caption_len: usize,
    pub texture: egui::TextureHandle,
}

/// Only a complete standalone image has an unambiguous insertion row.
pub(super) fn standalone(
    source: &str,
    selection: [usize; 2],
    caption: &str,
    destination: &str,
) -> Option<usize> {
    let at = source
        .char_indices()
        .nth(selection[0].min(selection[1]))
        .map_or(source.len(), |(i, _)| i);
    let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = source[at..].find('\n').map_or(source.len(), |i| at + i);
    let line = source[start..end].trim_end_matches('\r');
    if line != format!("![{caption}]({destination})")
        && line != format!("![{caption}](<{destination}>)")
    {
        return None;
    }
    Some(source[..start].chars().count() + 2)
}

pub(super) struct Picker {
    anchor: insert::Anchor,
    root: PathBuf,
    selection: [usize; 2],
    listing: Option<Receiver<Option<Vec<String>>>>,
    paths: Vec<String>,
    matches: Vec<usize>,
    filter: String,
    caption: String,
    focus: bool,
    preview: Option<(String, Illustration)>,
    checking: Option<Receiver<bool>>,
    error: Option<&'static str>,
}

impl Picker {
    pub(super) fn open(
        ctx: &egui::Context,
        doc: &Document,
        id: Id,
        selection: [usize; 2],
        engine: &qt_core::Engine,
        access: &EditorFiles,
    ) -> Self {
        let (tx, rx) = async_channel::bounded(1);
        let file = doc.path().to_owned();
        let root = access.root().to_owned();
        let access = access.clone();
        let ctx = ctx.clone();
        engine.runtime_handle().spawn_blocking(move || {
            if !tx.is_closed() && tx.try_send(access.find_illustrations(&file).ok()).is_ok() {
                ctx.request_repaint();
            }
        });
        Self {
            anchor: insert::Anchor::new(id, doc.revision(), selection),
            root,
            selection,
            listing: Some(rx),
            paths: vec![],
            matches: vec![],
            filter: String::new(),
            caption: String::new(),
            focus: true,
            preview: None,
            checking: None,
            error: None,
        }
    }

    pub(super) fn matches(
        &self,
        id: Id,
        doc: &Document,
        selection: [usize; 2],
        access: &EditorFiles,
    ) -> bool {
        self.root == access.root() && self.anchor.matches(id, doc.revision(), selection)
    }

    fn check_file(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        engine: &qt_core::Engine,
        access: &EditorFiles,
    ) {
        let Some((path, preview)) = &self.preview else {
            return;
        };
        let State::Ready(_, bytes) = &preview.state else {
            return;
        };
        let (tx, rx) = async_channel::bounded(1);
        let (bytes, path, access, ctx, draft) = (
            bytes.clone(),
            path.clone(),
            access.clone(),
            ctx.clone(),
            doc.path().to_owned(),
        );
        engine.runtime_handle().spawn_blocking(move || {
            let same = access
                .load_illustration(&draft, &path)
                .is_ok_and(|current| current.as_slice() == bytes.as_ref());
            if tx.try_send(same).is_ok() {
                ctx.request_repaint();
            }
        });
        self.checking = Some(rx);
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        page: &Page,
        engine: &qt_core::Engine,
        access: &EditorFiles,
        action: &mut Option<Formatting>,
    ) -> bool {
        if let Some(rx) = &self.listing {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.matches = (0..paths.len()).collect();
                    self.paths = paths;
                    self.listing = None;
                }
                Err(async_channel::TryRecvError::Empty) => {}
                _ => {
                    self.listing = None;
                    self.error = Some("Could not open this draft’s folder.");
                }
            }
        }
        let waiting = self.checking.is_some();
        let size = ctx.content_rect().size();
        let modal = egui::Modal::new(Id::new(("add picture", doc.version()))).show(ctx, |ui| {
            ui.set_width(400.0_f32.min(size.x * 0.85));
            ui.heading("Add a picture");
            ui.weak("On a blank line or after the current paragraph.");
            ui.add_enabled_ui(!waiting, |ui| {
                let label = ui.label("Picture description");
                let field = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.caption)
                            .desired_width(f32::INFINITY)
                            .hint_text("Describe the picture for readers"),
                    )
                    .labelled_by(label.id);
                if std::mem::take(&mut self.focus) {
                    field.request_focus();
                }
                if field.changed() {
                    self.error = None;
                }
                ui.add_space(6.);
                ui.label("Pictures in this folder and its subfolders");
                if self.listing.is_some() {
                    ui.weak("Looking for pictures…");
                } else if self.paths.is_empty() {
                    ui.weak("Place a PNG or JPEG beside your draft and reopen Picture.");
                } else {
                    let mut area =
                        egui::ScrollArea::vertical().max_height((size.y * 0.17).min(135.));
                    if self.paths.len() > 6
                        && ui
                            .add(
                                egui::TextEdit::singleline(&mut self.filter)
                                    .hint_text("Find a picture")
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                    {
                        let filter = self.filter.to_lowercase();
                        self.matches = self
                            .paths
                            .iter()
                            .enumerate()
                            .filter(|(_, path)| path.to_lowercase().contains(&filter))
                            .map(|(i, _)| i)
                            .collect();
                        self.preview = None;
                        self.error = None;
                        area = area.vertical_scroll_offset(0.);
                    }
                    if self.matches.is_empty() {
                        ui.weak("No matching pictures.");
                    }
                    let height = ui.spacing().interact_size.y;
                    area.show_rows(ui, height, self.matches.len(), |ui, rows| {
                        for &index in &self.matches[rows] {
                            let path = &self.paths[index];
                            let selected = self.preview.as_ref().is_some_and(|(p, _)| p == path);
                            if ui
                                .add_sized(
                                    [ui.available_width(), height],
                                    egui::Button::selectable(selected, path).truncate(),
                                )
                                .on_hover_text(path)
                                .clicked()
                            {
                                self.error = None;
                                self.preview = Some((
                                    path.clone(),
                                    Illustration::open(
                                        ctx,
                                        doc,
                                        &self.caption,
                                        path,
                                        None,
                                        engine,
                                        access,
                                    ),
                                ));
                            }
                        }
                    });
                }
            });
            let mut ready = false;
            if let Some((_, preview)) = &mut self.preview {
                preview.poll(ctx);
                match &preview.state {
                    State::Loading(_) => {
                        ui.weak("Opening image…");
                    }
                    State::Failed => {
                        ui.label(
                            "Image unavailable. Use a PNG or JPEG up to 2 MiB and 16 megapixels.",
                        );
                    }
                    State::Ready(texture, _) => {
                        ready = !self.caption.trim().is_empty();
                        let scale = (egui::vec2(ui.available_width(), size.y * 0.22)
                            / texture.size_vec2())
                        .min_elem()
                        .min(1.);
                        ui.add(
                            egui::Image::new(texture)
                                .fit_to_exact_size(texture.size_vec2() * scale)
                                .alt_text(&self.caption),
                        );
                    }
                }
            }
            if let Some(err) = self.error {
                ui.label(err);
            }
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    return false;
                }
                if ui
                    .add_enabled(
                        ready && !waiting,
                        egui::Button::new(if waiting {
                            "Checking…"
                        } else {
                            "Insert picture"
                        }),
                    )
                    .clicked()
                {
                    self.check_file(ctx, doc, engine, access);
                }
                true
            })
            .inner
        });
        if !modal.inner || modal.should_close() {
            return false;
        }
        if let Some(rx) = &self.checking {
            match rx.try_recv() {
                Err(async_channel::TryRecvError::Empty) => return true,
                Ok(true) => {
                    if let Some((path, _)) = &self.preview
                        && let Some((next, selection)) = page.insert_illustration(
                            doc.text(),
                            self.selection,
                            self.caption.trim(),
                            path,
                        )
                    {
                        *action = Some(Formatting::Insertion(self.anchor, next, selection));
                        return false;
                    }
                    self.error = Some(
                        "Use a plain description and place the cursor in a paragraph or on a blank line.",
                    );
                }
                _ => {
                    self.preview = None;
                    self.error = Some("The picture changed or moved. Select it again.");
                }
            }
            self.checking = None;
            ctx.request_repaint();
        }
        true
    }
}
