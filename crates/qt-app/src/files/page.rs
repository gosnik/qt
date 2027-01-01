//! The editor owns Markdown. The page and its selections are a reversible
//! presentation of the current revision, never another file or draft.
mod illustration;
mod insert;
#[cfg(test)]
mod native_picture;
mod passage;
mod recovery;
#[cfg(all(test, windows))]
mod windows_clipboard;
use super::*;
use egui::{
    Id, Key, Modifiers, RichText, TextFormat,
    text::{ByteIndex, CCursor, CCursorRange, LayoutJob, LayoutSection},
};
pub(super) use passage::Window;
use qt_novel::page::{BlockStyle, Format, Page};

type History = egui::util::undoer::Undoer<(CCursorRange, String)>;

enum Formatting {
    Text(Format),
    Block(BlockStyle),
    Task,
    Insertion(insert::Anchor, String, [usize; 2]),
}

#[derive(Default)]
pub(super) struct Presentation {
    pub source: bool,
    illustration: Option<illustration::Illustration>,
    picker: Option<illustration::Picker>,
    inline_image: Option<illustration::Inline>,
    review: bool,
    insert: Option<insert::Draft>,
    after_modal: Option<Id>,
    action: Option<Formatting>,
    suggestion: Option<recovery::Suggestion>,
    message: Option<&'static str>,
    cache: Option<(Revision, Arc<Page>)>,
    note_origin: Option<(Id, Revision, [usize; 2])>,
    pub(super) note_target: Option<(Id, Revision, [usize; 2])>,
}

fn cursor([a, b]: [usize; 2]) -> CCursorRange {
    CCursorRange::two(CCursor::new(a), CCursor::new(b))
}
fn indices(range: CCursorRange) -> [usize; 2] {
    [range.secondary.index.0, range.primary.index.0]
}

// The editor treats an unconsumed Ctrl+U as a deletion, even with Alt.
// Consume repeats too, but change the list only on the initial press.
fn checklist_shortcut(ui: &egui::Ui, focused: bool) -> bool {
    focused
        && ui.input_mut(|input| {
            let mut pressed = false;
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key: Key::U,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                    && modifiers.command
                    && modifiers.alt
                    && !modifiers.shift
                {
                    pressed |= !repeat;
                    return false;
                }
                true
            });
            pressed
        })
}

fn checklist_button(ui: &mut egui::Ui, task: bool, focused: bool) -> bool {
    let shortcut = checklist_shortcut(ui, focused);
    let label = if task { "Remove box" } else { "Checklist" };
    let button = if !task && ui.available_size_before_wrap().x < 72. {
        // A lone wrapped button would shift the page as the caret leaves a task.
        let button = ui.add(egui::Button::new("").min_size(egui::vec2(24., 20.)));
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let color = ui.style().interact(&button).fg_stroke.color;
        let center = button.rect.center();
        ui.painter().rect_stroke(
            egui::Rect::from_center_size(center, egui::Vec2::splat(12.)),
            2.,
            (1., color),
            egui::StrokeKind::Inside,
        );
        ui.painter().line(
            [(-3., 0.), (-1., 2.), (3., -2.)]
                .map(|(x, y)| center + egui::vec2(x, y))
                .to_vec(),
            (1.5, color),
        );
        button
    } else {
        ui.small_button(label)
    };
    button
        .on_hover_text(insert::hint(
            ui,
            "Checklist · Add boxes to selected lines or remove them and keep the list",
            Key::U,
        ))
        .clicked()
        || shortcut
}

fn task_button(ui: &mut egui::Ui, done: bool, focused: bool) -> bool {
    let label = if done { "Reopen task" } else { "Mark done" };
    ui.small_button(label)
        .on_hover_text(insert::hint(ui, label, Key::Enter))
        .clicked()
        || (focused && ui.input_mut(|i| insert::shortcut(i, Key::Enter)))
}

impl Presentation {
    pub fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        doc: &Document,
        caret: &mut [usize; 2],
        engine: &qt_core::Engine,
        access: Option<&EditorFiles>,
    ) -> bool {
        let selection = *caret;
        let id = Id::new(("document", doc.id(), doc.session()));
        let focused = ui.memory(|m| m.has_focus(id));
        // The modal layer owns keyboard focus for its entire closing frame.
        // Restore the editor after egui has retired that layer.
        let mut focus = self.after_modal.take() == Some(id);
        let current = self
            .cache
            .as_ref()
            .filter(|(revision, _)| *revision == doc.revision())
            .map(|(_, p)| p);
        if self.source
            || !current.is_some_and(|p| {
                self.suggestion.as_ref().is_some_and(|s| {
                    s.matches(id, doc.revision(), selection.map(|at| p.display(at)))
                })
            })
        {
            self.suggestion = None;
        }
        let selected =
            |kind| current.is_some_and(|p| p.has_format(selection.map(|i| p.display(i)), kind));
        if self.source
            || access.is_none()
            || self
                .inline_image
                .as_ref()
                .is_some_and(|image| image.version != doc.version())
        {
            self.inline_image = None;
        }
        ui.horizontal_wrapped(|ui| {
            let width = ui.available_width();
            let compact = width < 810.;
            ui.spacing_mut().item_spacing.x = if compact { 2. } else { 3. };
            ui.spacing_mut().button_padding.x = if compact { 3. } else { 5. };
            if !self.source {
                let mut button = |ui: &mut egui::Ui, format, text: RichText, hint: &str| {
                    if ui
                        .add(egui::Button::new(text).selected(selected(format)))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.action = Some(Formatting::Text(format));
                        focus = true;
                    }
                };
                button(
                    ui,
                    Format::Heading(0),
                    "Paragraph".into(),
                    "Normal paragraph",
                );
                button(
                    ui,
                    Format::Heading(1),
                    RichText::new("Chapter").strong(),
                    "Chapter heading",
                );
                button(
                    ui,
                    Format::Heading(2),
                    RichText::new("Section").strong(),
                    "Section heading",
                );
                ui.separator();
                button(
                    ui,
                    Format::Bold,
                    RichText::new(" B ").strong(),
                    "Bold selection · Ctrl B",
                );
                button(
                    ui,
                    Format::Italic,
                    RichText::new(" I ").italics(),
                    "Italic selection · Ctrl I",
                );
                ui.separator();
            }
            if ui
                .small_button(if self.source { "Show page" } else { "Markdown" })
                .on_hover_text("Switch between the page and its Markdown source")
                .clicked()
            {
                self.source = !self.source;
                self.inline_image = None;
                self.message = None;
                focus = true;
            }
            let selected = selection[0] != selection[1];
            self.review |= ui
                .add_enabled(selected, egui::Button::new("Review…").small())
                .on_hover_text("Ask for a margin note · Ctrl Shift M")
                .on_disabled_hover_text("Select prose for review first")
                .clicked();
            // Keep the same row break as the selection moves between prose
            // and the shorter picture, table and footnote controls.
            if !self.source && width < 725. {
                ui.end_row();
            }
            let mut show_blocks = !self.source;
            if !self.source
                && let Some(page) = current
            {
                let illustration = page.illustration(selection);
                show_blocks = illustration.is_none();
                if let Some((caption, destination)) = illustration
                    && let Some(access) = access
                {
                    let pinned = self.inline_image.as_ref().is_some_and(|image| {
                        let [a, b] = selection.map(|offset| page.display(offset));
                        let end = image.start + image.caption_len;
                        image.start <= a.min(b) && a.max(b) <= end
                    });
                    let (label, hint) = if pinned {
                        (
                            "Hide image",
                            "Hide this snapshot · Ctrl Enter. Reopen to see changes to the image file.",
                        )
                    } else {
                        ("View image", "Preview this local illustration · Ctrl Enter")
                    };
                    if ui.small_button(label).on_hover_text(hint).clicked()
                        || (focused
                            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)))
                    {
                        if pinned {
                            self.inline_image = None;
                            focus = true;
                        } else {
                            self.illustration = Some(illustration::Illustration::open(
                                ui.ctx(),
                                doc,
                                caption,
                                destination,
                                illustration::standalone(
                                    doc.text(),
                                    selection,
                                    caption,
                                    destination,
                                ),
                                engine,
                                access,
                            ));
                        }
                    }
                }
                let jumps = page.note_jumps(selection);
                if !jumps.is_empty() {
                    show_blocks = false;
                    let shortcut =
                        focused && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
                    let origin = self
                        .note_origin
                        .filter(|(owner, revision, _)| *owner == id && *revision == doc.revision())
                        .map(|(_, _, reference)| reference);
                    let direct = match jumps.as_slice() {
                        [only] => Some(only),
                        many => many.iter().find(|j| Some(j.reference) == origin),
                    };
                    let mut chosen = None;
                    if let Some(note) = direct {
                        if note.to_definition
                            && (ui.small_button("Edit note")
                                .on_hover_text(insert::hint(ui, "Revise this footnote", Key::F))
                                .clicked()
                                || (focused && ui.input_mut(|i| insert::shortcut(i, Key::F))))
                        {
                            if let Some((body, count)) = page.plain_footnote(doc.text(), selection) {
                                self.insert = Some(insert::Draft::edit_note(
                                    id, doc.revision(), selection, body, count,
                                ));
                            } else {
                                self.message = Some("Use Go to note to edit this formatted or multi-line note.");
                            }
                        }
                        let title = if note.to_definition {
                            "Go to note"
                        } else {
                            "Back to reference"
                        };
                        if ui
                            .small_button(title)
                            .on_hover_text(format!("Footnote {} · Ctrl Enter", note.label))
                            .clicked()
                            || shortcut
                        {
                            chosen = Some(note);
                        }
                    }
                    if jumps.len() > 1 {
                        let button = ui.small_button("References");
                        let popup = id.with(("note-targets", doc.revision(), jumps[0].target));
                        if shortcut && direct.is_none() {
                            egui::Popup::open_id(ui.ctx(), popup);
                        }
                        egui::Popup::menu(&button).id(popup).show(|ui| {
                            egui::ScrollArea::vertical()
                                .max_height(240.)
                                .show(ui, |ui| {
                                    for (i, note) in jumps.iter().enumerate() {
                                        if ui
                                            .button(format!("Reference {} · {}", i + 1, note.label))
                                            .clicked()
                                        {
                                            chosen = Some(note);
                                            ui.close();
                                        }
                                    }
                                });
                        });
                    }
                    if let Some(note) = chosen {
                        self.note_origin =
                            note.to_definition
                                .then_some((id, doc.revision(), note.reference));
                        self.note_target = Some((id, doc.revision(), note.target));
                        *caret = note.target;
                        focus = true;
                    }
                }
                if let Some(cell) = page.cell(selection) {
                    show_blocks = false;
                    // egui schedules keyboard focus traversal before the toolbar
                    // consumes Tab. Cancel that movement only for a handled cell
                    // command so the very next text event reaches the new cell.
                    let cell_tab = |ui: &egui::Ui, modifiers| {
                        if focused && ui.input_mut(|i| consume_cell_tab(i, modifiers)) {
                            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                            true
                        } else {
                            false
                        }
                    };
                    ui.weak(format!("Row {} · Column {}", cell.row, cell.column));
                    for (target, button, hint, mods) in [
                        (
                            cell.previous,
                            "←",
                            "Previous cell · Shift Tab",
                            Modifiers::SHIFT,
                        ),
                        (cell.next, "→", "Next cell · Tab", Modifiers::NONE),
                    ] {
                        if let Some(target) = target
                            && (ui.small_button(button).on_hover_text(hint).clicked()
                                || cell_tab(ui, mods))
                        {
                            *caret = target;
                            focus = true;
                        }
                    }
                    if ui.small_button("Add row")
                        .on_hover_text("Insert a row below · Tab in the last cell")
                        .clicked()
                        || (cell.next.is_none() && cell_tab(ui, Modifiers::NONE))
                    {
                        if let Some((next, target)) = page.insert_table_row(doc.text(), selection) {
                            self.action = Some(Formatting::Insertion(
                                insert::Anchor::new(id, doc.revision(), selection), next, target,
                            ));
                        } else {
                            self.message = Some("Use Markdown to add a row to this table.");
                        }
                        focus = true;
                    }
                }
            }
            if show_blocks {
                if ui
                    .small_button("Footnote")
                    .on_hover_text(insert::hint(ui, "Add a footnote", Key::F))
                    .clicked()
                    || (focused && ui.input_mut(|i| insert::shortcut(i, Key::F)))
                {
                    self.insert = Some(insert::Draft::new(id, doc.revision(), selection, None));
                }
                if (ui.small_button("Link").on_hover_text(insert::hint(ui, "Add, edit or remove a link", Key::L)).clicked()
                    || (focused && ui.input_mut(|i| insert::shortcut(i, Key::L))))
                    && let Some(page) = current
                {
                    let destination = page.inline_link(doc.text(), selection.map(|i| page.display(i)));
                    if selected || destination.is_some() {
                        self.insert = Some(insert::Draft::new(id, doc.revision(), selection, Some(destination.unwrap_or_default())));
                    } else {
                        self.message = Some("Select words or place the cursor in a link.");
                        focus = true;
                    }
                }
                if let Some(access) = access
                    && (ui.small_button("Picture").on_hover_text(insert::hint(ui, "Add a local illustration", Key::J)).clicked()
                        || (focused && ui.input_mut(|i| insert::shortcut(i, Key::J))))
                {
                    self.picker = Some(illustration::Picker::open(ui.ctx(), doc, id, selection, engine, access));
                }
                let task = current.and_then(|page| page.task_at(selection.map(|v| page.display(v))));
                if let Some((_, done)) = task {
                    if task_button(ui, done, focused) {
                        self.action = Some(Formatting::Task);
                        focus = true;
                    }
                } else {
                    for (style, label, hint) in [
                        (
                            BlockStyle::Bullets,
                            "Bullets",
                            "Add or remove bullets on the selected lines",
                        ),
                        (
                            BlockStyle::Numbers,
                            "Numbers",
                            "Add or remove numbering for a whole paragraph or list",
                        ),
                        (
                            BlockStyle::Quote,
                            "Quote",
                            "Add or remove a quotation on the selected lines",
                        ),
                    ] {
                        if ui.small_button(label).on_hover_text(hint).clicked() {
                            self.action = Some(Formatting::Block(style));
                            focus = true;
                        }
                    }
                }
                if checklist_button(ui, task.is_some(), focused) {
                    self.action = Some(Formatting::Block(BlockStyle::Checklist));
                    focus = true;
                }
            }
            if !self.source && !show_blocks && checklist_shortcut(ui, focused) {
                self.message = Some("Choose a paragraph or list item to make a checklist.");
            }
            if self.source || self.action.is_some() || self.message.is_some() {
                self.suggestion = None;
            }
            if let Some(msg) = self.message {
                ui.weak(msg);
            } else if let (Some(suggestion),Some(page)) = (&self.suggestion,current)
                && *caret == selection
                && let Some(expanded) = suggestion.show(ui,id) {
                    *caret = page.selection(expanded);
                    self.suggestion = None;
                    focus = true;
            }
        });
        if let Some(mut picker) = self.picker.take() {
            let Some(access) =
                access.filter(|a| !self.source && picker.matches(id, doc, selection, a))
            else {
                self.message = Some("The draft or selection changed. Choose the picture again.");
                return false;
            };
            if picker.show(
                ui.ctx(),
                doc,
                &self.projection(doc),
                engine,
                access,
                &mut self.action,
            ) {
                self.picker = Some(picker);
                return false;
            }
            self.after_modal = Some(id);
            ui.ctx().request_repaint();
            return true;
        }
        if let Some(mut draft) = self.insert.take() {
            if self.source || !draft.anchor.matches(id, doc.revision(), selection) {
                self.message = Some("The draft or selection changed. Choose the passage again.");
                return false;
            }
            if draft.show(ui.ctx(), doc, &self.projection(doc), &mut self.action) {
                self.insert = Some(draft);
                return false;
            }
            self.after_modal = Some(id);
            ui.ctx().request_repaint();
            return true;
        }
        if let Some(preview) = &mut self.illustration {
            let (open, image) = if self.source || access.is_none() {
                (false, None)
            } else {
                preview.show(ui.ctx(), doc)
            };
            if !open {
                self.illustration = None;
                if let Some(mut image) = image
                    && let Some(page) = current
                {
                    image.start = page.display(image.start);
                    self.inline_image = Some(image);
                }
                self.after_modal = Some(id);
                ui.ctx().request_repaint();
                return true;
            } else {
                return false;
            }
        }
        if selection[0] != selection[1] && ui.memory(|m| m.has_focus(id)) {
            self.review |=
                ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::M));
        }
        if !self.source && ui.memory(|m| m.has_focus(id)) {
            for (key, format) in [(Key::B, Format::Bold), (Key::I, Format::Italic)] {
                if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                    self.action = Some(Formatting::Text(format));
                    focus = true;
                }
            }
        }

        focus
    }

    pub(super) fn projection(&mut self, doc: &Document) -> Arc<Page> {
        if self
            .cache
            .as_ref()
            .is_none_or(|(revision, _)| *revision != doc.revision())
        {
            self.cache = Some((
                doc.revision(),
                Arc::new(Page::parse(doc.text()).unwrap_or_else(|_| Page::plain(doc.text()))),
            ));
        }
        self.cache.as_ref().unwrap().1.clone()
    }
}

fn image_size(image: &illustration::Inline, width: f32) -> egui::Vec2 {
    let size = image.texture.size_vec2();
    size * (width.max(1.) / size.x).min(220. / size.y).min(1.)
}

fn reserve_image(mut galley: Arc<egui::Galley>, start: usize, height: f32) -> Arc<egui::Galley> {
    let row = galley.layout_from_cursor(CCursor::new(start)).row;
    if row >= galley.rows.len() {
        return galley;
    }
    let delta = height + 8.;
    let value = Arc::make_mut(&mut galley);
    for placed in &mut value.rows[row..] {
        placed.pos.y += delta;
    }
    value.rect.max.y += delta;
    value.mesh_bounds.max.y += delta;
    galley
}

fn layout(ui: &egui::Ui, page: &Page, width: f32) -> Arc<egui::Galley> {
    layout_part(ui, page, width, &page.text, 0)
}

fn layout_part(
    ui: &egui::Ui,
    page: &Page,
    width: f32,
    text: &str,
    start: usize,
) -> Arc<egui::Galley> {
    // The full-page path needs no additional scalar scan.
    let full = start == 0 && text.as_ptr() == page.text.as_ptr() && text.len() == page.text.len();
    let end = if full {
        usize::MAX
    } else {
        start + text.chars().count()
    };
    let base = egui::FontSelection::Default.resolve(ui.style());
    let ink = ui
        .visuals()
        .override_text_color
        .unwrap_or_else(|| ui.visuals().widgets.inactive.text_color());
    let mut job = LayoutJob {
        text: text.to_owned(),
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    job.wrap.max_width = width;
    let mut events = Vec::new();
    for m in &page.marks {
        let from = m.visible.start.max(start);
        let to = m.visible.end.min(end);
        if from < to {
            events.push((from - start, m.format, true));
            events.push((to - start, m.format, false));
        }
    }
    events.sort_by_key(|(at, _, start)| (*at, *start));
    let mut active = [0i32; 3];
    let mut heading = 0;
    let mut scalars = text
        .char_indices()
        .chain([(text.len(), '\0')])
        .enumerate()
        .peekable();
    let mut start = 0;
    for (at, kind, open) in events
        .into_iter()
        .chain([(usize::MAX, Format::Bold, false)])
    {
        while scalars.peek().is_some_and(|(n, _)| *n < at) {
            scalars.next();
        }
        let end = scalars.peek().map_or(text.len(), |(_, v)| v.0);
        if end > start || text.is_empty() {
            let mut font = base.clone();
            let bold = active[0] > 0 || heading > 0;
            if bold {
                let family = egui::FontFamily::Name(
                    if matches!(font.family, egui::FontFamily::Name(_)) {
                        "ManuscriptBold"
                    } else {
                        "SansBold"
                    }
                    .into(),
                );
                if ui.fonts(|f| f.families().contains(&family)) {
                    font.family = family;
                }
            }
            font.size *= match heading {
                0 => 1.,
                1 => 1.55,
                2 => 1.28,
                _ => 1.12,
            };
            let line = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().extra_text_line_spacing;
            let format = TextFormat {
                font_id: font,
                color: if active[2] > 0 {
                    ui.visuals().hyperlink_color
                } else {
                    ink
                },
                italics: active[1] > 0,
                line_height: Some(line),
                ..Default::default()
            };
            // LayoutJob::append coalesces identical formats. Keep script
            // boundaries even when both sides use the same manuscript font.
            let mut section = |from, to| {
                job.sections.push(LayoutSection {
                    byte_range: ByteIndex(from)..ByteIndex(to),
                    leading_space: 0.,
                    format: format.clone(),
                })
            };
            let part = &text[start..end];
            let mut run = 0;
            let mut rtl = None;
            for (pos, ch) in part.char_indices() {
                let direction = logical::rtl_script(ch);
                if rtl.is_some_and(|prior| prior != direction) {
                    section(start + run, start + pos);
                    run = pos;
                }
                rtl = Some(direction);
            }
            section(start + run, end);
        }
        start = end;
        let change = if open { 1 } else { -1 };
        match kind {
            Format::Bold => active[0] += change,
            Format::Italic => active[1] += change,
            Format::Link => active[2] += change,
            Format::Heading(n) => heading = if open { n } else { 0 },
        }
    }
    if full {
        align_tables(ui, page, &mut job);
    }
    ui.fonts_mut(|f| f.layout_job(job))
}

// Split the existing layout sections at table guides. Leading space belongs
// to the guide rather than the document, keeping caret and copy ranges exact.
fn align_tables(ui: &egui::Ui, page: &Page, job: &mut LayoutJob) {
    if page.table_spans().next().is_none() {
        return;
    }
    let offsets: Vec<_> = job
        .text
        .char_indices()
        .map(|(i, _)| i)
        .chain([job.text.len()])
        .collect();
    let mut guides = std::collections::BTreeMap::new();
    let guide_color = ui.visuals().weak_text_color();
    for (span, columns) in page.table_spans() {
        let start = offsets[span.start];
        let end = offsets[span.end];
        // RTL content and wide tables retain normal wrapping. A pathological
        // number of format runs falls back as well, keeping layout bounded.
        let first = job
            .sections
            .partition_point(|s| s.byte_range.end.0 <= start);
        let after = job.sections.partition_point(|s| s.byte_range.start.0 < end);
        if after.saturating_sub(first) > 4096 {
            continue;
        }
        let text = &job.text[start..end];
        if columns > 32 || text.len() > 16384 || text.chars().any(logical::rtl_script) {
            continue;
        }
        let mut widths = vec![0f32; columns];
        let mut rows = Vec::new();
        let mut line_start = start;
        for (i, line) in text.lines().enumerate() {
            let guide = if i == 1 { '┼' } else { '│' };
            let stops: Vec<_> = line.match_indices(guide).map(|(at, _)| at).collect();
            if !line.starts_with(guide) || !line.ends_with(guide) || stops.len() != columns + 1 {
                rows.clear();
                break;
            }
            let mut row = vec![(line_start, 0.)];
            for (column, pair) in stops.windows(2).enumerate() {
                let from = line_start + pair[0];
                let to = line_start + pair[1];
                let mut cell = LayoutJob {
                    text: job.text[from..to].to_owned(),
                    keep_trailing_whitespace: true,
                    ..Default::default()
                };
                cell.wrap.max_width = f32::INFINITY;
                let first = job.sections.partition_point(|s| s.byte_range.end.0 <= from);
                for section in &job.sections[first..] {
                    if section.byte_range.start.0 >= to {
                        break;
                    }
                    let left = section.byte_range.start.0.max(from);
                    let right = section.byte_range.end.0.min(to);
                    if left < right {
                        cell.sections.push(LayoutSection {
                            byte_range: ByteIndex(left - from)..ByteIndex(right - from),
                            leading_space: if left == section.byte_range.start.0 {
                                section.leading_space
                            } else {
                                0.
                            },
                            format: section.format.clone(),
                        });
                    }
                }
                let width = ui.fonts_mut(|f| f.layout_job(cell).size().x);
                widths[column] = widths[column].max(width);
                row.push((line_start + pair[1], width));
            }
            rows.push(row);
            line_start += line.len() + 1;
        }
        if widths.iter().sum::<f32>() + 24. > job.wrap.max_width {
            continue;
        }
        for (i, row) in rows.into_iter().enumerate() {
            let last = row[columns].0;
            for (column, (at, width)) in row.into_iter().enumerate() {
                let pad = if column == 0 {
                    0.
                } else {
                    (widths[column - 1] - width).max(0.)
                };
                guides.insert(at, (pad, i == 1));
                if i != 1 || at == last {
                    guides.insert(at + '│'.len_utf8(), (0., false));
                }
            }
        }
    }
    if guides.is_empty() {
        return;
    }
    let original = std::mem::take(&mut job.sections);
    for section in original {
        let mut pos = section.byte_range.start.0;
        let end = section.byte_range.end.0;
        let mut part = section.clone();
        for (&at, &(space, divider)) in guides.range(pos..end) {
            if pos < at {
                part.byte_range.end.0 = at;
                job.sections.push(part);
            }
            part = section.clone();
            part.byte_range.start.0 = at;
            part.leading_space = space;
            if divider {
                part.format.color = egui::Color32::TRANSPARENT;
                part.format.underline = egui::Stroke::new(1., guide_color);
            } else if job.text[at..].starts_with('│') {
                part.format.color = guide_color;
            }
            pos = at;
        }
        if pos < end {
            job.sections.push(part);
        }
    }
}

// Leave IME, mixed event batches, modified Return and selections to TextEdit.
fn plain_return(ui: &egui::Ui, id: Id) -> bool {
    ui.memory(|m| m.has_focus(id)) && ui.input(|input| {
        let mut keys = input.events.iter().filter(|event| matches!(event,
            egui::Event::Key { pressed:true, .. } | egui::Event::Text(_) |
            egui::Event::Ime(_) | egui::Event::Paste(_) | egui::Event::Cut |
            egui::Event::PointerButton {pressed:true,..}));
        matches!(keys.next(), Some(egui::Event::Key { key: Key::Enter, modifiers, .. }) if modifiers.is_none())
            && keys.next().is_none()
    })
}

// consume_key ignores extra Shift and Alt. In the very first cell
// Shift+Tab must remain available to leave the table, never advance it.
fn consume_cell_tab(input: &mut egui::InputState, expected: Modifiers) -> bool {
    let Some(index) = input.events.iter().position(|event| {
        matches!(event,
            egui::Event::Key { key: Key::Tab, pressed: true, modifiers, .. }
                if modifiers.matches_exact(expected)
        )
    }) else {
        return false;
    };
    input.events.remove(index);
    true
}

fn history_key(ui: &egui::Ui, id: Id) -> Option<bool> {
    let redo = ui.memory(|m| m.has_focus(id))
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
    let undo = !redo
        && ui.memory(|m| m.has_focus(id))
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
    (undo || redo).then_some(redo)
}

// Navigation and focus changes are cursor checkpoints, not text edits.
fn step_history(
    history: &mut History,
    doc: &mut Document,
    range: CCursorRange,
    redo: bool,
) -> Option<CCursorRange> {
    let mut from = (range, doc.text().to_owned());
    while let Some((range, text)) = if redo {
        history.redo(&from)
    } else {
        history.undo(&from)
    } {
        if text != doc.text() {
            doc.edit(doc.revision(), |s| s.clone_from(text)).ok()?;
            return Some(*range);
        }
        from.0 = *range;
    }
    None
}

pub(super) fn source_history(ui: &egui::Ui, id: Id, doc: &mut Document) -> Option<[usize; 2]> {
    // Leave mixed input batches to TextEdit so it can preserve event order.
    if ui.input(|input| {
        input.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Text(_)
                    | egui::Event::Paste(_)
                    | egui::Event::Cut
                    | egui::Event::Ime(_)
                    | egui::Event::PointerButton { pressed: true, .. }
            )
        })
    }) {
        return None;
    }
    let redo = history_key(ui, id)?;
    let mut state = egui::TextEdit::load_state(ui.ctx(), id)?;
    let mut history = state.undoer();
    let range = step_history(&mut history, doc, state.cursor.char_range()?, redo)?;
    state.cursor.set_char_range(Some(range));
    state.set_undoer(history);
    state.store(ui.ctx(), id);
    Some(indices(range))
}

/// An inactive tab can still hold its last history in either presentation.
/// Checkpoint the raw text where that tab will next read it.
pub(super) fn checkpoint_group(
    ctx: &egui::Context,
    doc: &Document,
    range: [usize; 2],
    before: &str,
) {
    let id = Id::new(("document", doc.id(), doc.session()));
    let key = id.with("page-history");
    let snapshot = (cursor(range), before.to_owned());
    if let Some(mut history) = ctx.data_mut(|d| d.remove_temp::<History>(key)) {
        history.add_undo(&snapshot);
        ctx.data_mut(|d| d.insert_temp(key, history));
    } else {
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let mut history = state.undoer();
        history.add_undo(&snapshot);
        state.set_undoer(history);
        state.store(ctx, id);
    }
}

pub(super) fn source_mode(ui: &egui::Ui, id: Id, selection: [usize; 2]) {
    if let Some(history) = ui.data_mut(|d| d.remove_temp::<History>(id.with("page-history"))) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state.set_undoer(history);
        state.cursor.set_char_range(Some(cursor(selection)));
        state.store(ui.ctx(), id);
    }
}

pub(super) struct Output {
    pub field: egui::text_edit::TextEditOutput,
    pub page: Arc<Page>,
    pub selection: [usize; 2],
}

// TextEdit requests layout before returning its final cursor. Record the
// mutation offset so a repeated character at a style boundary is unambiguous.
struct PageBuffer<'a> {
    text: String,
    caret: &'a std::cell::Cell<usize>,
}

impl egui::TextBuffer for PageBuffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.text
    }

    fn insert_text(&mut self, text: &str, index: egui::text::CharIndex) -> usize {
        // The projected buffer uses one character per newline. Count the
        // actual inserted characters so a Windows paste keeps the caret.
        let count = if text.contains("\r\n") {
            self.text.insert_text(&text.replace("\r\n", "\n"), index)
        } else {
            self.text.insert_text(text, index)
        };
        self.caret.set(index.0 + count);
        count
    }

    fn delete_char_range(&mut self, range: std::ops::Range<egui::text::CharIndex>) {
        self.caret.set(range.start.0);
        self.text.delete_char_range(range);
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<PageBuffer<'static>>()
    }
}

struct FormattedEdit {
    source: String,
    page: Arc<Page>,
    caret: usize,
}

impl FormattedEdit {
    // TextEdit's cursor is in the temporary buffer. A new heading or link
    // can hide characters both before and after it. Anchor the unchanged
    // suffix in source coordinates, including CRs and existing delimiters.
    fn projected_selection(
        &self,
        previous: &Page,
        buffer: &str,
        selection: [usize; 2],
    ) -> [usize; 2] {
        if self.page.text == buffer {
            return selection;
        }
        let old_len = previous.text.chars().count();
        let new_len = buffer.chars().count();
        let suffix = new_len.saturating_sub(self.caret).min(old_len);
        let old_end = previous.source(old_len);
        let new_end = self.page.source(usize::MAX);
        let from_end = |at| new_end.saturating_sub(old_end - previous.source(at));
        let prefix = previous
            .text
            .chars()
            .zip(buffer.chars())
            .take(old_len - suffix)
            .take_while(|(a, b)| a == b)
            .count();
        selection.map(|at| {
            let at = at.min(new_len);
            let source = if at >= self.caret {
                from_end(old_len - suffix + (at - self.caret))
            } else if at < prefix {
                previous.source(at)
            } else {
                // A selection may move back into a paste in the same frame.
                let mut pos = from_end(old_len - suffix);
                let mut remaining = self.caret - at;
                for c in self.source.chars().rev().skip(new_end - pos) {
                    if remaining == 0 {
                        break;
                    }
                    pos -= 1;
                    if c != '\r' {
                        remaining -= 1;
                    }
                }
                pos
            };
            self.page.display(source)
        })
    }

    fn prepare(page: &Page, source: &str, edited: &str, caret: usize) -> Option<Self> {
        let (source, projected) = page.edited(source, edited, caret)?;
        let page = Arc::new(projected);
        Some(Self {
            source,
            page,
            caret,
        })
    }
}

impl Presentation {
    pub fn edit(
        &mut self,
        ui: &mut egui::Ui,
        id: Id,
        doc: &mut Document,
        area: egui::Vec2,
        selection: [usize; 2],
        restore: bool,
    ) -> Output {
        let revision = doc.revision();
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let key = id.with("page-history");
        let previous = ui.data_mut(|d| d.remove_temp::<History>(key));
        let entering = previous.is_none();
        let mut history = previous.unwrap_or_else(|| state.undoer());
        let mut raw = selection;
        let before = (cursor(raw), doc.text().to_owned());
        let time = ui.input(|i| i.time);
        let history_action = history_key(ui, id);
        if let Some(redo) = history_action {
            if let Some(range) = step_history(&mut history, doc, before.0, redo) {
                raw = indices(range);
            }
        } else {
            history.feed_state(time, &before);
        }
        let mut page = self.projection(doc);
        let mut visible = raw.map(|n| page.display(n));
        if let Some(action) = self.action.take() {
            self.suggestion = None;
            let emphasis = match action {
                Formatting::Text(style @ (Format::Bold | Format::Italic)) => Some(style),
                _ => None,
            };
            let is_block = matches!(action, Formatting::Block(_) | Formatting::Task);
            let task = matches!(
                action,
                Formatting::Task | Formatting::Block(BlockStyle::Checklist)
            );
            let is_insertion = matches!(action, Formatting::Insertion(..));
            let change = match action {
                Formatting::Insertion(anchor, next, adjusted) => anchor
                    .matches(id, doc.revision(), raw)
                    .then_some((next, adjusted)),
                Formatting::Text(kind) => {
                    page.format(doc.text(), visible, kind).map(|s| (s, visible))
                }
                Formatting::Task => page.toggle_task(doc.text(), visible),
                Formatting::Block(style) => page.toggle_block(doc.text(), visible, style),
            };
            if let Some((next, adjusted)) = change {
                visible = adjusted;
                history.add_undo(&before);
                let _ = doc.edit(doc.revision(), |s| *s = next);
                page = self.projection(doc);
                if is_insertion || task {
                    history.add_undo(&(cursor(page.selection(visible)), doc.text().to_owned()));
                }
                self.message = None;
            } else if let Some(style) = emphasis {
                self.message = None;
                self.suggestion = Some(recovery::Suggestion::new(
                    &page,
                    id,
                    doc,
                    style,
                    visible,
                    0..=usize::MAX,
                ));
                ui.ctx().request_repaint();
            } else {
                self.message = Some(if is_insertion {
                    "The draft or selection changed. Choose the passage again."
                } else if is_block {
                    "Choose plain lines or switch to Markdown for complex blocks"
                } else if visible[0] == visible[1] {
                    "Select words to format"
                } else {
                    "Try a shorter selection"
                });
            }
        }
        if !entering
            && !restore
            && history_action.is_none()
            && revision == doc.revision()
            && raw[0] == raw[1]
            && plain_return(ui, id)
        {
            if let Some((next, adjusted)) = page.block_return(doc.text(), visible[0])
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
            {
                history.add_undo(&before);
                let _ = doc.edit(revision, |s| *s = next);
                visible = adjusted;
                page = self.projection(doc);
                history.add_undo(&(cursor(page.selection(visible)), doc.text().to_owned()));
                self.message = None;
            } else if page.task_at(visible).is_some()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
            {
                self.message =
                    Some("Move to the end of the task or use Markdown to change its structure.");
            }
        }
        if entering || restore || revision != doc.revision() {
            state.cursor.set_char_range(Some(cursor(visible)));
        }
        // Only the raw history crosses modes. TextEdit's own projected
        // history must never replace Markdown or lose hidden delimiters.
        state.clear_undoer();
        state.store(ui.ctx(), id);
        let caret = std::cell::Cell::new(visible[1]);
        let mut text = PageBuffer {
            text: page.text.clone(),
            caret: &caret,
        };
        let inline = self
            .inline_image
            .as_ref()
            .filter(|image| image.version == doc.version());
        let image_extent = std::cell::Cell::new(egui::Vec2::ZERO);
        let mut prepared = None;
        let mut field = document_field(
            ui,
            id,
            &mut text,
            |ui, buffer, width| {
                let galley = if buffer.as_str() == page.text {
                    layout(ui, &page, width)
                } else {
                    prepared =
                        FormattedEdit::prepare(&page, doc.text(), buffer.as_str(), caret.get());
                    // Structural Markdown edits can alter the projected length.
                    // TextEdit still requires a galley matching its current buffer.
                    match &prepared {
                        Some(edit) if edit.page.text == buffer.as_str() => {
                            layout(ui, &edit.page, width)
                        }
                        _ => logical::plain(ui, buffer, width, true),
                    }
                };
                let galley = if buffer.as_str() == page.text {
                    if let Some(image) = inline {
                        let size = image_size(image, width);
                        image_extent.set(size);
                        reserve_image(galley, image.start, size.y)
                    } else {
                        image_extent.set(egui::Vec2::ZERO);
                        galley
                    }
                } else {
                    image_extent.set(egui::Vec2::ZERO);
                    galley
                };
                logical::Prepared::document(ui, id, galley)
            },
            |field| field.desired_width(area.x).min_size(area),
        );
        if let Some(image) = inline
            && text.text == page.text
            && image_extent.get().x > 0.
            && image_extent.get().y > 0.
        {
            let size = image_extent.get();
            let row = field.galley.pos_from_cursor(CCursor::new(image.start));
            let top = field.galley_pos + egui::vec2(0., row.top() - size.y - 8.);
            let rect = egui::Rect::from_min_size(top, size);
            ui.painter().with_clip_rect(ui.clip_rect()).image(
                image.texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
        if field.response.response.has_focus()
            && let Some(range) = field.cursor_range
        {
            visible = indices(range);
        }
        if text.text != page.text {
            // Multiple input events can move the caret after the last mutation.
            // An arrow key moves the selection, not the inserted text.
            let edit = prepared
                .filter(|edit| edit.caret == caret.get() && edit.page.text == text.text)
                .or_else(|| FormattedEdit::prepare(&page, doc.text(), &text.text, caret.get()));
            if let Some(edit) = edit {
                let remapped = edit.projected_selection(&page, &text.text, visible);
                if visible != remapped {
                    visible = remapped;
                    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    state.cursor.set_char_range(Some(cursor(visible)));
                    state.store(ui.ctx(), id);
                }
                let _ = doc.edit(doc.revision(), |s| *s = edit.source);
                page = edit.page;
                self.cache = Some((doc.revision(), page.clone()));
                self.message = None;
            } else {
                visible = raw.map(|n| page.display(n));
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(cursor(visible)));
                state.store(ui.ctx(), id);
                self.message =
                    Some("This edit would break formatting. Choose Markdown to edit the source.");
            }
            ui.ctx().request_repaint();
        }
        if doc.revision() != revision {
            field.response.response.mark_changed();
            if history_action.is_none() {
                history.feed_state(
                    time,
                    &(cursor(page.selection(visible)), doc.text().to_owned()),
                );
            }
        }
        ui.data_mut(|d| d.insert_temp(key, history));
        let selection = page.selection(visible);
        if field.response.response.has_focus() {
            if let Some(suggestion) = &self.suggestion
                && suggestion.matches(id, doc.revision(), visible)
            {
                suggestion.describe(ui.ctx(), id);
            } else {
                describe_cell(ui.ctx(), id, &page, selection);
            }
        }
        Output {
            field,
            selection,
            page,
        }
    }
}

// A focused entry's description is announced when it changes. Duplicating
// it in a live region makes Orca read each cell twice. Keep the filename
// and text offsets intact and never announce the cell body as context.
fn describe_cell(ctx: &egui::Context, id: Id, page: &Page, selection: [usize; 2]) {
    ctx.accesskit_node_builder(id, |editor| {
        let Some(cell) = page.cell(selection) else {
            return;
        };
        let mut location = format!("Row {}, column {}", cell.row, cell.column);
        if cell.row == 1 {
            location.push_str(", heading");
        } else if let Some(heading) = page.column_heading(selection) {
            location.push_str(", ");
            let mut chars = heading.chars();
            location.extend(chars.by_ref().take(80));
            if chars.next().is_some() {
                location.push('…');
            }
        }
        editor.set_description(location);
    });
}

impl Files {
    /// A reviewed change is an editor operation. Keep the exact source
    /// selection, the raw Markdown undo checkpoint and normal autosave policy.
    pub(crate) fn apply_review(
        &mut self,
        ctx: &egui::Context,
        expected: Revision,
        range: [usize; 2],
        before: &str,
        span: std::ops::Range<usize>,
        replacement: &str,
    ) -> Result<(Revision, [usize; 2]), &'static str> {
        const STALE: &str = "The draft or selection changed. Start a new review.";
        if self.atlas_selection() != Some(range) || self.review_excerpt() != Some(before) {
            return Err(STALE);
        }
        let start = range[0].min(range[1]);
        let doc = self
            .documents
            .get(self.selected.as_ref().ok_or(STALE)?)
            .ok_or(STALE)?;
        let page = if self.page.source {
            None
        } else {
            Some(self.page.projection(doc))
        };
        let (next, mut selection) = review_splice(
            doc.text(),
            page.as_deref(),
            start,
            before,
            span,
            replacement,
        )?;
        if range[0] > range[1] {
            selection.reverse();
        }
        let revision = self.commit_review(ctx, expected, next, selection)?;
        Ok((revision, selection))
    }

    /// Commit one already reviewed document revision as a single undo step.
    pub(super) fn commit_review(
        &mut self,
        ctx: &egui::Context,
        expected: Revision,
        next: String,
        selection: [usize; 2],
    ) -> Result<Revision, &'static str> {
        const STALE: &str = "The draft changed. Start a new review.";
        let range = self.atlas_selection().unwrap_or([0; 2]);
        let _lease = self
            .writes
            .clone()
            .try_read_owned()
            .map_err(|_| "Wait for the manuscript operation to finish.")?;
        let doc = self
            .documents
            .get_mut(self.selected.as_ref().ok_or(STALE)?)
            .ok_or(STALE)?;
        if doc.revision() != expected || doc.conflict() || self.access.is_none() {
            return Err(STALE);
        }
        let id = Id::new(("document", doc.id(), doc.session()));
        let checkpoint = (cursor(range), doc.text().to_owned());
        doc.edit(expected, |s| *s = next).map_err(|_| STALE)?;
        let revision = doc.revision();
        if self.page.source {
            let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
            let mut history = state.undoer();
            history.add_undo(&checkpoint);
            state.set_undoer(history);
            state.store(ctx, id);
        } else {
            ctx.data_mut(|data| {
                data.get_temp_mut_or_default::<History>(id.with("page-history"))
                    .add_undo(&checkpoint)
            });
        }
        if self.reading.autosave_enabled() {
            self.autosave.note_edit(doc.path(), revision);
        }
        self.restore_atlas_selection(selection);
        ctx.request_repaint();
        Ok(revision)
    }

    pub(crate) fn take_passage_review(&mut self) -> bool {
        std::mem::take(&mut self.page.review)
    }

    pub(crate) fn review_restriction(&self) -> Option<&'static str> {
        let doc = self.active()?;
        if self.page.source || !is_markdown(doc.path()) {
            return None;
        }
        let range = self.atlas_selection()?;
        let (revision, page) = self.page.cache.as_ref()?;
        (*revision == doc.revision() && range[0] != range[1] && !page.reviewable(range)).then_some(
            "This selection includes a file reference. Select just the prose for review.",
        )
    }

    /// Return exactly what the writer selected in the active presentation.
    /// Source offsets may span Markdown link destinations hidden on the page.
    pub(crate) fn review_excerpt(&self) -> Option<&str> {
        let doc = self.active()?;
        if !is_markdown(doc.path()) {
            return None;
        }
        if self.page.source {
            return self.selected_excerpt();
        }
        let (revision, page) = self.page.cache.as_ref()?;
        if *revision != doc.revision() {
            return None;
        }
        let range = self.atlas_selection()?;
        if !page.reviewable(range) {
            return None;
        }
        let [a, b] = range.map(|i| page.display(i));
        if a == b {
            return None;
        }
        let offset = |n| {
            page.text
                .char_indices()
                .nth(n)
                .map_or(page.text.len(), |(i, _)| i)
        };
        page.text.get(offset(a.min(b))..offset(a.max(b)))
    }
}

/// Edit only the affected visible word. Hidden markers and destinations are never
/// sent to the model or replaced by a proposal spanning multiple styled runs.
fn review_splice(
    raw: &str,
    page: Option<&Page>,
    start: usize,
    before: &str,
    span: std::ops::Range<usize>,
    replacement: &str,
) -> Result<(String, [usize; 2]), &'static str> {
    const UNSAFE: &str = "This change crosses Markdown formatting. Review it in source mode.";
    let old = before.get(span.clone()).ok_or(UNSAFE)?;
    let visible = page.map_or(raw, |p| &p.text);
    let first = page.map_or(start, |p| p.display(start));
    let byte = |s: &str, n| s.char_indices().nth(n).map_or(s.len(), |(i, _)| i);
    let base = byte(visible, first);
    if visible.get(base..base + before.len()) != Some(before) {
        return Err(UNSAFE);
    }
    let a = first + before[..span.start].chars().count();
    let b = a + old.chars().count();
    let end = first + before.chars().count() - (b - a) + replacement.chars().count();
    if end == first {
        return Err("Keep some text selected to allow further review.");
    }
    let [left, right] = page.map_or([a, b], |p| p.selection([a, b]));
    let region = byte(raw, left)..byte(raw, right);
    if raw.get(region.clone()) != Some(old) {
        return Err(UNSAFE);
    }
    let mut next = raw.to_owned();
    next.replace_range(region, replacement);
    let mut selection = [first, end];
    if page.is_some() {
        let mut expected = visible.to_owned();
        expected.replace_range(base + span.start..base + span.end, replacement);
        let parsed = Page::parse(&next).map_err(|_| UNSAFE)?;
        if parsed.text != expected {
            return Err(UNSAFE);
        }
        selection = parsed.selection(selection);
    }
    Ok((next, selection))
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn selection_tracks_new_markup_and_existing_hidden_suffix() {
        for (source, buffer, caret, selection, expected) in [
            ("one", "# one", 2, [2, 2], [0, 0]),
            ("one", "# one", 2, [3, 2], [1, 0]),
            ("one", "[海](url)one", 8, [8, 8], [1, 1]),
            ("**Ö**\r\none", "Ö\n## one", 5, [5, 5], [2, 2]),
            ("one", "[海](url)one", 8, [8, 1], [1, 0]),
            ("sea](url)", "[sea](url)", 1, [1, 1], [0, 0]),
        ] {
            let page = Page::parse(source).unwrap();
            let edit = FormattedEdit::prepare(&page, source, buffer, caret).unwrap();
            assert_eq!(
                edit.projected_selection(&page, buffer, selection),
                expected,
                "{buffer}"
            );
        }
    }
    #[test]
    fn inline_image_reserves_rows_without_changing_text_or_caret() {
        let raw = "Before\n![Café](art/map.png)\nAfter";
        let start = illustration::standalone(raw, [12, 12], "Café", "art/map.png").unwrap();
        assert!(
            illustration::standalone(
                "Before ![Café](art/map.png)",
                [12, 12],
                "Café",
                "art/map.png"
            )
            .is_none()
        );
        let page = Page::parse(raw).unwrap();
        let at = page.display(start);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let base = layout(ui, &page, 800.);
            let before = base.pos_from_cursor(CCursor::new(at));
            let shifted = reserve_image(base.clone(), at, 80.);
            let after = shifted.pos_from_cursor(CCursor::new(at));
            assert_eq!(shifted.job.text, base.job.text);
            assert!((after.top() - before.top() - 88.).abs() < 0.01);
            assert_eq!(after.height(), before.height());
            assert_eq!(
                shifted.cursor_from_pos(after.center().to_vec2()).index,
                CCursor::new(at).index
            );
            assert!((shifted.rect.height() - base.rect.height() - 88.).abs() < 0.01);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn styled_table_guides_follow_actual_galley_runs() {
        let raw = "| Name | Detail |\n| --- | --- |\n| **Étoile** | [Harbour](private.md) |\n| *sea* | 波 |\n";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.table_spans().count(), 1);
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        fonts.families.insert(
            egui::FontFamily::Name("SansBold".into()),
            vec!["Hack".into()],
        );
        ctx.set_fonts(fonts);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley = layout(ui, &page, 800.);
            let rows: Vec<Vec<f32>> = galley
                .rows
                .iter()
                .filter_map(|row| {
                    let guides: Vec<_> = row
                        .glyphs
                        .iter()
                        .filter(|g| g.chr == '│' || g.chr == '┼')
                        .map(|g| row.pos.x + g.pos.x)
                        .collect();
                    (guides.len() == 3).then_some(guides)
                })
                .collect();
            assert_eq!(rows.len(), 4, "{:?}", page.text);
            for row in &rows[1..] {
                for (a, b) in rows[0].iter().zip(row) {
                    assert!((a - b).abs() <= 1., "misaligned guides: {rows:?}");
                }
            }
            assert_eq!(galley.job.text, page.text);
            assert!(!galley.job.text.contains("private.md"));
            assert!(galley.job.sections.iter().any(|s| s.format.italics));
            assert!(
                galley
                    .job
                    .sections
                    .iter()
                    .any(|s| s.format.font_id.family == egui::FontFamily::Name("SansBold".into()))
            );
            assert!(
                galley
                    .job
                    .sections
                    .iter()
                    .any(|s| s.format.color == ui.visuals().hyperlink_color)
            );
            let narrow = layout(ui, &page, 60.);
            assert_eq!(narrow.job.text, page.text);
            assert!(narrow.rows.len() > galley.rows.len());
        });
        output.textures_delta.clear();
    }

    #[test]
    fn first_cell_does_not_redirect_reverse_focus_or_window_shortcuts() {
        let mut input = egui::InputState::default();
        for modifiers in [Modifiers::SHIFT, Modifiers::ALT, Modifiers::COMMAND] {
            input.events.push(egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
        }
        assert!(!consume_cell_tab(&mut input, Modifiers::NONE));
        assert!(consume_cell_tab(&mut input, Modifiers::SHIFT));
        assert_eq!(input.events.len(), 2);
    }

    #[test]
    fn picture_picker_rejects_a_revised_draft_or_moved_caret() {
        let dir = tempfile::tempdir().unwrap();
        let engine = qt_core::Engine::builder(
            qt_core::config::AgentHome::new(dir.path().join("home")),
            dir.path(),
        )
        .startup_migrations(false)
        .build()
        .unwrap();
        let access = EditorFiles::open(dir.path()).unwrap();
        let mut docs = Documents::new(dir.path());
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: "Wind".into(),
        });
        let ctx = egui::Context::default();
        let id = Id::new(("document", doc.id(), doc.session()));
        let picker = illustration::Picker::open(&ctx, doc, id, [1; 2], &engine, &access);
        assert!(picker.matches(id, doc, [1; 2], &access));
        assert!(!picker.matches(id, doc, [2; 2], &access));
        doc.edit(doc.revision(), |text| *text = "Rain".into())
            .unwrap();
        assert!(!picker.matches(id, doc, [1; 2], &access));
    }

    #[test]
    fn compose_last_cell_tab_and_text_have_independent_history() {
        let dir = tempfile::tempdir().unwrap();
        let engine = qt_core::Engine::builder(
            qt_core::config::AgentHome::new(dir.path().join("home")),
            dir.path(),
        )
        .startup_migrations(false)
        .build()
        .unwrap();
        let raw = "海[^1]\r\n\r\n| Name | Path |\r\n| --- | --- |\r\n| Pier | Calm |\r\n\r\nTail café.\r\n\r\n[^1]: Tide.\r\n";
        let added = raw.replace("Calm |", "Calm |\r\n|  |  |");
        let written = added.replace("|  |  |", "| 波 |  |");
        let mut docs = Documents::new(dir.path());
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: raw.into(),
        });
        let ctx = egui::Context::default();
        let id = Id::new(("document", doc.id(), doc.session()));
        let mut page = Presentation::default();
        let mut selection = [raw.split("Calm").next().unwrap().chars().count(); 2];
        let mut first = true;
        let mut frame = |events, expected: &str| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                if std::mem::take(&mut first) {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                let restore = page.toolbar(ui, doc, &mut selection, &engine, None);
                selection = page
                    .edit(ui, id, doc, egui::vec2(640., 360.), selection, restore)
                    .selection;
            });
            output.textures_delta.clear();
            assert_eq!(doc.text(), expected);
            selection
        };
        let key = |key, modifiers| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        frame(vec![], raw);
        let target = added.split("|  |").next().unwrap().chars().count() + 2;
        assert_eq!(frame(key(Key::Tab, Modifiers::NONE), &added), [target; 2]);
        assert_eq!(
            frame(vec![egui::Event::Text("波".into())], &written),
            [target + 1; 2]
        );
        assert_eq!(frame(key(Key::Z, Modifiers::COMMAND), &added), [target; 2]);
        frame(key(Key::Z, Modifiers::COMMAND), raw);
        assert_eq!(frame(key(Key::Y, Modifiers::COMMAND), &added), [target; 2]);
        assert_eq!(
            frame(key(Key::Y, Modifiers::COMMAND), &written),
            [target + 1; 2]
        );
    }

    #[test]
    fn moving_after_an_edit_does_not_move_it_out_of_emphasis() {
        let ctx = egui::Context::default();
        let mut docs = Documents::new(std::path::Path::new("test"));
        let doc = docs.open(EditorFile {
            path: "prose.md".into(),
            contents: "**aa**a".into(),
        });
        let mut presentation = Presentation::default();
        let id = Id::new("formatted boundary");
        let mut frame = |events| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.memory_mut(|memory| memory.request_focus(id));
                presentation.edit(ui, id, doc, egui::vec2(320., 120.), [3, 3], true);
            });
            output.textures_delta.clear();
        };
        frame(vec![]);
        frame(vec![
            egui::Event::Text("a".into()),
            egui::Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ]);
        assert_eq!(doc.text(), "**aaa**a");
    }

    #[test]
    fn formatted_paste_and_ime_commit_keep_whitespace_at_emphasis_edge() {
        use egui::{Event, ImeEvent};

        for (phrase, pasted, typed, caret) in [
            (
                " 海 ",
                "In  **海 mist** now\r\n",
                "In  **海 Xmist** now\r\n",
                6,
            ),
            (
                "海\n\n霧",
                "In **海**\r\n\r\n**霧mist** now\r\n",
                "In **海**\r\n\r\n**霧Xmist** now\r\n",
                7,
            ),
            (
                "海\r\n\r\n霧",
                "In **海**\r\n\r\n**霧mist** now\r\n",
                "In **海**\r\n\r\n**霧Xmist** now\r\n",
                7,
            ),
        ] {
            for ime in [false, true] {
                let ctx = egui::Context::default();
                let mut docs = Documents::new(std::path::Path::new("test"));
                let original = "In **mist** now\r\n";
                let doc = docs.open(EditorFile {
                    path: "prose.md".into(),
                    contents: original.into(),
                });
                let mut presentation = Presentation::default();
                let id = Id::new("formatted paste and ime");
                let mut selection = [5; 2];
                let mut entering = true;
                let mut frame = |events, expected: &str| {
                    let input = egui::RawInput {
                        events,
                        ..Default::default()
                    };
                    ctx.run_ui(input, |ui| {
                        if entering {
                            ui.memory_mut(|memory| memory.request_focus(id));
                        }
                        selection = presentation
                            .edit(ui, id, doc, egui::vec2(420., 140.), selection, entering)
                            .selection;
                        entering = false;
                    })
                    .drop_without_applying_deltas();
                    assert_eq!(doc.text(), expected, "IME = {ime}");
                    selection.map(|at| Page::parse(expected).unwrap().display(at))
                };
                frame(vec![], original);
                let event = if ime {
                    frame(
                        vec![Event::Ime(ImeEvent::Preedit {
                            text: " hai ".into(),
                            active_range_chars: None,
                        })],
                        original,
                    );
                    Event::Ime(ImeEvent::Commit(phrase.into()))
                } else {
                    Event::Paste(phrase.into())
                };
                assert_eq!(frame(vec![event], pasted), [caret; 2]);
                assert_eq!(frame(vec![Event::Text("X".into())], typed), [caret + 1; 2]);
            }
        }
    }

    #[test]
    fn rewrite_preserves_hidden_destinations_and_declines_cross_marker_changes() {
        let raw = "É **Sky** [walks](private.md) home.";
        let page = Page::parse(raw).unwrap();
        let before = "Sky walks home.";
        let (text, selection) =
            review_splice(raw, Some(&page), page.source(2), before, 4..9, "ran").unwrap();
        assert_eq!(text, "É **Sky** [ran](private.md) home.");
        let updated = Page::parse(&text).unwrap();
        assert_eq!(selection.map(|s| updated.display(s)), [2, 15]);
        assert!(review_splice(raw, Some(&page), page.source(2), before, 0..9, "Nobody").is_err());
    }
}
