//! Plex AI stack adapter for declared reconstruction and material workers.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read as _, Seek as _},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    IncompleteModel, ModelCatalog, ModelChoice, cancellable, input, output, schema, supra,
    turnaround, value,
};
use crate::model_gateway::ModelGateway;
use crate::workflow::{
    AssetRef, Count, NodeInvocation, NodeJobError, NodeReceipt, Operation, WorkflowStore,
    WorkflowValue,
};

const RECONSTRUCT: &str = "/v1/3d/generations";

#[derive(Clone)]
pub struct PlexModels {
    gateway: ModelGateway,
}

impl PlexModels {
    pub fn new(gateway: ModelGateway) -> Self {
        Self { gateway }
    }

    pub async fn catalog(&self) -> Result<ModelCatalog> {
        let response = self
            .gateway
            .models()
            .await
            .map_err(|error| anyhow!(error))?;
        let rows = response["data"]
            .as_array()
            .context("Missing Plex model list")?;
        let mut ids = BTreeMap::new();
        for model in rows.iter().filter_map(|row| row["id"].as_str()) {
            *ids.entry(model).or_insert(0) += 1;
        }
        let mut catalog = ModelCatalog::default();
        for row in rows {
            let model = row["id"].as_str().filter(|id| !id.trim().is_empty());
            let worker = row["worker"].as_str();
            let reason = match (model, worker) {
                (None, _) => "The gateway did not declare a model ID",
                (Some(model), _) if ids[model] != 1 => {
                    "The gateway listed this model ID more than once"
                }
                (_, None) => "The gateway did not declare a worker",
                _ => {
                    if let Some(choice) = choice(row) {
                        catalog.choices.push(choice);
                        continue;
                    }
                    match worker {
                        Some(supra::WORKER | supra::BUNDLE_WORKER) => {
                            "The worker did not declare the aligned observations contract"
                        }
                        Some(supra::PREPARE_WORKER) => {
                            "The worker did not declare the single-view preparation contract"
                        }
                        Some(turnaround::WORKER) => {
                            "The worker did not declare the calibrated views contract"
                        }
                        Some("pixal3d" | "trellis2" | "hunyuan3d-2.1") => {
                            "The worker did not advertise image input and mesh output"
                        }
                        _ => "This worker needs a workflow adapter",
                    }
                }
            };
            let model = model.unwrap_or("Unnamed model");
            let label = worker.map_or_else(|| model.into(), |worker| format!("{model} · {worker}"));
            catalog.incomplete.push(IncompleteModel::new(
                label,
                reason.into(),
                &row["architecture"],
            ));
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
            anyhow::bail!("Expected a Plex worker");
        };
        ensure!(connection == "plex", "Expected a Plex connection");
        let catalog = cancellable(&call.cancel, self.catalog()).await?;
        ensure!(
            catalog
                .choices
                .iter()
                .any(|choice| choice.operation == call.operation && choice.schema == call.schema),
            "Plex capabilities changed. Reload the catalog and review the selected worker."
        );
        let (port, route) = match operation.as_str() {
            "supra-tex/existing-mesh" => ("bundle", supra::ROUTE),
            "pixal3d/calibrated" => ("views", turnaround::ROUTE),
            supra::PREPARE_OPERATION => ("image", supra::PREPARE_ROUTE),
            _ => ("image", RECONSTRUCT),
        };
        let Some([WorkflowValue::Artifact { asset, format, .. }]) =
            call.inputs.get(port).map(Vec::as_slice)
        else {
            anyhow::bail!("Plex requires one {port} asset");
        };
        ensure!(
            call.schema
                .inputs
                .get(port)
                .is_some_and(|input| input.value.formats.contains(format)),
            "Plex requires the selected operation's input format"
        );
        let directory = tempfile::tempdir().context("Creating Plex job staging directory")?;
        let source = directory.path().join("reference");
        let to = source.clone();
        let (store_copy, source_asset) = (store.clone(), asset.clone());
        tokio::task::spawn_blocking(move || {
            store_copy.copy_asset(&source_asset, File::create(to)?)
        })
        .await??;
        ensure!(
            !call.cancel.is_cancelled(),
            "Plex job cancelled before upload"
        );
        let upload = self
            .gateway
            .upload_media(&source, format)
            .await
            .map_err(|error| anyhow!(error))?;
        let result = self
            .run_uploaded(
                store,
                route,
                json!({
                    "model": model, (port): { "asset_id": upload }
                }),
                directory.path(),
                &call,
                asset.hash(),
            )
            .await;
        self.gateway.delete_asset(&upload).await;
        result
    }

    async fn run_uploaded(
        &self,
        store: &WorkflowStore,
        route: &str,
        payload: Value,
        directory: &std::path::Path,
        call: &NodeInvocation,
        reference_hash: &str,
    ) -> Result<NodeReceipt> {
        let cancel = &call.cancel;
        ensure!(
            !cancel.is_cancelled(),
            "Plex job cancelled before submission"
        );
        // Wait for the submission receipt even when cancellation races it, so
        // we have a specific job to stop rather than abandoning remote work.
        let id = self
            .gateway
            .submit(route, payload)
            .await
            .map_err(|error| anyhow!(error))?;
        call.report_job(&id);
        let receipt = self.wait_result(&id, cancel).await;
        let result = async {
            receipt?;
            let target = directory.join("result");
            let prepare = route == supra::PREPARE_ROUTE;
            cancellable(cancel, async {
                self.gateway
                    .download_checked(&id, &target, prepare.then_some(supra::PREPARE_RESULT_MIME))
                    .await
                    .map_err(|e| anyhow!(e))
            })
            .await?;
            let store = store.clone();
            let reference_hash = reference_hash.to_owned();
            let cancel = cancel.clone();
            let outputs = tokio::task::spawn_blocking(move || {
                let mut file = File::open(target)?;
                if prepare {
                    return supra::retain_preparation(&store, file, &reference_hash, &cancel);
                }
                ensure!(
                    !cancel.is_cancelled(),
                    "Plex job cancelled before retaining the mesh"
                );
                validate_glb(&mut file)?;
                let asset = store.retain_asset(file)?;
                Ok([("mesh".into(), mesh_value(asset))].into())
            })
            .await??;
            Ok(NodeReceipt {
                job_id: Some(id.clone()),
                outputs,
            })
        }
        .await;
        result.map_err(|error: anyhow::Error| {
            NodeJobError {
                job_id: id,
                message: format!("{error:#}"),
            }
            .into()
        })
    }

    async fn wait_result(&self, id: &str, cancel: &CancellationToken) -> Result<()> {
        let status = tokio::time::timeout(
            Duration::from_secs(100 * 60),
            cancellable(cancel, async {
                loop {
                    let state = self.gateway.status(id).await.map_err(|e| anyhow!(e))?;
                    match state["status"].as_str() {
                        Some("succeeded") => return Ok(()),
                        Some("failed") => anyhow::bail!("Plex model job failed"),
                        Some("cancelled") => anyhow::bail!("Plex cancelled the job"),
                        Some("queued" | "running") => {
                            tokio::time::sleep(Duration::from_secs(1)).await
                        }
                        _ => anyhow::bail!("Plex returned an unknown job status"),
                    }
                }
            }),
        )
        .await;
        if cancel.is_cancelled() || status.is_err() {
            tokio::time::timeout(Duration::from_secs(20), async {
                self.gateway.cancel(id).await.map_err(|e| anyhow!(e))?;
                loop {
                    let state = self.gateway.status(id).await.map_err(|e| anyhow!(e))?;
                    if matches!(
                        state["status"].as_str(),
                        Some("cancelled" | "succeeded" | "failed")
                    ) {
                        return Ok::<_, anyhow::Error>(());
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            })
            .await
            .context("Could not confirm that the Plex job stopped")??;
        }
        status.context("Plex model job timed out")?
    }
}

pub(super) fn validate_glb(file: &mut File) -> Result<()> {
    file.rewind()?;
    let mut header = [0; 12];
    file.read_exact(&mut header)?;
    let version = u32::from_le_bytes(header[4..8].try_into()?);
    let size = u32::from_le_bytes(header[8..12].try_into()?);
    ensure!(
        &header[..4] == b"glTF"
            && version == 2
            && u64::from(size) == file.metadata()?.len()
            && size >= 20,
        "Plex did not return a complete glTF 2.0 binary"
    );
    file.rewind()?;
    Ok(())
}

pub(super) fn mesh_value(asset: AssetRef) -> WorkflowValue {
    WorkflowValue::Artifact {
        asset,
        kind: "mesh".into(),
        format: "model/gltf-binary".into(),
        metadata: Default::default(),
        items: None,
    }
}

fn has_modality(row: &Value, axis: &str, expected: &[&str]) -> bool {
    row["architecture"][axis].as_array().is_some_and(|values| {
        values
            .iter()
            .any(|value| value.as_str().is_some_and(|name| expected.contains(&name)))
    })
}

fn choice(row: &Value) -> Option<ModelChoice> {
    let model = row["id"].as_str().filter(|id| !id.trim().is_empty())?;
    let worker = row["worker"].as_str()?;
    if worker == supra::PREPARE_WORKER
        && row["media"]["endpoint"] == supra::PREPARE_ROUTE
        && row["media"]["result"] == supra::PREPARE_RESULT_MIME
        && has_modality(row, "input_modalities", &["image"])
        && has_modality(row, "output_modalities", &["3d", "mesh"])
        && has_modality(row, "output_modalities", &["aligned_materials"])
    {
        let mut schema = schema("plex-supra-prepare-v1");
        schema.inputs.insert(
            "image".into(),
            input(
                "Reference image",
                value("image", &["image/png", "image/jpeg", "image/webp"]),
                Count::ONE,
            ),
        );
        schema.outputs.insert(
            "mesh".into(),
            output("Reconstructed mesh", value("mesh", &["model/gltf-binary"])),
        );
        schema.outputs.insert(
            "bundle".into(),
            output("Aligned observations", supra::bundle_spec()),
        );
        return Some(ModelChoice {
            label: format!("{model} · Plex"),
            operation: Operation::Model {
                connection: "plex".into(),
                model: model.into(),
                operation: supra::PREPARE_OPERATION.into(),
            },
            schema,
        });
    }
    if matches!(worker, supra::WORKER | supra::BUNDLE_WORKER)
        && row["media"]["endpoint"] == supra::ROUTE
        && row["media"]["bundle"] == supra::BUNDLE_MIME
        && has_modality(row, "input_modalities", &["aligned_materials"])
        && has_modality(row, "output_modalities", &["3d", "mesh"])
    {
        let mut schema = schema("plex-supra-existing-mesh-v1");
        schema.inputs.insert(
            "bundle".into(),
            input("Aligned observations", supra::bundle_spec(), Count::ONE),
        );
        schema.outputs.insert(
            "mesh".into(),
            output("PBR mesh", value("mesh", &["model/gltf-binary"])),
        );
        return Some(ModelChoice {
            label: format!("{model} · Plex"),
            operation: Operation::Model {
                connection: "plex".into(),
                model: model.into(),
                operation: "supra-tex/existing-mesh".into(),
            },
            schema,
        });
    }
    if worker == turnaround::WORKER
        && row["media"]["endpoint"] == turnaround::ROUTE
        && row["media"]["views"] == turnaround::BUNDLE_MIME
        && has_modality(row, "input_modalities", &["calibrated_views"])
        && has_modality(row, "output_modalities", &["3d", "mesh"])
    {
        let mut schema = schema("plex-pixal3d-calibrated-v1");
        schema.inputs.insert(
            "views".into(),
            input("Calibrated views", turnaround::bundle_spec(), Count::ONE),
        );
        schema.outputs.insert(
            "mesh".into(),
            output("Mesh", value("mesh", &["model/gltf-binary"])),
        );
        return Some(ModelChoice {
            label: format!("{model} · Plex"),
            operation: Operation::Model {
                connection: "plex".into(),
                model: model.into(),
                operation: "pixal3d/calibrated".into(),
            },
            schema,
        });
    }
    if !matches!(worker, "pixal3d" | "trellis2" | "hunyuan3d-2.1")
        || !has_modality(row, "input_modalities", &["image"])
        || !has_modality(row, "output_modalities", &["3d", "mesh"])
    {
        return None;
    }
    let mut schema = schema(format!("plex-single-image-v1-{worker}"));
    schema.inputs.insert(
        "image".into(),
        input(
            "Reference image",
            value("image", &["image/png", "image/jpeg", "image/webp"]),
            Count::ONE,
        ),
    );
    schema.outputs.insert(
        "mesh".into(),
        output("Mesh", value("mesh", &["model/gltf-binary"])),
    );
    Some(ModelChoice {
        label: format!("{model} · Plex"),
        operation: Operation::Model {
            connection: "plex".into(),
            model: model.into(),
            operation: format!("{worker}/single-image"),
        },
        schema,
    })
}
