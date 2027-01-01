//! Model selection and request admission for standalone workflow operations.

use anyhow::{Context, Result, ensure};

use super::Engine;
use crate::{
    provider::ProviderConfig,
    workflow::{
        NodeInvocation, NodeReceipt, Operation, WorkflowStore,
        providers::{ModelChoice, PROMPT_WRITER, dispatch_prompt, prompt_choice},
    },
};

impl Engine {
    /// Configured provider profiles for the workflow prompt writer picker.
    pub fn workflow_prompt_profiles(&self) -> Vec<(String, String)> {
        self.providers()
            .into_iter()
            .filter(|provider| prompt_profile(&provider.id) && provider.is_ready())
            .map(|provider| (provider.id, provider.label))
            .collect()
    }

    /// Load only the selected profile's descriptors from qt's ordinary
    /// discovery/cache. The workflow can reopen using its stored schema.
    pub async fn workflow_prompt_models(&self, connection: &str) -> Result<Vec<ModelChoice>> {
        let provider = self.workflow_prompt_provider(connection)?;
        let models = self.workflow_prompt_specs(&provider).await?;
        let mut choices = models
            .iter()
            .filter_map(|spec| prompt_choice(&provider, spec))
            .collect::<Vec<_>>();
        choices.sort_by(|a, b| a.label.cmp(&b.label));
        Ok(choices)
    }

    /// Resolve the saved node's provider identity against the current account
    /// and model catalog and execute one tool-free provider request.
    pub async fn compose_workflow_prompt(
        &self,
        store: &WorkflowStore,
        call: NodeInvocation,
    ) -> Result<NodeReceipt> {
        let Operation::Model {
            connection,
            model,
            operation,
        } = &call.operation
        else {
            anyhow::bail!("Expected a workflow prompt model");
        };
        ensure!(
            operation == PROMPT_WRITER,
            "Expected a workflow prompt writer"
        );
        let provider = self.workflow_prompt_provider(connection)?;
        let models = tokio::select! {
            biased;
            _ = call.cancel.cancelled() => anyhow::bail!("Prompt writer cancelled"),
            models = self.workflow_prompt_specs(&provider) => models?,
        };
        let spec = models.into_iter().find(|spec| &spec.id == model).with_context(||
            format!("Model {model} is unavailable for {connection}. Reload the prompt writer catalog."))?;
        let current = self.workflow_prompt_provider(connection)?;
        ensure!(
            crate::provider::refresh::scope(&provider) == crate::provider::refresh::scope(&current),
            "Prompt writer connection changed. Review the destination before running."
        );
        dispatch_prompt(self.http(), &current, spec, store, call).await
    }

    async fn workflow_prompt_specs(
        &self,
        provider: &ProviderConfig,
    ) -> Result<Vec<crate::catalog::ModelSpec>> {
        if self.inner.offline || crate::tools::offline_mode_enabled(&self.inner.web) {
            return Ok(provider.models.as_ref().clone());
        }
        match self
            .inner
            .catalog_refresh
            .list(self, &provider.id, false)
            .await
        {
            Err(_) if !provider.models.is_empty() => Ok(provider.models.as_ref().clone()),
            result => result,
        }
    }

    fn workflow_prompt_provider(&self, connection: &str) -> Result<ProviderConfig> {
        ensure!(
            prompt_profile(connection),
            "Unsupported workflow prompt provider"
        );
        self.provider(connection)
            .filter(ProviderConfig::is_ready)
            .with_context(|| {
                format!("Configure the {connection} provider in qt to use a live prompt writer")
            })
    }
}

fn prompt_profile(connection: &str) -> bool {
    matches!(connection, "openrouter" | "openai" | "openai-codex")
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, io::Cursor};

    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::{
        AgentHome,
        provider::{
            RequestFilter,
            test_server::{MockResponse, serve, sse_data},
        },
        workflow::WorkflowValue,
    };

    #[test]
    fn prompt_writer_sends_only_bound_context_and_records_generated_text() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path().join("agent"));
        std::fs::create_dir(home.root()).unwrap();
        std::fs::write(temp.path().join("AGENTS.md"), "private-project-marker").unwrap();
        let server = tokio::runtime::Runtime::new().unwrap();
        let content = sse_data(&[
            json!({"id":"written","choices":[{"index":0,"delta":{"content":"A studio render of a brass lantern"}}]}),
            json!({"id":"written","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
        ]);
        let (base, wire) = server.block_on(serve(vec![MockResponse::sse(content)]));
        std::fs::write(
            home.models_path(),
            json!({"providers":{"openrouter":{
                "apiKey":"prompt-test-key", "baseUrl":base, "models":[
                    {"id":"text-test","input":["text"]},
                    {"id":"vision-test","input":["text","image"],"maxTokens":2000}
                ]
            }}})
            .to_string(),
        )
        .unwrap();
        let engine = Engine::builder(home.clone(), temp.path())
            .offline(true)
            .build()
            .unwrap();
        engine.set_cloud_request_filter(Some(RequestFilter::new(|request| {
            request.system = request
                .system
                .replace("test-filter-before", "test-filter-after");
        })));
        let store = WorkflowStore::open(&home, temp.path()).unwrap();
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(2, 2, image::Rgb([34, 65, 100]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let choices = engine
            .block_on(engine.workflow_prompt_models("openrouter"))
            .unwrap();
        let find = |id: &str| {
            choices
                .iter()
                .find(|choice| {
                    matches!(
                        &choice.operation, Operation::Model { model,.. } if model == id
                    )
                })
                .unwrap()
        };
        assert!(!find("text-test").schema.inputs.contains_key("reference"));
        let choice = find("vision-test");
        assert!(choice.schema.inputs.contains_key("reference"));
        let call = NodeInvocation {
            id: "writer".into(),
            operation: choice.operation.clone(),
            schema: choice.schema.clone(),
            parameters: BTreeMap::from([
                ("instructions".into(), json!("test-filter-before")),
                ("max_tokens".into(), json!(96)),
            ]),
            inputs: BTreeMap::from([
                (
                    "prompt".into(),
                    vec![WorkflowValue::Text {
                        text: "Compose one rendering prompt".into(),
                    }],
                ),
                (
                    "brief".into(),
                    vec![WorkflowValue::Text {
                        text: "Brass lantern".into(),
                    }],
                ),
                (
                    "style".into(),
                    vec![WorkflowValue::Text {
                        text: "Neutral studio light".into(),
                    }],
                ),
                (
                    "reference".into(),
                    vec![WorkflowValue::Artifact {
                        asset: store.retain_asset(png.get_ref().as_slice()).unwrap(),
                        kind: "image".into(),
                        format: "image/png".into(),
                        metadata: BTreeMap::new(),
                        items: None,
                    }],
                ),
            ]),
            cancel: CancellationToken::new(),
            job_updates: None,
        };
        let mut stale = call.clone();
        stale.schema.inputs.remove("reference");
        let error = engine
            .block_on(engine.compose_workflow_prompt(&store, stale))
            .unwrap_err();
        assert!(error.to_string().contains("capabilities changed"));
        assert!(wire.lock().unwrap().is_empty());
        let receipt = engine
            .block_on(engine.compose_workflow_prompt(&store, call))
            .unwrap();
        assert_eq!(
            receipt.outputs["text"],
            WorkflowValue::Text {
                text: "A studio render of a brass lantern".into()
            }
        );
        let requests = wire.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let body = requests[0].json();
        assert_eq!(body["model"], "vision-test");
        assert_eq!(body["messages"][0]["content"], "test-filter-after");
        assert_eq!(body["messages"].as_array().unwrap().len(), 2);
        let user = body["messages"][1]["content"].as_array().unwrap();
        assert_eq!(
            user[0]["text"],
            "Prompt request\nCompose one rendering prompt"
        );
        assert_eq!(user[1]["text"], "Asset brief\nBrass lantern");
        assert_eq!(user[2]["text"], "Style guide\nNeutral studio light");
        assert_eq!(user[3]["text"], "Reference image");
        assert!(
            user[4]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert!(body.get("tools").is_none());
        assert!(!requests[0].body.contains("private-project-marker"));
    }
}
