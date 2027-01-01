//! Execute a validated graph against an adapter and checkpoint each attempt.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::config::write_json_atomic;

use super::{
    AssetRef, Count, Link, LinkState, NodeId, Operation, OperationSchema, PortId, RunPlan,
    ValueSpec, Workflow, WorkflowStore, store::valid_id,
};

const RUN_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkflowValue {
    Text {
        text: String,
    },
    Artifact {
        asset: AssetRef,
        kind: String,
        format: String,
        #[serde(default)]
        metadata: BTreeMap<String, Value>,
        #[serde(default)]
        items: Option<u32>,
    },
}

impl WorkflowValue {
    pub fn spec(&self) -> ValueSpec {
        match self {
            Self::Text { .. } => ValueSpec {
                kind: "text".into(),
                formats: ["text/plain".into()].into(),
                metadata: Default::default(),
                items: None,
            },
            Self::Artifact {
                kind,
                format,
                metadata,
                items,
                ..
            } => ValueSpec {
                kind: kind.clone(),
                formats: [format.clone()].into(),
                metadata: metadata.keys().cloned().collect(),
                items: items.map(|count| Count {
                    min: count,
                    max: Some(count),
                }),
            },
        }
    }
}

pub type NodeInputs = BTreeMap<PortId, Vec<WorkflowValue>>;
pub type NodeOutputs = BTreeMap<PortId, WorkflowValue>;

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub workflow_id: String,
    pub document: Workflow,
    pub target: NodeId,
    /// Input nodes can supply entered text or a previously retained file.
    pub inputs: BTreeMap<NodeId, NodeOutputs>,
}

#[derive(Clone, Copy)]
pub struct RunControl<'a> {
    pub cancel: &'a CancellationToken,
    /// Optional UI notification. Only durable checkpoints are published.
    pub updates: Option<&'a tokio::sync::watch::Sender<Option<Arc<RunManifest>>>>,
}

impl<'a> From<&'a CancellationToken> for RunControl<'a> {
    fn from(cancel: &'a CancellationToken) -> Self {
        Self {
            cancel,
            updates: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NodeInvocation {
    pub id: NodeId,
    pub operation: Operation,
    pub schema: OperationSchema,
    pub parameters: BTreeMap<String, Value>,
    pub inputs: NodeInputs,
    /// Adapters use this token to cancel remote work and await confirmation.
    pub cancel: CancellationToken,
    pub(crate) job_updates: Option<tokio::sync::mpsc::Sender<String>>,
}

impl NodeInvocation {
    pub(crate) fn report_job(&self, job_id: &str) {
        if let Some(updates) = &self.job_updates {
            let _ = updates.try_send(job_id.to_owned());
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NodeReceipt {
    pub outputs: NodeOutputs,
    pub job_id: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct NodeJobError {
    pub job_id: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Blocked,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRun {
    pub status: RunStatus,
    pub inputs: NodeInputs,
    pub parameters: BTreeMap<String, Value>,
    pub outputs: NodeOutputs,
    pub job_id: Option<String>,
    pub error: Option<String>,
    pub reused_from: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunManifest {
    version: u32,
    pub id: String,
    pub workflow_id: String,
    pub target: NodeId,
    pub status: RunStatus,
    pub retry_of: Option<String>,
    pub document: Workflow,
    pub source_values: BTreeMap<NodeId, NodeOutputs>,
    pub nodes: BTreeMap<NodeId, NodeRun>,
}

impl RunManifest {
    /// The output delivered through this edge during the recorded attempt.
    pub fn value_for_link(&self, link: &Link) -> Option<&WorkflowValue> {
        let value = self
            .nodes
            .get(&link.from.node)?
            .outputs
            .get(&link.from.port)?;
        let inputs = self.nodes.get(&link.to.node)?.inputs.get(&link.to.port)?;
        let position = self
            .document
            .links
            .iter()
            .zip(self.document.link_states())
            .filter(|(saved, state)| saved.to == link.to && *state == LinkState::Active)
            .position(|(saved, _)| saved == link)?;
        inputs.get(position).filter(|resolved| *resolved == value)
    }
}

impl WorkflowStore {
    /// Invoke a validated workflow. The adapter is responsible for stopping
    /// its external jobs when it receives cancellation. Awaiting its cleanup
    /// before checkpointing prevents retries from racing a cancelled job.
    pub async fn run<'a, F, Fut>(
        &self,
        request: RunRequest,
        control: impl Into<RunControl<'a>>,
        invoke: F,
    ) -> Result<RunManifest>
    where
        F: FnMut(NodeInvocation) -> Fut,
        Fut: Future<Output = Result<NodeReceipt>>,
    {
        self.execute(request, None, control.into(), invoke).await
    }

    /// Make a new attempt using the previous document and successful node
    /// receipts. Missing or changed retained assets reject the retry before
    /// dispatching a job.
    pub async fn retry<'a, F, Fut>(
        &self,
        workflow_id: &str,
        id: &str,
        control: impl Into<RunControl<'a>>,
        invoke: F,
    ) -> Result<RunManifest>
    where
        F: FnMut(NodeInvocation) -> Fut,
        Fut: Future<Output = Result<NodeReceipt>>,
    {
        let earlier = self.load_run(workflow_id, id).await?;
        ensure!(
            matches!(earlier.status, RunStatus::Failed | RunStatus::Cancelled),
            "Only failed or cancelled workflow runs can be retried"
        );
        let request = RunRequest {
            workflow_id: workflow_id.into(),
            document: earlier.document.clone(),
            target: earlier.target.clone(),
            inputs: earlier.source_values.clone(),
        };
        self.execute(request, Some(earlier), control.into(), invoke)
            .await
    }

    pub async fn load_run(&self, workflow_id: &str, id: &str) -> Result<RunManifest> {
        let path = self.run_path(workflow_id, id)?;
        let bytes = tokio::fs::read(path).await?;
        let run: RunManifest = serde_json::from_slice(&bytes)?;
        ensure!(
            run.version == RUN_VERSION && run.id == id && run.workflow_id == workflow_id,
            "Invalid workflow run document"
        );
        run.document.validate_document()?;
        Ok(run)
    }

    /// Enumerate stored attempts, newest checkpoint first.
    pub async fn list_runs(&self, workflow_id: &str) -> Result<Vec<String>> {
        let directory = self.run_directory(workflow_id)?;
        let mut entries = match tokio::fs::read_dir(directory).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut runs = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            if entry.file_type().await?.is_file()
                && let Some(id) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.strip_suffix(".json"))
                && valid_id(id)
            {
                runs.push((entry.metadata().await?.modified().ok(), id.to_owned()));
            }
        }
        runs.sort_unstable_by(|a, b| b.cmp(a));
        Ok(runs.into_iter().map(|(_, id)| id).collect())
    }

    async fn execute<F, Fut>(
        &self,
        request: RunRequest,
        earlier: Option<RunManifest>,
        control: RunControl<'_>,
        mut invoke: F,
    ) -> Result<RunManifest>
    where
        F: FnMut(NodeInvocation) -> Fut,
        Fut: Future<Output = Result<NodeReceipt>>,
    {
        ensure!(valid_id(&request.workflow_id), "Invalid workflow ID");
        request.document.validate_document()?;
        let plan = request.document.plan(&request.target).map_err(|issues| {
            let message = issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            anyhow!("Workflow validation failed:\n{message}")
        })?;
        let mut supplied = request.inputs;
        let source_values = plan
            .order
            .iter()
            .filter_map(|id| {
                let node = &request.document.nodes[id];
                (node.operation == Operation::Input).then(|| {
                    (
                        id.clone(),
                        supplied
                            .remove(id)
                            .unwrap_or_else(|| node.input_values.clone()),
                    )
                })
            })
            .collect();
        let mut run = RunManifest {
            version: RUN_VERSION,
            id: format!("{:032x}", rand::random::<u128>()),
            workflow_id: request.workflow_id,
            target: request.target,
            status: RunStatus::Running,
            retry_of: earlier.as_ref().map(|prior| prior.id.clone()),
            document: request.document,
            source_values,
            nodes: BTreeMap::new(),
        };
        self.prepare_run(&plan, &mut run, earlier.as_ref()).await?;
        self.checkpoint(&run, control.updates).await?;

        let cancel = control.cancel;
        for id in &plan.order {
            if run.nodes[id].status == RunStatus::Succeeded {
                continue;
            }
            if cancel.is_cancelled() {
                run.nodes
                    .get_mut(id)
                    .context("Missing planned node")?
                    .status = RunStatus::Cancelled;
                continue;
            }
            let inputs = match run.resolve_inputs(id, &plan) {
                Ok(inputs) => inputs,
                Err(error) => {
                    run.nodes
                        .get_mut(id)
                        .context("Missing planned node")?
                        .fail(RunStatus::Blocked, error);
                    continue;
                }
            };
            let node = &run.document.nodes[id];
            let (job_updates, mut jobs) = tokio::sync::mpsc::channel(1);
            let invocation_cancel = cancel.child_token();
            let invocation = NodeInvocation {
                id: id.clone(),
                operation: node.operation.clone(),
                schema: node.schema.clone(),
                parameters: run.nodes[id].parameters.clone(),
                inputs: inputs.clone(),
                cancel: invocation_cancel.clone(),
                job_updates: Some(job_updates),
            };
            let record = run.nodes.get_mut(id).context("Missing planned node")?;
            record.status = RunStatus::Running;
            record.inputs = inputs;
            self.checkpoint(&run, control.updates).await?;

            let result = match invocation.operation {
                Operation::Input => Ok(NodeReceipt {
                    outputs: run.source_values.get(id).cloned().unwrap_or_default(),
                    job_id: None,
                }),
                Operation::Output | Operation::Template => pass_through(invocation),
                _ => {
                    let execution = invoke(invocation);
                    tokio::pin!(execution);
                    tokio::select! {
                        biased;
                        job = jobs.recv() => {
                            if let Some(id_on_gateway) = job {
                                run.nodes.get_mut(id).context("Missing planned node")?.job_id =
                                    Some(id_on_gateway);
                                if let Err(error) = self.checkpoint(&run, control.updates).await {
                                    invocation_cancel.cancel();
                                    let _ = execution.await;
                                    return Err(error);
                                }
                            }
                            execution.await
                        }
                        result = &mut execution => result,
                    }
                }
            };
            let record = run.nodes.get_mut(id).context("Missing planned node")?;
            if record.job_id.is_none() {
                record.job_id = jobs.try_recv().ok();
            }
            match result {
                Ok(receipt) => {
                    record.job_id = receipt.job_id.or_else(|| record.job_id.take());
                    match self.validate_outputs(&node.schema, &receipt.outputs).await {
                        _ if cancel.is_cancelled() => {
                            record.fail(RunStatus::Cancelled, anyhow!("Workflow cancelled"));
                        }
                        Ok(()) => {
                            record.outputs = receipt.outputs;
                            record.status = RunStatus::Succeeded;
                        }
                        Err(error) => record.fail(RunStatus::Failed, error),
                    }
                }
                Err(error) => {
                    record.job_id = error
                        .downcast_ref::<NodeJobError>()
                        .map(|failure| failure.job_id.clone())
                        .or_else(|| record.job_id.take());
                    let status = if cancel.is_cancelled() {
                        RunStatus::Cancelled
                    } else {
                        RunStatus::Failed
                    };
                    record.fail(status, error);
                }
            }
            self.checkpoint(&run, control.updates).await?;
        }
        run.status = if run.nodes[&run.target].status == RunStatus::Succeeded {
            RunStatus::Succeeded
        } else if cancel.is_cancelled() {
            RunStatus::Cancelled
        } else {
            RunStatus::Failed
        };
        self.checkpoint(&run, control.updates).await?;
        Ok(run)
    }

    async fn prepare_run(
        &self,
        plan: &RunPlan,
        run: &mut RunManifest,
        prior: Option<&RunManifest>,
    ) -> Result<()> {
        for id in &plan.order {
            let node = &run.document.nodes[id];
            if let Some(prior) = prior
                && let Some(previous) = prior.nodes.get(id)
                && previous.status == RunStatus::Succeeded
            {
                self.validate_outputs(&node.schema, &previous.outputs)
                    .await
                    .with_context(|| format!("reusing workflow node {id}"))?;
                let mut reused = previous.clone();
                reused.reused_from = Some(prior.id.clone());
                run.nodes.insert(id.clone(), reused);
                continue;
            }
            if node.operation == Operation::Input {
                let empty = NodeOutputs::new();
                self.validate_outputs(&node.schema, run.source_values.get(id).unwrap_or(&empty))
                    .await
                    .with_context(|| format!("checking workflow input {id}"))?;
            }
            let parameters = node
                .schema
                .parameters
                .iter()
                .map(|(name, parameter)| {
                    let value = node.parameters.get(name).unwrap_or(&parameter.default);
                    (name.clone(), value.clone())
                })
                .collect();
            run.nodes.insert(
                id.clone(),
                NodeRun {
                    status: RunStatus::Queued,
                    inputs: BTreeMap::new(),
                    parameters,
                    outputs: BTreeMap::new(),
                    job_id: None,
                    error: None,
                    reused_from: None,
                },
            );
        }
        Ok(())
    }

    async fn validate_outputs(
        &self,
        schema: &OperationSchema,
        outputs: &NodeOutputs,
    ) -> Result<()> {
        for (port, contract) in &schema.outputs {
            let value = outputs
                .get(port)
                .with_context(|| format!("Missing output {port}"))?;
            contract
                .value
                .accepts(&value.spec())
                .with_context(|| format!("Invalid output {port}"))?;
            if let WorkflowValue::Artifact { asset, .. } = value {
                let asset = asset.clone();
                let store = self.clone();
                tokio::task::spawn_blocking(move || store.copy_asset(&asset, std::io::sink()))
                    .await??;
            }
        }
        ensure!(
            outputs.keys().all(|port| schema.outputs.contains_key(port)),
            "Adapter returned an undeclared output port"
        );
        Ok(())
    }

    async fn checkpoint(
        &self,
        run: &RunManifest,
        updates: Option<&tokio::sync::watch::Sender<Option<Arc<RunManifest>>>>,
    ) -> Result<()> {
        let path = self.run_path(&run.workflow_id, &run.id)?;
        let snapshot = Arc::new(run.clone());
        let writing = Arc::clone(&snapshot);
        tokio::task::spawn_blocking(move || {
            write_json_atomic(&path, &serde_json::to_value(writing.as_ref())?, true)
        })
        .await??;
        if let Some(updates) = updates {
            updates.send_replace(Some(snapshot));
        }
        Ok(())
    }

    fn run_path(&self, workflow_id: &str, id: &str) -> Result<std::path::PathBuf> {
        ensure!(valid_id(id), "Invalid workflow run ID");
        Ok(self.run_directory(workflow_id)?.join(format!("{id}.json")))
    }

    fn run_directory(&self, workflow_id: &str) -> Result<std::path::PathBuf> {
        ensure!(valid_id(workflow_id), "Invalid workflow ID");
        Ok(self.directory.join("runs").join(workflow_id))
    }
}

impl RunManifest {
    fn resolve_inputs(&self, id: &str, plan: &RunPlan) -> Result<NodeInputs> {
        let node = &self.document.nodes[id];
        let mut inputs = NodeInputs::new();
        for link in plan.links.iter().filter(|link| link.to.node == id) {
            let output = self
                .nodes
                .get(&link.from.node)
                .and_then(|source| source.outputs.get(&link.from.port))
                .with_context(|| {
                    format!(
                        "Upstream output {}/{} is unavailable",
                        link.from.node, link.from.port
                    )
                })?;
            node.schema.inputs[&link.to.port]
                .value
                .accepts(&output.spec())
                .with_context(|| format!("Invalid resolved input {}", link.to.port))?;
            inputs
                .entry(link.to.port.clone())
                .or_default()
                .push(output.clone());
        }
        for (port, prompt) in &node.prompts {
            let text = prompt.resolve(|endpoint| {
                match self
                    .nodes
                    .get(&endpoint.node)?
                    .outputs
                    .get(&endpoint.port)?
                {
                    WorkflowValue::Text { text } => Some(text.clone()),
                    WorkflowValue::Artifact { .. } => None,
                }
            })?;
            let value = WorkflowValue::Text { text };
            node.schema.inputs[port]
                .value
                .accepts(&value.spec())
                .with_context(|| format!("Invalid resolved prompt {port}"))?;
            inputs.insert(port.clone(), vec![value]);
        }
        Ok(inputs)
    }
}

impl NodeRun {
    fn fail(&mut self, status: RunStatus, error: anyhow::Error) {
        self.status = status;
        self.error = Some(format!("{error:#}"));
    }
}

fn pass_through(mut invocation: NodeInvocation) -> Result<NodeReceipt> {
    let mut outputs = BTreeMap::new();
    for port in invocation.schema.outputs.keys() {
        let mut values = invocation
            .inputs
            .remove(port)
            .with_context(|| format!("No input for output {port}"))?;
        ensure!(
            values.len() == 1,
            "Output {port} requires exactly one value"
        );
        outputs.insert(port.clone(), values.remove(0));
    }
    Ok(NodeReceipt {
        outputs,
        job_id: None,
    })
}
