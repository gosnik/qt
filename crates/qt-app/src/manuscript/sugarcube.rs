//! One story session per project, shared by both entry points. Only explicit export
//! writes a new file. Package authorization is checked on the worker.
mod chooser;
#[cfg(all(test, windows))]
mod forced_exit;
mod map;
mod parts;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod player;
mod proposal;
mod recovery;
mod renames;
mod state;
mod tools;
use super::{ActionKind, Files, UiBinding, authorize, publishing::project_path};
use anyhow::{Result, ensure};
use qt_novel::{
    TwineArchive, TwineFormat, TwineReimport, TwineResolution, TwineSource,
    sugarcube::{Issue, Page, Story},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use qt_novel::TwineDraft as Draft;

struct Preview {
    story: Arc<Story>,
    page: Page,
    routes: Vec<(qt_novel::sugarcube::Route, bool)>,
    save: String,
}

struct Comparison {
    plan: Arc<TwineReimport>,
    path: PathBuf,
    decisions: BTreeMap<String, TwineResolution>,
}
enum Reply {
    Proposed(proposal::Proposal),
    Session(Box<recovery::Session>),
    Closed,
    State(state::Editor),
    StateEdited(Draft),
    Archive(Arc<TwineArchive>),
    Inspected(chooser::Inspection),
    Reviewed(qt_novel::SugarCubeTheme),
    ReviewedHarlowe(Arc<qt_novel::HarloweReview>),
    Checked(Vec<Issue>),
    TestMatch(Arc<Issue>),
    Arranged(Box<(Draft, map::Map)>),
    ReviewRename(Box<(Draft, map::Map)>),
    Mapped(map::Map),
    Matching(renames::Matches),
    Compared(Comparison),
    Applied(Draft),
    Loaded(Draft),
    Playing(Preview),
    Exported(String, Option<Arc<TwineSource>>),
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) visible: bool,
    focus_source: bool,
    focus_map: bool,
    carets: BTreeMap<String, egui::text::CCursorRange>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    playing_from: Option<String>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    player: Option<player::Player>,
    input: String,
    chooser: chooser::Chooser,
    archive: Option<Arc<TwineArchive>>,
    picker: Option<parts::Picker>,
    output: String,
    html_output: String,
    theme: Option<ThemeReview>,
    harlowe_review: Option<Arc<qt_novel::HarloweReview>>,
    draft: Option<Draft>,
    session: Option<Box<recovery::Session>>,
    use_export: bool,
    no_recovery: bool,
    returned: String,
    issues: Option<Vec<Issue>>,
    runtime_jump: Option<Arc<Issue>>,
    test_match: Option<Arc<Issue>>,
    proposal: Option<proposal::Proposal>,
    preview: Option<Preview>,
    checkpoint: Option<String>,
    test_checkpoint: Option<String>,
    pending: Option<async_channel::Receiver<Result<Reply>>>,
    message: String,
    discard: bool,
    incoming: String,
    matching: Option<renames::Matches>,
    comparison: Option<Comparison>,
    map: Option<map::Map>,
    tools: tools::Tools,
    rename_review: Option<Box<(Draft, map::Map)>>,
    state: Option<state::Editor>,
}

struct ThemeReview {
    theme: qt_novel::SugarCubeTheme,
    textures: Vec<egui::TextureHandle>,
}

impl ThemeReview {
    fn new(ui: &egui::Ui, theme: qt_novel::SugarCubeTheme) -> Self {
        let textures = theme
            .previews()
            .iter()
            .map(|(_, image)| {
                let pixels = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                );
                ui.ctx()
                    .load_texture("Story background", pixels, egui::TextureOptions::LINEAR)
            })
            .collect();
        Self { theme, textures }
    }
    fn show(&self, ui: &mut egui::Ui) {
        for ((name, _), texture) in self.theme.previews().iter().zip(&self.textures) {
            ui.add(egui::Label::new(name).wrap());
            ui.image(texture);
        }
    }
}

enum Move {
    Choose(usize),
    Back,
    Start,
    Resume,
}

fn play(story: Arc<Story>, save: Option<String>, action: Move) -> Result<Reply> {
    let mut player = match save {
        Some(s) => story.resume(&s)?,
        None => story.player(),
    };
    match action {
        Move::Choose(i) => player.choose(i)?,
        Move::Back => ensure!(player.back(), "Already at the start"),
        _ => {}
    }
    let page = player.page();
    let save = player.save();
    let routes = player.inspect_routes();
    Ok(Reply::Playing(Preview {
        story,
        page,
        save,
        routes,
    }))
}

fn path(root: &Path, value: &str) -> Result<PathBuf> {
    let target = project_path(root, value)?;
    ensure!(
        !target
            .strip_prefix(root)?
            .components()
            .any(|p| p.as_os_str().to_string_lossy().starts_with('.')),
        "Choose a visible project file."
    );
    Ok(target)
}

fn loaded(source: TwineSource, path: PathBuf) -> Result<Reply> {
    ensure!(
        !source.passages().is_empty(),
        "This story contains no passages."
    );
    let source = Arc::new(source);
    ensure!(
        source.passages().len() <= 512
            && source.passages().iter().all(|p| p.within_preview_limit()),
        "Story exceeds the preview limits"
    );
    let start = source.metadata()["start"].as_str().unwrap_or("Start");
    let selected = source
        .passages()
        .iter()
        .position(|p| p.name == start)
        .unwrap_or(0);
    Ok(Reply::Loaded(Draft {
        exported: None,
        source,
        path,
        edits: BTreeMap::new(),
        selected,
    }))
}

impl Panel {
    pub(super) fn location(&self) -> String {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let (Some(player), Some(draft)) = (&self.player, &self.draft) {
            return player.location(draft);
        }
        self.draft
            .as_ref()
            .and_then(|draft| {
                draft
                    .source
                    .passages()
                    .get(draft.selected)
                    .map(|p| format!("{} / {}", draft.source.title(), p.name))
            })
            .unwrap_or_else(|| "Twine".to_owned())
    }
    pub(super) fn title(&self) -> String {
        self.draft.as_ref().map_or_else(
            || "Twine".to_owned(),
            |draft| {
                format!(
                    "{}{}",
                    draft.source.title(),
                    if draft.edits.is_empty() && draft.source.structural_edits() == 0 {
                        ""
                    } else {
                        " •"
                    }
                )
            },
        )
    }

    pub(super) fn shutdown(&mut self) {
        if let Some(session) = &mut self.session {
            session.finish();
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(player) = self.player.take() {
            player.shutdown();
        }
    }
    pub(super) fn hide(&mut self) {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            self.player = None;
        }
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &Files,
        conversation: &qt_core::Conversation,
    ) {
        let previous_selection = self.selection();
        let previous = self.draft.as_ref().map(|draft| draft.selected);
        let mut changed_draft = false;
        ui.scope(|ui| {
            self.visible=true;
            if engine.is_ssh_project() {
                ui.weak("Open a local project to work with Twine.");
                return;
            }
            if let Some(rx) = &self.pending {
                match rx.try_recv() {
                    Ok(Ok(Reply::Session(session))) => self.session=Some(session),
                    Ok(Ok(Reply::Closed)) => {
                        *self=Self::default();
                        return;
                    }
                    Ok(Ok(Reply::State(editor))) => self.state = Some(editor),
                    Ok(Ok(Reply::Proposed(proposal)))=>self.proposal=Some(proposal),
                    Ok(Ok(Reply::StateEdited(draft))) => {
                        self.proposal=None;
                        changed_draft=true;
                        self.draft = Some(draft);
                        self.state = None;
                        self.test_match=None; self.harlowe_review=None; self.theme = None;
                        self.issues = None;
                        self.tools = Default::default();
                        self.map = None;
                        self.checkpoint = None;
                        self.test_checkpoint = None;
                        self.message = "Updated passage source in draft".into();
                    }
                    Ok(Ok(Reply::TestMatch(issue)))=>self.runtime_jump=Some(issue),
                    Ok(Ok(Reply::Checked(issues))) => self.issues = Some(issues),
                    Ok(Ok(Reply::ReviewedHarlowe(review)))=>self.harlowe_review=Some(review),
                    Ok(Ok(Reply::Reviewed(theme))) => self.theme = Some(ThemeReview::new(ui, theme)),
                    Ok(Ok(Reply::ReviewRename(result))) => self.rename_review=Some(result),
                    Ok(Ok(Reply::Arranged(result))) => {
                        self.test_match=None; self.harlowe_review=None; self.theme = None;
                        let (draft, map) = *result;
                        self.map = Some(map);
                        self.issues = None;
                        changed_draft=true;
                        self.draft = Some(draft);
                        self.tools = Default::default();
                        self.checkpoint = None;
                        self.test_checkpoint = None;
                        self.preview = None;
                    }
                    Ok(Ok(Reply::Mapped(map))) => {self.map=Some(map);self.focus_map=true;},
                    Ok(Ok(Reply::Matching(matches))) => self.matching = Some(matches),
                    Ok(Ok(Reply::Compared(review))) => {
                        self.matching = None;
                        self.comparison = Some(review);
                    }
                    Ok(Ok(Reply::Applied(draft))) => {
                        self.test_match=None; self.harlowe_review=None; self.theme = None;
                        self.comparison = None;
                        self.map = None;
                        self.tools = Default::default();
                        self.input = draft.path.strip_prefix(engine.cwd()).unwrap_or(&draft.path).display().to_string();
                        self.incoming = self.input.clone();
                        self.use_export=false;
                        self.returned.clear();
                        let label = if draft.source.parts().is_empty() {
                            self.input.clone()
                        } else {
                            format!("{} files", draft.source.parts().len())
                        };
                        self.message = match draft.edits.len() {
                            0 => format!("Reimported {label}"),
                            1 => format!("Reimported {label} · 1 local edit kept"),
                            count => format!("Reimported {label} · {count} local edits kept"),
                        };
                        self.issues = None;
                        changed_draft=true;
                        self.draft = Some(draft);
                        self.preview = None;
                        self.checkpoint = None;
                        self.test_checkpoint = None;
                    }
                    Ok(Ok(Reply::Archive(index))) => self.archive = Some(index),
                    Ok(Ok(Reply::Inspected(inspection))) => {
                        if self.input.trim() == inspection.input {
                            self.chooser.inspection = Some(inspection);
                        }
                    }
                    Ok(Ok(Reply::Loaded(draft))) => {
                        self.chooser.inspection = None;
                        self.carets.clear();
                        self.focus_source=true;
                        self.discard=false;
                        if let Some((_, _, Some([anchor, head]))) = self.session.as_mut().and_then(|session| session.offer.take()) {
                            use egui::text::{CCursor, CCursorRange};
                            let id = draft.source.passages()[draft.selected].id.clone();
                            self.carets.insert(id, CCursorRange::two(CCursor::new(anchor), CCursor::new(head)));
                        }
                        self.input=draft.path.strip_prefix(engine.cwd()).unwrap_or(&draft.path).display().to_string();
                        self.picker = None;
                        self.archive = None;
                        self.incoming = self.input.clone();
                        self.issues = None;
                        changed_draft=true;
                        self.draft = Some(draft);
                        self.output = "edited.twee".into();
                        self.html_output = "story.html".into();
                        self.checkpoint = None;
                        self.test_checkpoint = None;
                        self.preview = None;
                    }
                    Ok(Ok(Reply::Playing(preview))) => self.preview = Some(preview),
                    Ok(Ok(Reply::Exported(name,exported))) => {
                        if let (Some(draft),Some(base))=(&mut self.draft,exported) {
                            draft.exported=Some(base);
                            self.returned=name.clone();
                            changed_draft=true;
                        }
                        self.message=format!("Exported {name}");
                    }
                    Ok(Err(e)) => self.message = format!("{e:#}"),
                    Err(async_channel::TryRecvError::Empty) => {
                        ui.spinner();
                        return;
                    }
                    Err(_) => self.message = "Preview worker stopped".into(),
                }
                self.pending = None;
            }
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            if self.recovery_prompt(ui,engine,binding,files) {return;}
            let Some(draft) = &mut self.draft else {
                if let Some(picker) = &mut self.picker {
                    match picker.ui(ui, files) {
                        Some(parts::Action::Open(names)) => {
                            self.input = names[0].clone();
                            self.job(engine, binding, files, move |root| parts::open(root, names));
                        }
                        Some(parts::Action::Cancel) => {
                            self.picker = None;
                            self.message.clear();
                        }
                        None => {}
                    }
                    return;
                }
                if let Some(archive) = self.archive.clone() {
                    ui.strong("Choose a story");
                    ui.label(&self.input);
                    if ui.button("Cancel").clicked() {
                        self.archive = None;
                        self.message.clear();
                        return;
                    }
                    egui::ScrollArea::vertical().id_salt("archive-stories").max_height(350.).show(ui, |ui| {
                        ui.set_max_width((ui.available_width() - 12.).max(1.));
                        for story in archive.entries() {
                            ui.separator();
                            ui.strong(&story.title);
                            ui.label(&story.format);
                            ui.add(egui::Label::new(egui::RichText::new(&story.ifid).small()).wrap());
                            if ui.button("Open this story").clicked() {
                                let input = self.input.clone();
                                let ifid = story.ifid.clone();
                                let index = archive.clone();
                                self.job(engine, binding, files, move |root| {
                                    let path = path(root, &input)?;
                                    loaded(index.select(&path, &ifid)?, path)
                                });
                            }
                        }
                    });
                    return;
                }
                self.story_chooser(ui, engine, binding, files);
                return;
            };
            if draft.source.passages().get(draft.selected).is_none(){
                ui.label("This draft has no selected passage.");
                if ui.button("Close draft").clicked(){self.clear_snapshot(engine,binding);}
                return;
            }
            if let Some(editor) = &mut self.state {
                match editor.ui(ui,draft) {
                    Some(state::Action::Apply) => {
                        let work = editor.apply(draft.clone());
                        self.job(engine,binding,files,work);
                    }
                    Some(state::Action::Cancel) => {
                        self.state = None;
                        self.message.clear();
                    }
                    None => {}
                }
                return;
            }
            if let Some(matches) = &mut self.matching {
                match matches.ui(ui, draft) {
                    Some(renames::Action::Cancel) => {
                        self.matching = None;
                        self.message.clear();
                    }
                    Some(renames::Action::Compare) => {
                        let work = matches.compare();
                        self.job(engine, binding, files, work);
                    }
                    None => {}
                }
                return;
            }
            if let Some(review) = &mut self.comparison {
                ui.strong("Review incoming story");
                if self.use_export { ui.weak("Original · last exported Twee"); }
                if review.plan.incoming().parts().is_empty() {
                    ui.label(if self.use_export {&self.returned} else {&self.incoming});
                } else {
                    parts::list(ui, engine.cwd(), review.plan.incoming());
                }
                ui.weak("Use the incoming story layout and metadata. Files stay unchanged.");
                egui::ScrollArea::vertical()
                    .id_salt("incoming-changes")
                    .max_height(110.)
                    .show(ui, |ui| {
                        for change in review.plan.changes() {
                            ui.label(change);
                        }
                        if review.plan.changes().is_empty() {
                            ui.weak("No passage changes.");
                        }
                    });
                for name in review.plan.conflicts() {
                    let Some((base, local)) = review.plan.conflict_bodies(name)
                    else {
                        continue;
                    };
                    let Some(other) = review
                        .plan
                        .incoming()
                        .passages()
                        .iter()
                        .find(|p| &p.name == name)
                    else {
                        continue;
                    };
                    ui.push_id(name, |ui| {
                        ui.separator();
                        ui.strong(format!("{name} · both changed"));
                        ui.collapsing("Original", |ui| {
                            ui.monospace(base);
                        });
                        let body = |ui: &mut egui::Ui, label: &str, text: &str, height: f32| {
                            ui.weak(label);
                            egui::ScrollArea::vertical()
                                .id_salt(label)
                                .max_height(height)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(text).monospace())
                                            .wrap(),
                                    );
                                });
                        };
                        if ui.available_width() < 480. {
                            body(ui, "Draft", local, 82.);
                            body(ui, "Incoming", &other.body, 82.);
                        } else {
                            ui.columns(2, |cols| {
                                body(&mut cols[0], "Draft", local, 145.);
                                body(&mut cols[1], "Incoming", &other.body, 145.);
                            });
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (label, choice) in [
                                ("Keep draft", TwineResolution::Local),
                                ("Use incoming", TwineResolution::Incoming),
                            ] {
                                if ui
                                    .selectable_label(
                                        review.decisions.get(name) == Some(&choice),
                                        label,
                                    )
                                    .clicked()
                                {
                                    review.decisions.insert(name.clone(), choice);
                                }
                            }
                            if ui.button("Edit merge").clicked()
                                && !matches!(
                                    review.decisions.get(name),
                                    Some(TwineResolution::Edited(_))
                                )
                            {
                                review
                                    .decisions
                                    .insert(name.clone(), TwineResolution::Edited(local.to_owned()));
                            }
                        });
                        if let Some(TwineResolution::Edited(text)) = review.decisions.get_mut(name)
                        {
                            ui.add(
                                egui::TextEdit::multiline(text)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .char_limit(other.body_limit()),
                            );
                        }
                    });
                }
                let ready = review.decisions.len() == review.plan.conflicts().len();
                let mut apply = false;
                let mut cancel = false;
                ui.horizontal_wrapped(|ui| {
                    apply = ui
                        .add_enabled(ready, egui::Button::new("Apply to draft"))
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if apply {
                    let index = draft.selected;
                    let id = draft.source.passages()[index].id.clone();
                    let plan = review.plan.clone();
                    let decisions = review.decisions.clone();
                    let path = review.path.clone();
                    self.job(engine, binding, files, move |_| {
                        let edits = plan.resolve(&path, &decisions)?;
                        let source = plan.source();
                        ensure!(!source.passages().is_empty(),"This story contains no passages.");
                        let selected = source
                            .passages()
                            .iter()
                            .position(|p| p.id == id)
                            .unwrap_or(0);
                        Ok(Reply::Applied(Draft {
                            exported:None,
                            source,
                            path,
                            edits,
                            selected,
                        }))
                    });
                } else if cancel {
                    self.comparison = None;
                    self.message.clear();
                }
                return;
            }
            let mut close = false;
            ui.horizontal_wrapped(|ui| {
                ui.heading(draft.source.title());
                #[cfg(any(windows, target_os="linux", target_os="macos"))]
                let playing = self.player.is_some();
                #[cfg(not(any(windows, target_os="linux", target_os="macos")))]
                let playing = false;
                ui.weak(if playing { " · Editing" } else { " / " });
                ui.strong(&draft.source.passages()[draft.selected].name);
                if ui.small_button("Close").clicked() {
                    if draft.edits.is_empty() && draft.source.structural_edits() == 0 {
                        close = true;
                    } else {
                        self.discard = true;
                    }
                }
            });
            let harlowe=draft.source.format()==TwineFormat::Harlowe339;
            let sugar=draft.source.format()==TwineFormat::SugarCube2373;
            ui.weak(draft.source.format_label());
            if harlowe{
                ui.weak("Native source · Review scripts and assets before Play, Test or publication.");
                ui.collapsing("Harlowe support", |ui|{
                    ui.label("Edit all macros in source. The map follows literal targets. Inspect computed links, storylets, variables and hooks in source and Test.");
                    ui.label("Play and Test require sandboxed Chrome on Windows or Chrome/Chromium on Linux or macOS. Slots and route reviews are private to one player.");
                    ui.label("HTML embeds reviewed local PNG and PCM WAV files as data URLs. Each passage must fit 64 KiB after embedding. Check other and dynamic resources in a browser.");
                });
            }else if !sugar{
                ui.label("Inspection only. Choose Harlowe 3.3.9 or SugarCube 2.37.3 in Twine to enable authoring.");
            }
            if self.discard {
                ui.horizontal_wrapped(|ui| {
                    close = ui.button("Discard local edits").clicked();
                    if ui.button("Keep editing").clicked() {
                        self.discard = false;
                    }
                });
            }
            if close {
                self.rename_review=None;
                self.clear_snapshot(engine,binding);
                return;
            }
            #[cfg(any(windows, target_os="linux", target_os="macos"))]
            if changed_draft {self.player=None;}
            #[cfg(any(windows, target_os="linux", target_os="macos"))]
            if let Some(player)=&mut self.player{
                if let Some(start)=&self.playing_from{ui.strong(start);}
                match player.ui(ui){
                    Ok(true)=>{},
                    Ok(false)=>{
                        self.map=None;
                        self.focus_source=true;
                        if let Some(issue)=player.jump.take(){
                            if let Some(index)=draft.source.passages().iter().position(|p|Some(p.name.as_str())==issue.passage.as_deref()){
                                let issue=Arc::new(issue);
                                if issue.span.is_some(){self.test_match=Some(issue.clone());}
                                self.runtime_jump=Some(issue);
                                draft.selected=index;
                                self.map=None;
                            }else{self.message="No matching source passage in this draft.".into();}
                        }
                        self.player=None;
                    },
                    Err(e)=>{self.player=None;self.message=format!("Player stopped · {e:#}");}
                }
                return;
            }
            if let Some(preview) = &self.preview {
                if draft.source.needs_sugarcube_review(&draft.edits) {
                    ui.weak("Text preview skips images and styling. Review the theme for Play.");
                }
                let checkpoint = if let Some(entry) = preview.story.test_entry() {
                    ui.strong(format!("Test from {entry} · disposable"));
                    &mut self.test_checkpoint
                } else {
                    &mut self.checkpoint
                };
                let mut action = None;
                let mut edit = false;
                ui.horizontal_wrapped(|ui| {
                    edit = ui.button("Edit source").clicked();
                    if ui.button("Back").clicked() {
                        action = Some(Move::Back);
                    }
                    if ui.button("Restart").clicked() {
                        action = Some(Move::Start);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Save position").clicked() {
                        *checkpoint = Some(preview.save.clone());
                        self.message = "Position saved for this preview".into();
                    }
                    if ui
                        .add_enabled(checkpoint.is_some(), egui::Button::new("Resume"))
                        .clicked()
                    {
                        action = Some(Move::Resume);
                    }
                });
                ui.separator();
                ui.strong(&preview.page.passage);
                ui.weak(
                    preview
                        .page
                        .variables
                        .iter()
                        .map(|(k, v)| format!("${k} = {v}"))
                        .collect::<Vec<_>>()
                        .join("  ·  "),
                );
                ui.label(&preview.page.prose);
                for (i, label) in preview.page.choices.iter().enumerate() {
                    if ui.button(label).clicked() {
                        action = Some(Move::Choose(i));
                    }
                }
                if preview.page.choices.is_empty() {
                    ui.weak("End of route");
                }
                if !preview.routes.is_empty() {
                    ui.collapsing("Inspect choices", |ui| {
                        for (route, available) in &preview.routes {
                            ui.separator();
                            let status = if *available { "Available" } else { "Hidden" };
                            ui.label(format!("{status} · {} → {}", route.label, route.target));
                            for guard in &route.conditions {
                                ui.weak(format!("If {guard}"));
                            }
                            if !route.effects.is_empty() {
                                ui.weak(format!("On click · {}", route.effects.join(", ")));
                            }
                        }
                    });
                }
                if edit {
                    self.test_checkpoint = None;
                    self.preview = None;
                    self.message.clear();
                } else if let Some(action) = action {
                    let story = preview.story.clone();
                    let save = match action {
                        Move::Resume => checkpoint.clone(),
                        Move::Start => None,
                        _ => Some(preview.save.clone()),
                    };
                    self.job(engine, binding, files, move |_| play(story, save, action));
                }
                return;
            }
            if let Some(proposal)=&mut self.proposal{
                let Some(decision)=proposal.ui(ui,conversation) else {return;};
                let draft=draft.clone();
                match decision{
                    proposal::Decision::Cancel=>{self.proposal=None;self.message.clear();}
                    proposal::Decision::Send(model)=>self.send_proposal(engine,binding,files,conversation,model,draft),
                    proposal::Decision::Apply=>{
                        let proposal=proposal.clone();
                        self.job(engine,binding,files,move |_|proposal.apply(draft));
                    }
                }
                return;
            }
            if let Some(next)=&self.rename_review{
                ui.strong("Review passage rename");
                let before=&draft.source.passages()[draft.selected].name;
                let after=&next.0.source.passages()[next.0.selected].name;
                ui.label(format!("{before} → {after}"));
                ui.weak("Check computed links, scripts and unrecognized syntax manually. Only the literal targets below change.");
                if !next.1.unresolved.is_empty(){
                    ui.collapsing(format!("{} unresolved in proposed source",next.1.unresolved.len()),|ui|{
                        egui::ScrollArea::vertical().id_salt("uncertain-references").max_height(140.).show(ui,|ui|{
                            for item in &next.1.unresolved {ui.label(item);}
                        });
                    });
                }
                egui::ScrollArea::vertical().id_salt("rename-preview").max_height(240.).show(ui,|ui|{
                    for (old,new) in draft.source.passages().iter().zip(next.0.source.passages()){
                        let a=draft.edits.get(&old.name).unwrap_or(&old.body);
                        let b=next.0.edits.get(&new.name).unwrap_or(&new.body);
                        if a!=b{
                            ui.strong(&old.name);
                            for (from,to) in a.lines().zip(b.lines()).filter(|(a,b)|a!=b){
                                ui.monospace(format!("− {from}\n+ {to}"));
                            }
                        }
                    }
                });
                if ui.button("Apply rename").clicked() && let Some(result)=self.rename_review.take(){
                    self.job(engine,binding,files,move|_|{ensure!(result.0.current_on_disk()?,"Source changed. Reimport before applying the rename.");Ok(Reply::Arranged(result))});
                }else if ui.button("Cancel rename").clicked(){self.rename_review=None;}
                return;
            }
            let mut review = false;
            let mut toggle_map = false;
            let mut play_menu=false;
            ui.horizontal_wrapped(|ui| {
                if sugar || harlowe {
                    if ui.selectable_label(self.map.is_none(),"Passage source").clicked(){
                        self.map=None;
                        self.focus_source=true;
                    }
                    toggle_map = (ui.selectable_label(self.map.is_some(),"Passage map").on_hover_text("Alt M").clicked()
                        || ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT,egui::Key::M))) && self.map.is_none();
                    play_menu=ui.button("Play").on_hover_text("Review this draft and choose where to start").clicked();
                    ui.separator();
                }
                review = (sugar || harlowe) && ui.small_button(if harlowe{"Inspect references"}else{"Check compatibility"})
                    .on_hover_text("Inspect this draft without running story code")
                    .clicked();
            });
            if review {
                let source = draft.source.clone();
                let edits = draft.edits.clone();
                self.issues = None;
                self.job(engine, binding, files, move |_| {
                    if harlowe{
                        let draft=source.edited_twee(&edits)?;
                        Ok(Reply::Checked(map::references(&draft)?))
                    }else{Ok(Reply::Checked(source.sugarcube_issues(&edits)?))}
                });
                return;
            }
            let runtime_jump=self.runtime_jump.take();
            let mut needs_review = sugar && draft.source.needs_sugarcube_review(&draft.edits);
            let jump = show_issues(ui, self.issues.as_deref(), &draft.source, needs_review).or(runtime_jump.as_deref());
            if let Some(name) = jump.and_then(|i| i.passage.as_deref())
                && let Some(index) = draft.source.passages().iter().position(|p| p.name == name)
            {
                draft.selected = index;
                self.map = None;
            }
            if toggle_map {
                let source = draft.source.clone();
                let edits = draft.edits.clone();
                self.job(engine, binding, files, move |_| {
                    Ok(Reply::Mapped(map::Map::build(&source.edited_twee(&edits)?)?))
                });
                return;
            }
            if play_menu && harlowe {
                let draft=draft.clone();
                self.job(engine,binding,files,move |_|{
                    ensure!(draft.current_on_disk()?,"Source changed. Reimport before Play.");
                    Ok(Reply::ReviewedHarlowe(Arc::new(draft.source.review_harlowe(&draft.path,&draft.edits)?)))
                });
                return;
            }
            if harlowe && let Some(review)=&self.harlowe_review {
                egui::Frame::group(ui.style()).show(ui,|ui|{
                    ui.strong("Play this draft");
                    ui.weak("Scripts run during playback. The private player blocks external requests. Check dynamic resources manually.");
                    for name in review.scripts(){ui.strong(format!("Script · {name}"));}
                    for name in review.files(){ui.label(format!("Embedded · {name}"));}
                    for item in review.dependencies(){ui.label(format!("Check resource · {item}"));}
                });
                #[cfg(any(windows, target_os="linux", target_os="macos"))]
                {
                    let p=&draft.source.passages()[draft.selected];
                    let mut play=None;
                    ui.horizontal_wrapped(|ui|{
                        if ui.button("Play from beginning").clicked(){play=Some(None);}
                        if !p.is_script() && !p.is_stylesheet() && ui.button(format!("Test from here · {}",p.name))
                            .on_hover_text("Start a fresh test without making earlier choices").clicked(){play=Some(Some(p.name.clone()));}
                        if ui.small_button("Test from start").clicked(){play=Some(Some(draft.source.metadata()["start"].as_str().unwrap_or("Start").to_owned()));}
                    });
                    if let Some(entry)=play{
                        self.message.clear();
                        self.playing_from=Some(entry.as_ref().map_or_else(||"Play from beginning".into(),|name|format!("Test from here · {name}")));
                        match player::Player::start(ui,engine,binding,files,draft.clone(),player::Runtime::Harlowe(review.clone(),entry)){
                            Ok(player)=>self.player=Some(player),
                            Err(e)=>self.message=format!("{e:#}"),
                        }
                        return;
                    }
                }
                #[cfg(not(any(windows, target_os="linux", target_os="macos")))]
                ui.weak("In-app Play and Test require Chrome on Windows or Chrome/Chromium on Linux or macOS.");
            }
            if sugar && play_menu {
                #[cfg(any(windows, target_os="linux", target_os="macos"))]
                if self.theme.is_some() || !needs_review {
                    self.playing_from=Some("Play from beginning".into());
                    match player::Player::start(ui,engine,binding,files,draft.clone(),player::Runtime::SugarCube(self.theme.take().map(|r|r.theme))){
                        Ok(player)=>self.player=Some(player),
                        Err(e)=>self.message=format!("{e:#}"),
                    }
                }else{self.message="Review the theme in Playable HTML before Play.".into();}
                #[cfg(not(any(windows, target_os="linux", target_os="macos")))]
                {self.message="In-app Play requires Chrome on Windows or Chrome/Chromium on Linux or macOS.".into();}
                return;
            }
            let reveal_node=self.focus_map;
            if self.map.is_some() {
                let entries=draft.source.passages();
                let mut open=false;
                let mut list_focus=false;
                ui.horizontal_wrapped(|ui|{
                    for (index,p) in entries.iter().enumerate(){
                        let row=ui.selectable_label(index==draft.selected,&p.name);
                        if row.clicked() {draft.selected=index;row.request_focus();}
                        if self.focus_map && index==draft.selected {row.request_focus();}
                        if row.has_focus() {list_focus=true;draft.selected=index;}
                    }
                });
                self.focus_map=false;
                if list_focus {
                    let down=ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::ArrowDown));
                    let up=ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::ArrowUp));
                    if down || up {self.focus_map=true;}
                    if down {draft.selected=(draft.selected+1)%entries.len();}
                    if up {draft.selected=(draft.selected+entries.len()-1)%entries.len();}
                    open=ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Enter));
                }
                if ui.button(format!("Edit passage · {}",entries[draft.selected].name)).clicked() || open {
                    self.map=None;
                    self.focus_source=true;
                }
            }
            if let Some(map) = &mut self.map {
                let prior=draft.selected;
                map.ui(ui, draft,self.test_match.as_deref(), previous!=Some(draft.selected) || reveal_node);
                if prior!=draft.selected {self.focus_map=true;}
                if let Some(issue)=&self.test_match && let (Some(name),Some(line))=(&issue.passage,issue.line)
                    && ui.button(format!("Last Test match · {name} · line {line}")).clicked(){
                    let issue=issue.clone();
                    let draft=draft.clone();
                    self.job(engine,binding,files,move |_|{
                        ensure!(draft.current_on_disk()?,"Source changed. Reimport and Test again.");
                        Ok(Reply::TestMatch(issue))
                    });
                    return;
                }
                if let Some(action) = self.tools.ui(ui, draft) {
                    let draft = draft.clone();
                    self.job(engine, binding, files, move |_| tools::arranged(&draft,action));
                    return;
                }
                let entry = &draft.source.passages()[draft.selected].name;
                if sugar && let Some(values) = map.test_controls(ui, entry) {
                    let entry = entry.clone();
                    let source = draft.source.clone();
                    let edits = draft.edits.clone();
                    self.job(engine, binding, files, move |_| {
                        let story = source
                            .edited_twee(&edits)?
                            .sugarcube()?
                            .test_from(&entry, &values)?;
                        play(Arc::new(story), None, Move::Start)
                    });
                    return;
                }
                return;
            }
            let passages = draft.source.passages();
            ui.horizontal_wrapped(|ui| {
                for (i, p) in passages.iter().enumerate() {
                    if ui.selectable_label(i == draft.selected, &p.name).clicked() {
                        self.focus_source=true;
                        draft.selected = i;
                    }
                }
            });
            let p = &passages[draft.selected];
            if !draft.source.parts().is_empty() {
                if let Some(file) = draft.source.source_file(&p.name) {
                    ui.weak(format!("Source · {}", file.strip_prefix(engine.cwd()).unwrap_or(file).display()));
                } else {
                    ui.weak("New passage · draft only");
                }
            }
            if sugar && !p.is_stylesheet() && ui.small_button("Edit story state")
                .on_hover_text("Edit initial values, conditions and click effects in this passage")
                .clicked() {
                let draft = draft.clone();
                self.job(engine,binding,files,move |_| state::Editor::open(draft));
                return;
            }
            if !sugar && !harlowe{
                ui.add(egui::TextEdit::multiline(&mut p.body.as_str()).code_editor().desired_rows(8));
                return;
            }
            let text = draft
                .edits
                .entry(p.name.clone())
                .or_insert_with(|| p.body.clone());
            let changed = passage_editor(ui, &self.input, p, text, jump, &mut self.carets, std::mem::take(&mut self.focus_source));
            if changed {
                changed_draft=true;
                self.issues = None;
                self.test_match=None; self.harlowe_review=None; self.theme = None;
                self.map = None;
                self.checkpoint = None;
                self.test_checkpoint = None;
                self.message.clear();
            }
            if *text == p.body {
                draft.edits.remove(&p.name);
            }
            ui.weak(format!(
                "{} edited passages · {} map edits · Original file unchanged",
                draft.edits.len(),
                draft.source.structural_edits()
            ));
            if harlowe && !p.is_script() && !p.is_stylesheet() && ui.button("Review passage proposal").clicked(){
                self.proposal=Some(proposal::Proposal::new(draft));self.message.clear();return;
            }
            ui.label("New Twee file");
            ui.text_edit_singleline(&mut self.output);
            let mut check = false;
            let mut export = false;
            ui.horizontal_wrapped(|ui| {
                check = sugar && ui.button("Text preview")
                    .on_hover_text("Check the story and follow its choices without images or styling")
                    .clicked();
                export = ui.button("Export Twee source…").clicked();
            });
            let mut publish=false;
            let mut review_theme=false;
            if harlowe{
                review_theme=ui.button("Review Harlowe story").clicked();
                if self.harlowe_review.is_some() {
                    ui.weak("Export includes story source and runs outside QT.");
                    ui.label("New HTML file");
                    ui.text_edit_singleline(&mut self.html_output);
                    publish=ui.button("Export playable HTML…").clicked();
                }
            }
            if sugar && changed {
                needs_review = draft.source.needs_sugarcube_review(&draft.edits);
            }
            if sugar {ui.collapsing("Playable HTML",|ui|{
                ui.weak("SugarCube 2.37.3 · Includes all passages and their source. Open only trusted stories in your browser.");
                ui.label("New HTML file");
                ui.text_edit_singleline(&mut self.html_output);
                if needs_review{
                    ui.weak("Review the stylesheet and PNGs before publishing. Text preview skips inline images.");
                    review_theme=ui.button("Review theme").clicked();
                    if let Some(theme)=&self.theme {
                        ui.strong("Reviewed theme and images");
                        theme.show(ui);
                        publish=ui.button("Include and export HTML").clicked();
                    }
                }else{
                    publish=ui.button("Export playable HTML…").clicked();
                }
            });}
            #[cfg(any(windows, target_os="linux", target_os="macos"))]
            if sugar {
                let ready=self.theme.is_some() || !needs_review;
                if ui.add_enabled(ready,egui::Button::new("Play in SugarCube")).clicked(){
                    self.message.clear();
                    match player::Player::start(ui,engine,binding,files,draft.clone(),player::Runtime::SugarCube(self.theme.take().map(|r|r.theme))){
                        Ok(player)=>self.player=Some(player),
                        Err(e)=>self.message=format!("{e:#}"),
                    }
                    return;
                }
                if !ready {ui.weak("Review theme in Playable HTML first.");}
            }
            let saving = changed_draft || previous != Some(draft.selected);
            let mut compare = false;
            ui.collapsing("Review changes from Twine…", |ui| {
                if draft.exported.is_some() {
                    ui.checkbox(&mut self.use_export,"Compare against last Twee export");
                }
                if self.use_export {
                    ui.label("Returned Twee or HTML");
                    ui.text_edit_singleline(&mut self.returned);
                } else if draft.source.parts().is_empty() {
                    ui.label("Updated Twee or HTML in this project");
                    ui.text_edit_singleline(&mut self.incoming);
                } else {
                    parts::list(ui, engine.cwd(), &draft.source);
                }
                compare = ui.button("Compare with draft").clicked();
            });
            if compare {
                let exported = self.use_export;
                let incoming = if exported {self.returned.clone()} else {self.incoming.clone()};
                let draft = draft.clone();
                self.job(engine, binding, files, move |root| {
                    let path = path(root, &incoming)?;
                    ensure!(
                        path.extension()
                            .and_then(|v| v.to_str())
                            .is_some_and(|v| matches!(
                                v.to_ascii_lowercase().as_str(),
                                "twee" | "tw" | "html" | "htm"
                            )),
                        "Choose a Twee or HTML file"
                    );
                    renames::Matches::begin(if exported {draft.from_export()?} else {draft}, path)
                });
            } else if review_theme {
                self.harlowe_review=None; self.theme = None;
                let draft=draft.clone();
                self.job(engine,binding,files,move |_|if harlowe{
                    Ok(Reply::ReviewedHarlowe(Arc::new(draft.source.review_harlowe(&draft.path,&draft.edits)?)))
                }else{Ok(Reply::Reviewed(draft.source.review_theme(&draft.path,&draft.edits)?))});
            } else if check || export || publish {
                let harlowe_review=self.harlowe_review.clone();
                let theme = if publish {self.theme.take().map(|r|r.theme)} else {None};
                let source = draft.source.clone();
                let edits = draft.edits.clone();
                let original = draft.path.clone();
                let dest = if publish {self.html_output.clone()}else{self.output.clone()};
                self.job(engine, binding, files, move |root| {
                    if export || publish {
                        let target = path(root, &dest)?;
                        qt_novel::with_book_lock(root, |root| {
                            ensure!(
                                qt_novel::Book::pending_restore(root)?.is_none(),
                                "Finish restoring the manuscript first."
                            );
                            if publish {
                                if harlowe{
                                    let review=harlowe_review.ok_or_else(||anyhow::anyhow!("Review the Harlowe story first."))?;
                                    source.export_harlowe_html(&original,&target,&edits,&review)
                                }else if let Some(review)=theme{
                                    source.export_themed_html(&original,&target,&edits,&review)
                                }else{
                                    source.export_sugarcube_html(&original,&target,&edits)
                                }
                            }else{
                                source.export_edited(&original, &target, &edits)
                            }
                        })?;
                        let exported=if export {Some(Arc::new(source.edited_twee(&edits)?))} else {None};
                        Ok(Reply::Exported(dest,exported))
                    } else {
                        let story = source.edited_twee(&edits)?.sugarcube()?;
                        play(Arc::new(story), None, Move::Start)
                    }
                });
            }
            if let Some(session) = &mut self.session {
                if saving {ui.weak("Saving recovery copy…");}
                else {changed_draft |= session.status(ui);}
            } else if self.no_recovery {
                ui.weak("Recovery off · export before closing");
            }
        });
        if changed_draft
            || self.draft.as_ref().map(|draft| draft.selected) != previous
            || previous_selection != self.selection()
        {
            self.save_snapshot(engine, binding, ui.ctx());
        }
    }

    fn job(
        &mut self,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &Files,
        work: impl FnOnce(&Path) -> Result<Reply> + Send + 'static,
    ) {
        let Some(reservation) = files.reserve_version() else {
            self.message = "Save open edits and wait for pending changes first.".into();
            return;
        };
        let check = authorize(engine, binding, ActionKind::Publishing);
        let root = engine.cwd().to_owned();
        let (tx, rx) = async_channel::bounded(1);
        self.message.clear();
        self.pending = Some(rx);
        engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let _reservation = reservation;
                let _lease = check().map_err(anyhow::Error::msg)?;
                work(&root)
            })
            .await
            .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
        });
    }
}

fn show_issues<'a>(
    ui: &mut egui::Ui,
    issues: Option<&'a [Issue]>,
    source: &TwineSource,
    needs_review: bool,
) -> Option<&'a Issue> {
    let issues = issues?;
    let harlowe = source.format() == TwineFormat::Harlowe339;
    if harlowe {
        ui.weak("Literal targets are navigable. Hooks may be conditional. Computed targets and unrecognized macros require source review.");
    }
    if issues.is_empty() {
        if harlowe {
            ui.weak("No recognized passage references.");
            return None;
        }
        ui.weak("No native preview blockers found.");
        if needs_review {
            ui.weak("Check image files with Review theme before publishing.");
        }
        return None;
    }
    let mut jump = None;
    ui.strong(format!(
        "{} · {} to review",
        if harlowe {
            "References"
        } else {
            "Native preview"
        },
        issues.len()
    ));
    egui::ScrollArea::vertical()
        .id_salt("sugarcube-issues")
        .max_height(156.)
        .show(ui, |ui| {
            ui.set_max_width((ui.available_width() - 12.).max(1.));
            for (index, issue) in issues.iter().enumerate() {
                ui.push_id(index, |ui| {
                    if let Some(name) = issue.passage.as_deref() {
                        let mut title: String = name.chars().take(96).collect();
                        if let Some(line) = issue.line {
                            title.push_str(&format!(" · Line {line}"));
                        }
                        if let Some(label) = &issue.choice {
                            title.push_str(&format!(" · {label}"));
                        }
                        if ui
                            .add(egui::Button::new(title).truncate())
                            .on_hover_text("Edit this passage")
                            .clicked()
                        {
                            jump = Some(issue);
                        }
                    } else {
                        ui.strong("Story");
                    }
                    ui.add(egui::Label::new(&issue.message).wrap());
                });
            }
        });
    jump
}

fn passage_editor(
    ui: &mut egui::Ui,
    input: &str,
    passage: &qt_novel::TwinePassage,
    text: &mut String,
    jump: Option<&Issue>,
    carets: &mut BTreeMap<String, egui::text::CCursorRange>,
    restore: bool,
) -> bool {
    use egui::text::{CCursor, CCursorRange};
    let id = ui.make_persistent_id(("passage", input, &passage.id));
    let key = passage.id.to_string();
    if restore {
        ui.memory_mut(|m| m.request_focus(id));
        if let Some(range) = carets.get(&key) {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(*range));
            state.store(ui.ctx(), id);
        }
    }
    let mut output = egui::TextEdit::multiline(text)
        .id(id)
        .code_editor()
        .desired_width(f32::INFINITY)
        .desired_rows(12)
        .char_limit(passage.body_limit())
        .show(ui);
    let response = &output.response.response;
    if response.has_focus()
        && let Some(cursor) = output.cursor_range
    {
        carets.insert(key, cursor);
    }
    if let Some(issue) = jump
        && issue.passage.as_deref() == Some(&passage.name)
        && !response.changed()
    {
        response.request_focus();
        if let Some(span) = &issue.span
            && let Some(selected) = text.get(span.clone())
        {
            let start = text[..span.start].chars().count();
            let end = CCursor::new(start + selected.chars().count());
            output
                .state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(start), end)));
            output.state.store(ui.ctx(), response.id);
            let rect = output
                .galley
                .pos_from_cursor(end)
                .translate(output.galley_pos.to_vec2());
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
        } else {
            response.scroll_to_me(None);
        }
    }
    response.changed()
}
