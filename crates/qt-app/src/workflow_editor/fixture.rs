use std::io::Cursor;

use qt_core::workflow::{NodeInvocation, NodeReceipt, Operation, Prompt};

use super::*;

impl Project {
    pub(super) fn example(&mut self) {
        let before = self.snapshot();
        self.doc.title = "Fixture image workflow".into();
        let source = presets::input(
            "Asset brief",
            "text",
            presets::spec("text", "text/plain"),
            WorkflowValue::Text {
                text: "A weathered orange enamel lantern".into(),
            },
        );
        let mut writer = presets::template();
        writer.prompts.insert(
            "text".into(),
            Prompt::Template {
                template: "studio-prop".into(),
                revision: "1".into(),
                body: "Studio photo of {{subject}}".into(),
                tokens: BTreeMap::from([(
                    "subject".into(),
                    qt_core::workflow::TextBinding::Output {
                        endpoint: Endpoint {
                            node: "brief".into(),
                            port: "text".into(),
                        },
                    },
                )]),
            },
        );
        let entries = [
            ("brief", source, 12.0, 14.0),
            ("prompt", writer, 222.0, 14.0),
            ("image", presets::Profile::Image.node(), 44.0, 146.0),
            (
                "output",
                presets::output(presets::spec("image", "image/png")),
                250.0,
                146.0,
            ),
        ];
        for (id, node, x, y) in entries {
            self.doc.nodes.insert(id.into(), node);
            self.doc.positions.insert(id.into(), Position { x, y });
        }
        let wire = |from: &str, out: &str, to: &str, input: &str| Link {
            from: Endpoint {
                node: from.into(),
                port: out.into(),
            },
            to: Endpoint {
                node: to.into(),
                port: input.into(),
            },
        };
        self.doc.links = vec![
            wire("prompt", "text", "image", "prompt"),
            wire("image", "image", "output", "output"),
        ];
        self.selected = Some("output".into());
        self.commit(before);
    }

    pub(super) fn start(
        &mut self,
        ctx: &EguiContext,
        engine: &Engine,
        target: Option<String>,
        retry: Option<String>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        if retry.is_none() && (self.revision.is_none() || self.dirty) {
            self.error("Save the workflow before running it");
            return;
        }
        let id = self.id.clone();
        let cancel = CancellationToken::new();
        let (updates, rx) = watch::channel(None);
        let (tx, finished) = async_channel::bounded(1);
        self.running = Some(Running {
            cancel: cancel.clone(),
            updates: rx.clone(),
            finished,
        });
        self.preview = None;
        let doc = self.doc.clone();
        let openrouter = super::live::openrouter(engine).map_err(|error| format!("{error:#}"));
        let plex = PlexModels::new(self.gateway.clone());
        let prompt_engine = engine.clone();
        let ctx = ctx.clone();
        engine.spawn(async move {
            let invoke = |call: NodeInvocation| {
                let (store, openrouter, plex) = (store.clone(), openrouter.clone(), plex.clone());
                let prompt_engine = prompt_engine.clone();
                async move {
                    match &call.operation {
                        Operation::Model { operation, .. }
                            if operation == qt_core::workflow::providers::PROMPT_WRITER =>
                        {
                            prompt_engine.compose_workflow_prompt(&store, call).await
                        }
                        Operation::Model { connection, .. } if connection == "openrouter" => {
                            openrouter
                                .map_err(anyhow::Error::msg)?
                                .invoke(&store, call)
                                .await
                        }
                        Operation::Model { connection, .. } if connection == "plex" => {
                            plex.invoke(&store, call).await
                        }
                        Operation::Adapter { adapter, operation }
                            if adapter == supra::WORKER && operation == supra::PREPARE =>
                        {
                            supra::prepare(store, call).await
                        }
                        Operation::Adapter { adapter, operation }
                            if adapter == turnaround::WORKER && operation == turnaround::PACK =>
                        {
                            turnaround::pack(store, call).await
                        }
                        Operation::Adapter { adapter, operation }
                            if adapter == image_png::WORKER && operation == image_png::CONVERT =>
                        {
                            image_png::convert(store, call).await
                        }
                        _ => run_fixture(store, call).await,
                    }
                }
            };
            let control = RunControl {
                cancel: &cancel,
                updates: Some(&updates),
            };
            let execution = async {
                if let Some(retry) = retry {
                    store.retry(&id, &retry, control, invoke).await
                } else {
                    store
                        .run(
                            RunRequest {
                                workflow_id: id,
                                document: doc,
                                target: target.context("Select a target node")?,
                                inputs: BTreeMap::new(),
                            },
                            control,
                            invoke,
                        )
                        .await
                }
            };
            tokio::pin!(execution);
            let mut rx = rx;
            let result = loop {
                tokio::select! {
                    result = &mut execution => break result,
                    Ok(()) = rx.changed() => ctx.request_repaint(),
                }
            };
            let _ = tx.send(result).await;
            ctx.request_repaint();
        });
    }
}

async fn run_fixture(store: WorkflowStore, call: NodeInvocation) -> Result<NodeReceipt> {
    ensure!(!call.cancel.is_cancelled(), "Fixture cancelled");
    let prompt = match call.inputs.get("prompt").and_then(|values| values.first()) {
        Some(WorkflowValue::Text { text }) => text.clone(),
        _ => String::new(),
    };
    let Operation::Model {
        connection, model, ..
    } = &call.operation
    else {
        anyhow::bail!("No fixture adapter is registered for this operation");
    };
    ensure!(
        connection == "fixture",
        "This model requires a live connection"
    );
    let text = WorkflowValue::Text { text: prompt };
    let outputs = match model.as_str() {
        "text" => [("text".into(), text)].into(),
        "image" | "guided-image" => {
            let asset = tokio::task::spawn_blocking(move || {
                let image = image::RgbImage::from_fn(240, 160, |x, y| {
                    let tile = (x / 16 + y / 16) % 2;
                    let highlight = x.abs_diff(120) + y.abs_diff(80) < 54;
                    image::Rgb(if highlight {
                        [233, 144 + tile as u8 * 16, 86]
                    } else {
                        [39, 61 + tile as u8 * 8, 74]
                    })
                });
                let mut png = Cursor::new(Vec::new());
                image.write_to(&mut png, image::ImageFormat::Png)?;
                store.retain_asset(png.get_ref().as_slice())
            })
            .await??;
            let value = WorkflowValue::Artifact {
                asset,
                kind: "image".into(),
                format: "image/png".into(),
                metadata: BTreeMap::new(),
                items: None,
            };
            let mut outputs = BTreeMap::from([("image".into(), value)]);
            if model == "guided-image" {
                outputs.insert("caption".into(), text);
            }
            outputs
        }
        _ => anyhow::bail!(
            "This fixture profile is available for authoring. Select a text or image fixture to run."
        ),
    };
    ensure!(!call.cancel.is_cancelled(), "Fixture cancelled");
    Ok(NodeReceipt {
        outputs,
        job_id: None,
    })
}
