//! Ordinary composer submissions. Never interpret a startup payload, a
//! reviewed passage or an extension's transformed text as a local command.
use super::*;
use qt_core::harness::hooks::{InputOutcome, InputSource};

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Prompt,
    Steer,
    FollowUp,
}

pub(super) struct Submission {
    mode: Mode,
    text: String,
    images: Vec<ContentBlock>,
    policy: Arc<qt_core::policy::WorkspacePolicy>,
    local: bool,
}

impl Submission {
    pub(super) fn local(engine: &qt_core::Engine) -> bool {
        engine.ssh_workspace().is_none() && engine.workspace_profile().is_none()
    }

    fn check(&self, engine: &qt_core::Engine) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.local == Self::local(engine) && self.policy == engine.workspace_policy(),
            "Workspace access changed. Check the draft and send again."
        );
        Ok(())
    }

    fn prepare(&self, engine: &qt_core::Engine) -> anyhow::Result<InputOutcome> {
        self.check(engine)?;
        let (context, images): (Vec<_>, Vec<_>) = self
            .images
            .iter()
            .cloned()
            .partition(|block| matches!(block, ContentBlock::Text { .. }));
        anyhow::ensure!(
            self.local || self.images.is_empty(),
            "Remove project context before sending in this profile."
        );
        let InputOutcome::Continue {
            mut text,
            mut images,
        } = engine.process_input(&self.text, images, InputSource::Interactive)?
        else {
            return Ok(InputOutcome::Handled);
        };
        if self.local && text.contains('@') {
            self.check(engine)?;
            let files = qt_core::input::expand_workspace_mentions(
                &text,
                engine.cwd(),
                engine.settings().image_auto_resize(),
                &self.policy,
            )?;
            if let Some(diagnostic) = files.diagnostics.first() {
                anyhow::bail!("{}", diagnostic.message);
            }
            for image in files.images {
                if !images.contains(&image) {
                    images.push(image);
                }
            }
            text = files.text;
        }
        for block in context {
            if let ContentBlock::Text { text: snapshot } = block {
                text.push_str("\n\n");
                text.push_str(&snapshot);
            }
        }
        Ok(InputOutcome::Continue { text, images })
    }
}

impl Chat {
    pub(super) fn prepare_input(&mut self, text: String, mode: Mode) {
        if self.pending.is_some() || self.awaiting_lease.is_some() {
            self.restore_prompt(text, Vec::new());
            self.notice = Some("Wait for the current action to finish.".into());
            return;
        }
        let engine = self.conversation.engine();
        let submission = Arc::new(Submission {
            text,
            mode,
            images: std::mem::take(&mut self.attachments),
            policy: engine.workspace_policy(),
            local: Submission::local(engine),
        });
        self.preparing = Some(submission.clone());
        self.task(move |c| submission.prepare(c.engine()).map(Response::Prepared));
    }

    pub(super) fn finish_input(&mut self, result: anyhow::Result<InputOutcome>) {
        let Some(raw) = self.preparing.take() else {
            return;
        };
        let delivered = (|| {
            let InputOutcome::Continue { text, images } = result? else {
                return Ok(());
            };
            raw.check(self.conversation.engine())?;
            match raw.mode {
                Mode::Prompt => {
                    let events = self.conversation.prompt(&text, images)?;
                    self.awaiting_lease = Some((raw.text.clone(), raw.images.clone()));
                    self.attach(events);
                }
                mode => {
                    anyhow::ensure!(
                        self.conversation.is_running() && self.can_steer,
                        "The run ended. Check the draft and send again."
                    );
                    self.conversation.queue_composer_input(
                        matches!(mode, Mode::FollowUp),
                        &raw.text,
                        &raw.images,
                        &text,
                        images,
                    )?;
                }
            }
            Ok::<_, anyhow::Error>(())
        })();
        if let Err(error) = delivered {
            self.notice = Some(format!("{error:#}"));
            self.restore_prompt(raw.text.clone(), raw.images.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_change_between_expansion_and_delivery_restores_raw_composer() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("chapter.md"), "private chapter").unwrap();
        let runtime = qt_runtime::Runtime::build(qt_runtime::RuntimeOptions {
            agent_home: Some(temp.path().join("home")),
            mode: qt_runtime::RunMode::Interactive,
            ..qt_runtime::RuntimeOptions::new(temp.path())
        })
        .unwrap();
        let engine = runtime.engine();
        let mut chat = Chat::new(
            runtime.clone(),
            engine.new_conversation(None),
            Default::default(),
        );
        let image = ContentBlock::Image {
            data: "YQ==".into(),
            mime_type: "image/png".into(),
        };
        chat.attach_context("Selection · draft.rs", "literal @chapter.md");
        let snapshot = Submission {
            mode: Mode::Prompt,
            text: "Explain this".into(),
            images: std::mem::take(&mut chat.attachments),
            policy: engine.workspace_policy(),
            local: true,
        };
        assert!(
            matches!(snapshot.prepare(engine).unwrap(), InputOutcome::Continue { text, images }
            if text == "Explain this\n\nSelection · draft.rs\nliteral @chapter.md" && images.is_empty())
        );
        let raw = Submission {
            mode: Mode::Prompt,
            text: "@chapter.md".into(),
            images: vec![image.clone()],
            policy: engine.workspace_policy(),
            local: true,
        };
        let prepared = raw.prepare(engine).unwrap();
        assert!(
            matches!(&prepared, InputOutcome::Continue{text,images} if text.contains("private chapter") && images == std::slice::from_ref(&image))
        );
        chat.preparing = Some(Arc::new(raw));
        chat.loading_attachments += 1;
        chat.attachment_tx
            .try_send((engine.workspace_policy(), Ok(Dropped::Image(image.clone()))))
            .unwrap();
        qt_runtime::novel::activate_writing(engine);
        let wake = std::task::Waker::noop();
        chat.poll(wake, wake);
        assert!(chat.attachments.is_empty());
        assert_eq!(chat.loading_attachments, 0);
        let restricted_image = Submission {
            mode: Mode::Prompt,
            text: "Explain".into(),
            images: vec![image.clone()],
            policy: engine.workspace_policy(),
            local: false,
        };
        assert!(restricted_image.prepare(engine).is_err());
        assert!(snapshot.prepare(engine).is_err());
        chat.draft = "newer text".into();
        chat.finish_input(Ok(prepared));
        assert_eq!(chat.draft, "@chapter.md\nnewer text");
        assert_eq!(chat.attachments, [image]);
        assert!(!chat.busy());
        assert!(chat.conversation.messages().is_empty());
        drop(chat);
        runtime.shutdown(std::time::Duration::from_secs(1));
    }
}
