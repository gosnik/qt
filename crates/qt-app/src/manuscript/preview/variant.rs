//! The author reviews two actual routes. Draft alternatives never enter a
//! reader snapshot, route review or publication until explicitly approved.
use super::*;
use qt_novel::{ProseVariant, VariantPreview};

pub(super) struct Editor {
    draft: ProseVariant,
    preview: Option<Arc<VariantPreview>>,
    confirm: bool,
}

impl Editor {
    pub(super) fn show(&mut self, preview: Arc<VariantPreview>) {
        self.preview = Some(preview);
    }
}

pub(super) fn panel(
    ui: &mut egui::Ui,
    journey: &Journey,
    editor: &mut Option<Editor>,
    names: &[String],
    notice: &str,
) -> Option<Request> {
    let mut request = None;
    let reader = &journey.reader;
    let route = &journey.route;
    let id = route.current();
    let existing = reader.variant(id);
    ui.collapsing("Conditional prose · author", |ui|{
        if let Some(error) = (!notice.is_empty()).then_some(notice) {
            ui.colored_label(ui.visuals().warn_fg_color,error);
        }
        let Some(edit) = editor else {
            ui.weak("Keep the original Markdown for one path. Show an alternate passage when a discovery is present.");
            if let Some(v)=existing {
                ui.label(format!("Alternate when known · {}",v.flag));
            }
            if ui.button(if existing.is_some() {"Review or edit variant"} else {"Add variant"}).clicked(){
                *editor=Some(Editor{
                    draft:existing.cloned().unwrap_or_else(||ProseVariant{flag:String::new(),markdown:reader.base_markdown(id).unwrap_or_default().to_owned()}),
                    preview:None,confirm:false,
                });
            }
            return;
        };
        if let Some(ticket)=&edit.preview {
            ui.strong(format!("Discovery · {}",edit.draft.flag));
            for (i,(path,passage)) in ticket.passages().into_iter().enumerate(){
                ui.separator();
                ui.label(path);
                ui.weak(if passage==edit.draft.markdown {"Present · alternate"} else {"Absent · original"});
                egui::ScrollArea::vertical().id_salt(("passage-review",id,i)).max_height(210.).show(ui,|ui|{
                    ui.label(passage);
                });
            }
            if ui.button("Approve both passages").clicked(){
                request=Some(Request::ApproveVariant(reader.clone(),route.clone(),ticket.clone()));
            }
            if ui.small_button("Return to draft").clicked(){
                edit.preview=None;
            }
        } else {
            ui.label("Discovery ID");
            ui.add(egui::TextEdit::singleline(&mut edit.draft.flag).id(egui::Id::new(("variant-flag",id))).desired_width(ui.available_width()));
            ui.label("Complete alternate passage");
            egui::ScrollArea::vertical().id_salt(("passage-edit",id)).max_height(210.).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut edit.draft.markdown).id(egui::Id::new(("variant-prose",id))).desired_width(ui.available_width()).desired_rows(4));
            });
            ui.weak("Compare with a saved path to this scene. Only one path should have the discovery.");
            if ui.small_button("List saved routes").clicked() {request=Some(Request::List);}
            for name in names {
                if ui.button(format!("Preview with {name}")).clicked(){
                    request=Some(Request::PreviewVariant(reader.clone(),route.clone(),name.clone(),edit.draft.clone()));
                }
            }
            if existing.is_some() {
                if edit.confirm {
                    if ui.button("Confirm removal").clicked(){ request=Some(Request::RemoveVariant(reader.clone(),route.clone())); }
                    if ui.small_button("Keep variant").clicked(){edit.confirm=false;}
                } else if ui.small_button("Remove variant").clicked(){edit.confirm=true;}
            }
        }
        if ui.small_button("Cancel editing").clicked(){ *editor=None; }
    });
    request
}
