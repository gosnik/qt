//! Publication is a separate step from authoring and local export.
use super::*;
use qt_runtime::qt_extensions::workbench::instagram::publication::{self, Progress};
use std::sync::Arc;

type Service = Arc<dyn publication::Service + Send + Sync>;

pub(super) struct Delivery {
    progress: Option<Progress>,
    connection: Option<(Service, publication::Account)>,
    notice: String,
}

impl Delivery {
    fn refresh(mut self, b: &Binding, m: &Manager, root: &Path) -> Result<Update> {
        self.progress = b.publication_progress(m, root)?;
        Ok(Update::Delivery(Box::new(self)))
    }
}

impl Panel {
    pub(super) fn open_delivery(&mut self, ui: &Ui, runtime: &Runtime, binding: &Binding) {
        let connection = self.delivery.as_ref().and_then(|d| d.connection.clone());
        self.job(ui, runtime, binding, move |b, m, root| {
            Delivery {
                progress: None,
                connection,
                notice: String::new(),
            }
            .refresh(b, m, root)
        });
    }

    pub(super) fn delivery_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        ui.heading("Publication details");
        if ui.button("Back to carousel").clicked() {
            self.show_delivery = false;
            self.message.clear();
            return;
        }
        let Some(details) = &self.delivery else {
            return;
        };
        let reviewed = self.preview.as_ref().filter(|(revision, _)| {
            self.saved.reviewed.as_ref() == Some(revision) && self.saved.draft == self.draft
        });
        let revision = reviewed.map(|(id, _)| id.clone());
        let version = self.saved.version;
        #[cfg(all(feature = "publisher-loopback", debug_assertions))]
        let mut connect = false;
        let mut approve = false;
        let mut publish = false;
        let mut cleanup = false;
        let mut content = |ui: &mut Ui| {
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            if let Some((id, images)) = reviewed {
                ui.strong(format!(
                    "{} · Disclosure · {}",
                    self.draft.account, self.draft.disclosure
                ));
                ui.label(&self.draft.caption);
                for (i, (image, card)) in images.iter().zip(&self.draft.cards).enumerate() {
                    ui.horizontal(|ui| {
                        ui.image((image.id(), egui::Vec2::splat(56.)));
                        ui.add(egui::Label::new(format!("{}. {}", i + 1, card.alt)).wrap());
                    });
                }
                ui.collapsing("Release revision", |ui| {
                    ui.label(id);
                });
            } else if details.progress.is_none() {
                ui.label(
                    "No recorded publication. Review a carousel to prepare it for publication.",
                );
                return;
            }
            if !details.notice.is_empty() {
                ui.label(&details.notice);
            }
            let job = details.progress.as_ref();
            if let Some(job) = job {
                ui.strong(format!("{} · @{}", job.phase, job.username));
                if let Some(id) = &job.post_id {
                    ui.label(format!("Post {id}"));
                }
                if job.superseded || self.saved.reviewed.as_ref() != Some(&job.revision) {
                    ui.label("This recorded job belongs to an earlier review.");
                    ui.label(&job.revision);
                }
                if job.post_id.is_some() {
                    return;
                }
                if !matches!(job.phase.as_str(), "Reconciling" | "Cleanup pending")
                    && (job.superseded || revision.as_ref() != Some(&job.revision))
                {
                    ui.label("Open the matching reviewed preview to continue publication.");
                    return;
                }
            }
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            if std::env::var("QT_PUBLISHER_LOOPBACK_ONLY").as_deref() == Ok("1") {
                ui.strong("Local publication test");
                ui.label("No images leave this machine.");
                if details.connection.is_none() {
                    connect = ui
                        .button(if job.is_some() {
                            "Reconnect test account"
                        } else {
                            "Connect test account"
                        })
                        .clicked();
                    return;
                }
            }
            let Some((api, account)) = &details.connection else {
                ui.label(
                    "No publishing account connected. You can still export this carousel locally.",
                );
                return;
            };
            ui.label(format!("@{} · {}", account.username, account.id));
            ui.label(format!("Temporary image host · {}", api.staging_origin()));
            match job.map(|p| p.phase.as_str()) {
                None => {
                    ui.label("Approval covers these three images in order, their descriptions and this caption.");
                    approve = ui.button("Approve publication").clicked();
                }
                Some("Cleanup pending") => {
                    ui.label("Remove temporary photos without continuing publication.");
                    cleanup = ui.button("Clean up temporary photos").clicked();
                }
                Some("Approved") => publish = ui.button("Publish test carousel").clicked(),
                Some("Reconciling") => publish = ui.button("Reconcile publication").clicked(),
                Some("Preparing" | "Processing") => {
                    publish = ui.button("Resume publication").clicked()
                }
                _ => {
                    ui.label("Refresh publication details to continue.");
                }
            }
        };
        egui::ScrollArea::vertical()
            .id_salt("carousel-delivery")
            .show(ui, &mut content);
        #[cfg(all(feature = "publisher-loopback", debug_assertions))]
        if connect {
            self.job(ui, runtime, binding, |b, m, root| {
                super::super::check_fixture_root(root)?;
                let api = publication::connect_fixture()?;
                let account = api.account()?;
                Delivery {
                    progress: None,
                    connection: Some((api, account)),
                    notice: String::new(),
                }
                .refresh(b, m, root)
            });
            return;
        }
        if (approve || publish || cleanup)
            && let Some((api, account)) = details.connection.clone()
        {
            let expected = details.progress.clone();
            self.job(ui, runtime, binding, move |b, m, root| {
                let operation = if approve {
                    b.approve_publication(
                        m,
                        root,
                        api.as_ref(),
                        publication::Approval {
                            version,
                            revision: revision.as_deref().context("Review this carousel first")?,
                            account: &account,
                            staging_origin: api.staging_origin(),
                        },
                    )
                } else if cleanup {
                    b.cleanup_displayed_publication(
                        m,
                        root,
                        api.as_ref(),
                        expected.as_ref().context("Refresh publication details")?,
                    )
                } else {
                    b.run_displayed_publication(
                        m,
                        root,
                        api.as_ref(),
                        expected.as_ref().context("Refresh publication details")?,
                    )
                    .map(|_| ())
                };
                let notice = if operation.is_err() {
                    "Could not confirm the operation. Check the saved status before continuing."
                        .into()
                } else {
                    String::new()
                };
                Delivery {
                    progress: None,
                    connection: Some((api, account)),
                    notice,
                }
                .refresh(b, m, root)
            });
        }
    }
}
