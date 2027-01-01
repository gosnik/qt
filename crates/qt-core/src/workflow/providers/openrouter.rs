//! OpenRouter dedicated Images API. The endpoint, rather than the aggregate model, owns the contract.
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Client, Method, RequestBuilder, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Cursor, time::Duration};

use super::{
    IncompleteModel, ModelCatalog, ModelChoice, cancellable, input, output, schema, value,
};
use crate::workflow::{
    Count, NodeInvocation, NodeReceipt, Operation, Parameter, ParameterConstraint, WorkflowStore,
    WorkflowValue,
};

#[derive(Clone)]
pub struct OpenRouterImages {
    client: Client,
    base: Url,
    token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageCatalogEntry {
    pub id: String,
    pub label: String,
}

impl OpenRouterImages {
    pub fn new(base: &str, token: Option<String>) -> Result<Self> {
        let base = Url::parse(base).context("Invalid OpenRouter base URL")?;
        let loopback = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        ensure!(
            (base.scheme() == "https" || (loopback && base.scheme() == "http"))
                && base.host_str().is_some()
                && base.username().is_empty()
                && base.password().is_none()
                && base.query().is_none()
                && base.fragment().is_none(),
            "OpenRouter Images requires a valid HTTPS base URL"
        );
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(240))
            .build()?;
        Ok(Self {
            client,
            base,
            token,
        })
    }

    pub async fn catalog(&self) -> Result<Vec<ImageCatalogEntry>> {
        let body = response_json(self.request(Method::GET, &["images", "models"], false)?).await?;
        let mut entries = body["data"]
            .as_array()
            .context("Missing OpenRouter model list")?
            .iter()
            .filter_map(|model| {
                let id = model["id"].as_str()?;
                model_segments(id).ok()?;
                Some(ImageCatalogEntry {
                    id: id.into(),
                    label: model["name"].as_str().unwrap_or(id).into(),
                })
            })
            .collect::<Vec<_>>();
        entries.sort_by(|a, b| a.label.cmp(&b.label).then(a.id.cmp(&b.id)));
        Ok(entries)
    }

    pub async fn endpoints(&self, model: &ImageCatalogEntry) -> Result<ModelCatalog> {
        let [namespace, slug] = model_segments(&model.id)?;
        let body = response_json(self.request(
            Method::GET,
            &["images", "models", namespace, slug, "endpoints"],
            false,
        )?)
        .await?;
        ensure!(
            body["id"].as_str() == Some(model.id.as_str()),
            "OpenRouter returned a different model"
        );
        let endpoints = body["endpoints"]
            .as_array()
            .context("Missing OpenRouter endpoint list")?;
        let mut tag_counts = BTreeMap::new();
        for tag in endpoints
            .iter()
            .filter_map(|endpoint| endpoint["provider_tag"].as_str())
        {
            *tag_counts.entry(tag).or_insert(0) += 1;
        }
        let mut catalog = ModelCatalog::default();
        for endpoint in endpoints {
            let tag = endpoint["provider_tag"]
                .as_str()
                .filter(|tag| !tag.trim().is_empty());
            let provider = endpoint["provider_name"]
                .as_str()
                .or(tag)
                .unwrap_or("Unnamed endpoint");
            let label = format!("{} · {provider}", model.label);
            let result = match tag {
                None => Err(anyhow::anyhow!(
                    "The catalog did not specify a provider routing tag"
                )),
                Some(tag) if tag_counts[tag] != 1 => Err(anyhow::anyhow!(
                    "Multiple endpoints share the provider routing tag"
                )),
                Some(tag) => choice(model, endpoint, tag, &label),
            };
            match result {
                Ok(choice) => catalog.choices.push(choice),
                Err(error) => catalog.incomplete.push(IncompleteModel::new(
                    label,
                    error.to_string(),
                    endpoint,
                )),
            }
        }
        catalog.sort();
        Ok(catalog)
    }

    pub async fn invoke(&self, store: &WorkflowStore, call: NodeInvocation) -> Result<NodeReceipt> {
        let Operation::Model {
            connection,
            model,
            operation,
        } = &call.operation
        else {
            anyhow::bail!("Expected an OpenRouter image model");
        };
        ensure!(
            connection == "openrouter",
            "Expected an OpenRouter connection"
        );
        ensure!(
            self.token
                .as_ref()
                .is_some_and(|token| !token.trim().is_empty()),
            "Configure an OpenRouter API key in qt"
        );
        let tag = operation
            .strip_prefix("images/")
            .context("Unknown OpenRouter image operation")?;
        let selected = ImageCatalogEntry {
            id: model.clone(),
            label: model.clone(),
        };
        let routes = cancellable(&call.cancel, self.endpoints(&selected)).await?;
        ensure!(
            routes
                .choices
                .iter()
                .any(|route| route.operation == call.operation && route.schema == call.schema),
            "OpenRouter endpoint capabilities changed. Reload the model and review its ports before running."
        );
        let prompt = match call.inputs.get("prompt").map(Vec::as_slice) {
            Some([WorkflowValue::Text { text }]) if !text.trim().is_empty() => text,
            _ => anyhow::bail!("OpenRouter image generation requires a prompt"),
        };
        let mut body = json!({ "model": model, "prompt": prompt, "response_format": "b64_json",
            "provider": { "only": [tag], "allow_fallbacks": false } });
        for (key, setting) in &call.parameters {
            let parameter = call
                .schema
                .parameters
                .get(key)
                .context("Unknown image parameter")?;
            ensure!(
                parameter.accepts(setting),
                "Invalid OpenRouter image parameter"
            );
            body[key] = setting.clone();
        }
        let mut refs = Vec::new();
        let mut total = 0u64;
        for item in call.inputs.get("reference").into_iter().flatten() {
            let WorkflowValue::Artifact { asset, format, .. } = item else {
                anyhow::bail!("OpenRouter reference requires an image artifact");
            };
            ensure!(
                asset.len() <= 12 * 1024 * 1024,
                "OpenRouter reference exceeds the workflow upload limit"
            );
            total += asset.len();
            ensure!(
                total <= 40 * 1024 * 1024,
                "OpenRouter references exceed the workflow upload limit"
            );
            let (store, asset, format) = (store.clone(), asset.clone(), format.clone());
            let url = tokio::task::spawn_blocking(move || -> Result<String> {
                let mut bytes = Vec::new();
                store.copy_asset(&asset, &mut bytes)?;
                Ok(format!("data:{format};base64,{}", STANDARD.encode(bytes)))
            })
            .await??;
            refs.push(json!({ "type": "image_url", "image_url": { "url": url } }));
        }
        if !refs.is_empty() {
            body["input_references"] = refs.into();
        }
        let request = self.request(Method::POST, &["images"], true)?.json(&body);
        let result = cancellable(&call.cancel, response_json(request)).await?;
        let job_id = result["id"].as_str().map(str::to_owned);
        let images = result["data"]
            .as_array()
            .context("OpenRouter returned no image data")?;
        ensure!(
            images.len() == 1,
            "OpenRouter must return exactly one image"
        );
        let inline = images[0]["b64_json"]
            .as_str()
            .context("OpenRouter returned no inline image")?
            .to_owned();
        let store = store.clone();
        let asset = tokio::task::spawn_blocking(move || {
            let mut reader = image::ImageReader::new(Cursor::new(STANDARD.decode(inline)?))
                .with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            reader.limits(limits);
            let mut png = Cursor::new(Vec::new());
            reader
                .decode()?
                .write_to(&mut png, image::ImageFormat::Png)?;
            store.retain_asset(png.get_ref().as_slice())
        })
        .await??;
        Ok(NodeReceipt {
            outputs: [(
                "image".into(),
                WorkflowValue::Artifact {
                    asset,
                    kind: "image".into(),
                    format: "image/png".into(),
                    metadata: Default::default(),
                    items: None,
                },
            )]
            .into(),
            job_id,
        })
    }

    fn request(
        &self,
        method: Method,
        segments: &[&str],
        authenticated: bool,
    ) -> Result<RequestBuilder> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("Invalid OpenRouter base path"))?
            .pop_if_empty()
            .extend(segments);
        let mut request = self.client.request(method, url);
        if authenticated && let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        Ok(request)
    }
}

fn model_segments(model: &str) -> Result<[&str; 2]> {
    let (author, slug) = model
        .split_once('/')
        .context("Invalid OpenRouter model ID")?;
    ensure!(
        [author, slug].into_iter().all(|part| !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.' | b':'))),
        "Invalid OpenRouter model ID"
    );
    Ok([author, slug])
}

fn choice(
    model: &ImageCatalogEntry,
    endpoint: &Value,
    tag: &str,
    label: &str,
) -> Result<ModelChoice> {
    let inputs = endpoint["input_modalities"]
        .as_array()
        .context("The endpoint did not declare input modalities")?;
    let outputs = endpoint["output_modalities"]
        .as_array()
        .context("The endpoint did not declare output modalities")?;
    ensure!(
        inputs.iter().any(|item| item["type"] == "text")
            && outputs.iter().any(|item| item["type"] == "image"),
        "This adapter requires a text input and an image output"
    );
    ensure!(
        inputs
            .iter()
            .all(|item| matches!(item["type"].as_str(), Some("text" | "image"))),
        "The image adapter does not define ports for all declared inputs"
    );
    let mut schema = schema("");
    schema.inputs.insert(
        "prompt".into(),
        input("Prompt", value("text", &["text/plain"]), Count::ONE),
    );
    if let Some(image) = inputs.iter().find(|item| item["type"] == "image") {
        let refs = &image["supported_inputs"]["references"];
        let min = refs["min"]
            .as_u64()
            .context("The endpoint did not declare a minimum reference count")?;
        let max = refs["max"]
            .as_u64()
            .context("The endpoint did not declare a maximum reference count")?
            .min(16);
        ensure!(
            min <= max && max != 0,
            "The reference count is incompatible with the image adapter"
        );
        schema.inputs.insert(
            "reference".into(),
            input(
                "Reference images",
                value("image", &["image/png", "image/jpeg", "image/webp"]),
                Count {
                    min: min as u32,
                    max: Some(max as u32),
                },
            ),
        );
    }
    schema.outputs.insert(
        "image".into(),
        output("Image", value("image", &["image/png"])),
    );
    for (key, label, preferred) in [
        ("aspect_ratio", "Aspect ratio", "1:1"),
        ("quality", "Quality", "auto"),
        ("background", "Background", "auto"),
        ("resolution", "Resolution", "1K"),
    ] {
        let capability = &endpoint["supported_parameters"][key];
        if capability["type"] != "enum" {
            continue;
        }
        let values = capability["values"]
            .as_array()
            .with_context(|| format!("The endpoint did not declare values for {label}"))?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let default = values
            .iter()
            .find(|entry| entry.as_str() == preferred)
            .or_else(|| values.first())
            .with_context(|| format!("The endpoint did not declare usable values for {label}"))?
            .clone();
        schema.parameters.insert(
            key.into(),
            Parameter {
                label: label.into(),
                default: default.into(),
                constraint: ParameterConstraint::Choice { values },
            },
        );
    }
    schema.revision = format!(
        "openrouter-images-v1-{:x}",
        Sha256::digest(serde_json::to_vec(&schema)?)
    );
    Ok(ModelChoice {
        label: label.into(),
        operation: Operation::Model {
            connection: "openrouter".into(),
            model: model.id.clone(),
            operation: format!("images/{tag}"),
        },
        schema,
    })
}

async fn response_json(request: RequestBuilder) -> Result<Value> {
    const LIMIT: usize = 64 * 1024 * 1024;
    let mut response = request.send().await.context("OpenRouter request failed")?;
    ensure!(
        response.status().is_success(),
        "OpenRouter returned HTTP {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= LIMIT,
            "OpenRouter response exceeds the workflow size limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}
