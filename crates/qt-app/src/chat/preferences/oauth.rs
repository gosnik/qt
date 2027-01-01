use qt_core::{
    Engine,
    auth::{
        login_and_store,
        oauth::{AuthInfo, LoginOptions},
    },
};
use tokio_util::sync::CancellationToken;
enum Update {
    Url(AuthInfo),
    Progress(String),
    Finished(anyhow::Result<()>),
}
pub(super) struct Flow {
    pub(super) provider: String,
    cancel: CancellationToken,
    updates: async_channel::Receiver<Update>,
    manual: async_channel::Sender<String>,
    code: String,
    status: String,
    info: Option<AuthInfo>,
}
impl Drop for Flow {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
impl Flow {
    pub(super) fn new(engine: &Engine, provider: String) -> Self {
        let (tx, updates) = async_channel::bounded(32);
        let (manual, input) = async_channel::bounded(1);
        let send = tx.clone();
        let mut options = LoginOptions::new(move |info| {
            let _ = send.try_send(Update::Url(info));
        });
        let cancel = options.cancel.clone();
        let send = tx.clone();
        options.on_progress = Some(Box::new(move |message| {
            let _ = send.try_send(Update::Progress(message.into()));
        }));
        options.manual_input = Some(input);
        let owner = engine.clone();
        let target = provider.clone();
        engine.spawn(async move {
            let result = login_and_store(owner.http(), owner.home(), &provider, options)
                .await
                .and_then(|_| owner.reload_auth());
            let _ = tx.send(Update::Finished(result)).await;
        });
        Self {
            provider: target,
            cancel,
            updates,
            manual,
            code: String::new(),
            status: "Starting sign-in…".into(),
            info: None,
        }
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Option<String> {
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Url(info) => {
                    self.status = info.instructions.clone();
                    self.info = Some(info);
                }
                Update::Progress(text) => self.status = text,
                Update::Finished(result) => {
                    return Some(match result {
                        Ok(()) => "Signed in.".into(),
                        Err(e) => format!("Sign-in failed · {e:#}"),
                    });
                }
            }
        }
        ui.label(&self.status);
        if let Some(info) = &self.info {
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("Open sign-in page", &info.url);
                if ui.button("Copy URL").clicked() {
                    ui.ctx().copy_text(info.url.clone());
                }
            });
            super::secret_field(
                ui,
                &mut self.code,
                &self.provider,
                "Authorization code or redirect URL",
            );
            if ui.button("Submit code").clicked()
                && !self.code.trim().is_empty()
                && self.manual.try_send(self.code.trim().to_owned()).is_ok()
            {
                self.code.clear();
                self.status = "Checking code…".into();
            }
        }
        ui.button("Cancel sign-in")
            .clicked()
            .then(|| "Sign-in cancelled.".into())
    }
}
