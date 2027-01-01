//! Local carousel authoring. JPEG decoding, storage and export stay on workers.
mod assistance;
mod finish;
mod guides;
mod outline;
mod reel;
mod release;
mod story;
use qt_runtime::qt_extensions::workbench::publisher;
mod queue;
use super::{Manager, Runtime};
use anyhow::{Context, Result};
use egui::{TextEdit, Ui};
use qt_runtime::qt_extensions::workbench::instagram::{Binding, Draft, Prepared, Record};
pub(super) use queue::Queue;
use std::path::Path;

struct Preview {
    revision: String,
    images: Vec<egui::ColorImage>,
}
impl Preview {
    fn decode(p: Prepared) -> Result<Self> {
        let mut images = Vec::new();
        for i in 0..3 {
            let jpg =
                image::load_from_memory(p.jpeg(i).context("Missing carousel card")?)?.into_rgb8();
            images.push(egui::ColorImage::from_rgb(
                [jpg.width() as usize, jpg.height() as usize],
                jpg.as_raw(),
            ));
        }
        Ok(Self {
            revision: p.revision().into(),
            images,
        })
    }
}
enum Update {
    Delivery(Box<release::Delivery>),
    Outline(outline::Change),
    Reel(Box<reel::Plan>),
    Story(Box<story::Session>, bool),
    Portrait(String, egui::ColorImage),
    Cut(finish::Review, egui::ColorImage),
    Played,
    Guides(guides::Change),
    Loaded(Box<Record>, Option<Result<Preview>>),
    Preview(Preview),
    Suggestions(assistance::Suggestions),
    Saved(Box<Record>),
    Exported(String),
}

#[derive(Default)]
pub(super) struct Panel {
    delivery: Option<release::Delivery>,
    show_delivery: bool,
    guides: Option<guides::Library>,
    outline: Option<outline::Picker>,
    reel: Option<reel::Editor>,
    story: Option<story::Editor>,
    finish: Option<finish::Editor>,
    assistance: assistance::Assistance,
    draft: Draft,
    saved: Record,
    loaded: bool,
    pending: Option<async_channel::Receiver<Result<Update>>>,
    message: String,
    preview: Option<(String, Vec<egui::TextureHandle>)>,
    card: usize,
    drag: egui::Vec2,
    discard: bool,
}
fn field(ui: &mut Ui, label: &str, v: &mut String, hint: &str) {
    ui.label(label);
    ui.add(
        TextEdit::singleline(v)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
}

/// Browsing prepared images never reorders the draft or changes its review.
fn browse(
    ui: &mut Ui,
    images: &[egui::TextureHandle],
    draft: &Draft,
    card: &mut usize,
    drag: &mut egui::Vec2,
) {
    let width = ui.available_width().clamp(1., 328.);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(width), egui::Sense::click_and_drag());
    let before = *card;
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    if response.has_focus() && response.enabled() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                *card = card.saturating_sub(1);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                *card = (*card + 1).min(images.len() - 1);
            }
        });
    }
    let horizontal = |d: egui::Vec2| d.x.abs() > d.y.abs() * 1.25;
    let mut offset = 0.;
    if response.dragged_by(egui::PointerButton::Primary) {
        *drag = response.total_drag_delta().unwrap_or_default();
        if horizontal(*drag) {
            let left = if *card + 1 < images.len() { -width } else { 0. };
            let right = if *card > 0 { width } else { 0. };
            offset = drag.x.clamp(left, right);
        } else {
            ui.scroll_with_delta_animation(
                egui::vec2(0., response.drag_delta().y),
                egui::style::ScrollAnimation::none(),
            );
        }
    } else {
        let delta = std::mem::take(drag);
        if response.drag_stopped_by(egui::PointerButton::Primary)
            && horizontal(delta)
            && delta.x.abs() >= (width * 0.18).clamp(24., 52.)
        {
            *card = if delta.x < 0. {
                (*card + 1).min(images.len() - 1)
            } else {
                card.saturating_sub(1)
            };
        }
    }
    if before != *card {
        // Repaint the card fields and thumbnail selection above this widget.
        ui.ctx().request_repaint();
    }
    let painter = ui.painter_at(rect);
    for (i, image) in images.iter().enumerate() {
        let x = (i as f32 - *card as f32) * width + offset;
        if x.abs() < width {
            painter.image(
                image.id(),
                rect.translate(egui::vec2(x, 0.)),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            0.,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    let description = format!(
        "{} of {} · {}",
        *card + 1,
        images.len(),
        draft.cards[*card].alt
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Image, response.enabled(), &description)
    });
    response.on_hover_and_drag_cursor(egui::CursorIcon::Grab);
    ui.label(description);
    ui.weak("Swipe or focus the image and use ← →");
}

impl Panel {
    fn job(
        &mut self,
        ui: &Ui,
        runtime: &Runtime,
        binding: &Binding,
        work: impl FnOnce(&Binding, &Manager, &Path) -> Result<Update> + Send + 'static,
    ) {
        let root = runtime.engine().cwd().to_owned();
        let manager = Manager::new(runtime.agent_home());
        let binding = binding.clone();
        let ctx = ui.ctx().clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        self.message.clear();
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || work(&binding, &manager, &root))
                .await
                .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
            ctx.request_repaint();
        });
    }

    fn show_preview(&mut self, ui: &Ui, p: Preview) {
        self.preview = Some((
            p.revision,
            p.images
                .into_iter()
                .map(|image| {
                    ui.ctx()
                        .load_texture("carousel", image, egui::TextureOptions::LINEAR)
                })
                .collect(),
        ));
    }

    fn poll(&mut self, ui: &Ui) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Carousel worker stopped")),
        };
        self.pending = None;
        match result {
            Err(e) => {
                self.message = format!("{e:#}");
                if self.guides.is_none()
                    && self.outline.is_none()
                    && self.delivery.is_none()
                    && self.reel.is_none()
                    && self.story.is_none()
                    && self.finish.is_none()
                {
                    self.preview = None;
                }
            }
            Ok(Update::Delivery(details)) => {
                self.delivery = Some(*details);
                self.show_delivery = true;
            }
            Ok(Update::Loaded(saved, preview)) => {
                self.saved = *saved;
                self.draft = self.saved.draft.clone();
                if let Some(p) = preview {
                    match p {
                        Ok(p) => {
                            if Some(&p.revision) != self.saved.reviewed.as_ref() {
                                self.message = "Images changed. Review the new preview.".into();
                            }
                            self.show_preview(ui, p);
                        }
                        Err(e) => self.message = format!("{e:#}"),
                    }
                }
            }
            Ok(Update::Cut(review, cover)) => {
                if let Some(editor) = &mut self.finish {
                    editor.review = Some((
                        review,
                        ui.ctx()
                            .load_texture("Reel cover", cover, egui::TextureOptions::LINEAR),
                    ));
                }
            }
            Ok(Update::Played) => self.message = "Player closed".into(),
            Ok(Update::Story(session, saved)) => {
                self.story = Some(story::Editor::new(*session));
                self.message = if saved {
                    "Story draft saved".into()
                } else {
                    String::new()
                };
            }
            Ok(Update::Portrait(revision, image)) => {
                if let Some(editor) = &mut self.story {
                    editor.preview = Some((
                        revision,
                        ui.ctx().load_texture(
                            "story portrait",
                            image,
                            egui::TextureOptions::LINEAR,
                        ),
                    ));
                }
            }
            Ok(Update::Reel(plan)) => {
                self.outline = None;
                self.reel = Some(reel::Editor::new(*plan));
                self.message = "Shot list saved privately".into();
            }
            Ok(Update::Outline(result)) => self.outline_result(result),
            Ok(Update::Guides(result)) => self.guide_result(result),
            Ok(Update::Saved(record)) => {
                self.saved = *record;
                self.message = if self.saved.reviewed.is_some() {
                    "Review saved locally."
                } else {
                    "Draft saved."
                }
                .into();
            }
            Ok(Update::Suggestions(s)) => self.assistance.receive(s),
            Ok(Update::Preview(p)) => self.show_preview(ui, p),
            Ok(Update::Exported(path)) => {
                if let Some(editor) = &mut self.story {
                    editor.exported = true;
                }
                if let Some(editor) = &mut self.finish {
                    editor.exported = true;
                }
                self.message = format!("Exported · {path}");
            }
        }
    }

    fn ui(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        campaign: &qt_runtime::qt_extensions::workbench::instagram::Campaign,
        publisher: Option<&publisher::Binding>,
        chat: &qt_core::Conversation,
        campaigns: &mut bool,
    ) {
        let binding = &campaign.binding;
        let name = &campaign.name;
        if !self.loaded {
            self.loaded = true;
            self.job(ui, runtime, binding, |b, m, r| {
                let record = b.load(m, r)?;
                let preview = record
                    .reviewed
                    .as_ref()
                    .map(|_| b.preview(m, r, &record.draft).and_then(Preview::decode));
                Ok(Update::Loaded(Box::new(record), preview))
            });
        }
        self.poll(ui);
        if !self.assistance.check_destination(chat) {
            self.message = "Model changed. Preview the copy request again.".into();
        }
        if self.pending.is_some() {
            ui.spinner();
            ui.disable();
        }
        if self.show_delivery {
            self.delivery_ui(ui, runtime, binding);
            return;
        }
        if self.finish.is_some() {
            self.finish_ui(ui, runtime, binding);
            return;
        }
        if self.story.is_some() {
            self.story_ui(ui, runtime, binding);
            return;
        }
        if self.reel.is_some() {
            self.reel_ui(ui, runtime, binding);
            return;
        }
        if self.outline.is_some() {
            self.outline_ui(ui, runtime, binding);
            return;
        }
        if self.guides.is_some() {
            self.guide_ui(ui, runtime, binding);
            return;
        }
        let mut guides = false;
        ui.horizontal_wrapped(|ui| {
            if binding.campaign_key() == "main" {
                ui.heading("Carousel");
            } else {
                let width = (ui.available_width() - 234.).clamp(60., 210.);
                ui.add_sized(
                    [width, 24.],
                    egui::Label::new(egui::RichText::new(name).strong()).truncate(),
                )
                .on_hover_text(name);
            }
            *campaigns = ui
                .small_button("Campaigns")
                .on_hover_text("Local campaign drafts")
                .clicked();
            if ui.small_button("Reload").clicked() {
                self.discard = true;
            }
            guides = ui
                .small_button("Guides")
                .on_hover_text("Private briefs and account guidance")
                .clicked();
        });
        if *campaigns {
            return;
        }
        if guides {
            self.job(ui, runtime, binding, |b, m, r| {
                Ok(Update::Guides(guides::Change::List(b.guides(m, r)?)))
            });
            return;
        }
        if self.discard {
            if ui.button("Discard edits and reload").clicked() {
                *self = Self {
                    delivery: self.delivery.take(),
                    ..Default::default()
                };
                ui.ctx().request_repaint();
            }
            if ui.button("Cancel").clicked() {
                self.discard = false;
            }
            return;
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let before = self.draft.clone();
            field(
                ui,
                "Brief",
                &mut self.draft.brief,
                "What should readers take away?",
            );
            field(
                ui,
                "Destination · unverified",
                &mut self.draft.account,
                "@account",
            );
            ui.label("Caption");
            ui.add(
                TextEdit::multiline(&mut self.draft.caption)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            field(
                ui,
                "Disclosure",
                &mut self.draft.disclosure,
                "Sponsorship, AI media or none",
            );
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                for index in 0..3 {
                    ui.selectable_value(&mut self.card, index, format!("Card {}", index + 1));
                }
                for (label, next) in [
                    ("Move earlier", self.card.checked_sub(1)),
                    ("Move later", (self.card < 2).then_some(self.card + 1)),
                ] {
                    if ui
                        .add_enabled(next.is_some(), egui::Button::new(label))
                        .clicked()
                        && let Some(to) = next
                    {
                        self.draft.cards.swap(self.card, to);
                        self.card = to;
                    }
                }
            });
            let card = &mut self.draft.cards[self.card];
            field(ui, "Project JPEG", &mut card.source, "images/photo.jpg");
            field(
                ui,
                "Alt text",
                &mut card.alt,
                "Describe what this image conveys",
            );
            field(
                ui,
                "Card purpose",
                &mut card.purpose,
                "Private note · why include this image?",
            );
            ui.collapsing("Square crop", |ui| {
                ui.add(egui::Slider::new(&mut card.x, 0..=1000).text("Horizontal"));
                ui.add(egui::Slider::new(&mut card.y, 0..=1000).text("Vertical"));
            });
            if before != self.draft {
                self.assistance = assistance::Assistance::default();
            }
            if let Some(source) = publisher
                && ui.button("From episode transcript").clicked()
            {
                let source = source.clone();
                self.job(ui, runtime, binding, move |b, m, r| {
                    b.load(m, r)?;
                    Ok(Update::Outline(outline::Change::Episodes(
                        source.episodes(m, r)?,
                    )))
                });
                return;
            }
            if ui
                .button("Reel shot list")
                .on_hover_text("Open this campaign’s saved production plan")
                .clicked()
            {
                self.job(ui, runtime, binding, |b, m, r| {
                    let plan = b.reel(m, r)?.context(
                        "No shot list yet. Choose From episode transcript to create one.",
                    )?;
                    Ok(Update::Reel(Box::new(plan)))
                });
                return;
            }
            if ui
                .button("Prepare Reel")
                .on_hover_text("Review a finished portrait MP4 with its cover and subtitles")
                .clicked()
            {
                self.finish = Some(Default::default());
                self.message.clear();
                return;
            }
            let ready = self.saved.version > 0
                && self.draft == self.saved.draft
                && !self.draft.cards[self.card].source.is_empty();
            if ui
                .add_enabled(ready, egui::Button::new("Prepare Story"))
                .on_disabled_hover_text("Save the carousel with a photo on this card first.")
                .on_hover_text("Create a separate portrait from the selected card’s original photo")
                .clicked()
            {
                let version = self.saved.version;
                let card = self.card;
                self.job(ui, runtime, binding, move |b, m, r| {
                    Ok(Update::Story(
                        Box::new(b.open_story(m, r, version, card)?),
                        false,
                    ))
                });
                return;
            }
            self.assistance(ui, runtime, binding, chat);
            if before != self.draft {
                self.preview = None;
                self.message.clear();
            }
            let version = self.saved.version;
            let reviewed = self.preview.as_ref().is_some_and(|(rev, _)| {
                Some(rev) == self.saved.reviewed.as_ref() && self.saved.draft == self.draft
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.draft != self.saved.draft,
                        egui::Button::new("Save draft"),
                    )
                    .clicked()
                {
                    let draft = self.draft.clone();
                    self.job(ui, runtime, binding, move |b, m, r| {
                        Ok(Update::Saved(Box::new(
                            b.save(m, r, &draft, version, None)?,
                        )))
                    });
                }
                if ui.button("Preview all three").clicked() {
                    let draft = self.draft.clone();
                    self.job(ui, runtime, binding, move |b, m, r| {
                        Ok(Update::Preview(Preview::decode(b.preview(m, r, &draft)?)?))
                    });
                }
            });
            if !reviewed && ui.small_button("Publication history").clicked() {
                self.open_delivery(ui, runtime, binding);
                return;
            }
            let Some((revision, images)) = &self.preview else {
                return;
            };
            ui.separator();
            let gap = ui.spacing().item_spacing.x;
            let padding = ui.spacing().button_padding.x;
            let size = ((ui.available_width() - 2. * gap) / 3. - 2. * padding)
                .floor()
                .clamp(1., 96.);
            ui.horizontal(|ui| {
                for (i, image) in images.iter().enumerate() {
                    let thumbnail = ui.add(
                        egui::Button::image(egui::Image::new((
                            image.id(),
                            egui::Vec2::splat(size),
                        )))
                        .selected(i == self.card),
                    );
                    if thumbnail.clicked() {
                        self.card = i;
                    }
                    thumbnail.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Button,
                            thumbnail.enabled(),
                            i == self.card,
                            format!("Card {} · {}", i + 1, self.draft.cards[i].alt),
                        )
                    });
                }
            });
            browse(ui, images, &self.draft, &mut self.card, &mut self.drag);
            ui.strong(format!(
                "{} · Disclosure · {}",
                self.draft.account, self.draft.disclosure
            ));
            ui.label(&self.draft.caption);
            ui.collapsing("Release revision", |ui| {
                ui.label(revision);
            });
            if reviewed {
                ui.strong("Reviewed · local export");
                if ui.button("Publication details").clicked() {
                    self.open_delivery(ui, runtime, binding);
                } else if ui.button("Export carousel").clicked() {
                    self.job(ui, runtime, binding, move |b, m, r| {
                        Ok(Update::Exported(
                            b.export(m, r, version)?.display().to_string(),
                        ))
                    });
                }
            } else if ui.button("Review carousel").clicked() {
                let draft = self.draft.clone();
                let revision = revision.clone();
                self.job(ui, runtime, binding, move |b, m, r| {
                    Ok(Update::Saved(Box::new(b.save(
                        m,
                        r,
                        &draft,
                        version,
                        Some(&revision),
                    )?)))
                });
            }
        });
    }
}
