//! A versioned stdio protocol for a qt worker running inside one SSH channel.

use std::sync::RwLock;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use russh::{Channel, ChannelMsg, client};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::{Mutex, OwnedSemaphorePermit};
use tokio_util::sync::CancellationToken;

use crate::provider::ToolSpec;
use crate::tools::{ProgressFn, ToolOutput};

use super::{SshConnection, SshWorkspace, shell_quote};

pub const WORKER_PROTOCOL: u32 = 1;
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const PROBE_AGAIN: Duration = Duration::from_secs(60);
const TOOL_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Serialize, Deserialize)]
pub struct WorkerRequest {
    pub id: u64,
    pub tool: String,
    pub arguments: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerFrame {
    Ready { protocol: u32, tools: Vec<ToolSpec> },
    Unavailable,
    Progress { id: u64, output: String },
    Result { id: u64, output: ToolOutput },
}

#[derive(Default)]
pub(super) struct WorkerSlot {
    state: Mutex<WorkerState>,
    specs: RwLock<Vec<ToolSpec>>,
}

#[derive(Default)]
enum WorkerState {
    #[default]
    Unknown,
    Unavailable(Instant),
    Ready(Box<Worker>),
}

struct Worker {
    channel: Option<Channel<client::Msg>>,
    received: Vec<u8>,
    runtime: Handle,
    _channel: OwnedSemaphorePermit,
    next_id: u64,
}

impl SshWorkspace {
    /// Discover and start the host's worker once for this workspace.
    pub async fn prepare_worker(&self) -> Result<()> {
        if self
            .worker
            .specs
            .read()
            .expect("worker specs lock")
            .is_empty()
        {
            let mut state = self.worker.state.lock().await;
            self.ensure_worker(&mut state).await?;
        }
        Ok(())
    }

    pub fn worker_specs(&self) -> Vec<ToolSpec> {
        self.worker.specs.read().expect("worker specs lock").clone()
    }

    /// Return None only before dispatch when the host or worker lacks the
    /// requested tool. A lost tool response is an error, never a retry.
    pub async fn run_worker_tool(
        &self,
        name: &str,
        args: Value,
        cancel: &CancellationToken,
        progress: Option<ProgressFn>,
    ) -> Result<Option<ToolOutput>> {
        self.run_worker_tool_checked(name, args, cancel, progress, None)
            .await
    }

    /// Like [`Self::run_worker_tool`], but revalidates an approved review
    /// immediately before sending the worker request.
    pub(crate) async fn run_worker_tool_checked(
        &self,
        name: &str,
        args: Value,
        cancel: &CancellationToken,
        progress: Option<ProgressFn>,
        approval: Option<&crate::decisions::Approval>,
    ) -> Result<Option<ToolOutput>> {
        let mut state = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("Remote qt tool cancelled"),
            guard = self.worker.state.lock() => guard,
        };
        let ready = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("Remote qt tool cancelled"),
            result = self.ensure_worker(&mut state) => result,
        };
        if let Err(error) = ready {
            tracing::debug!("Could not start remote qt, using direct SSH: {error:#}");
            *state = WorkerState::Unavailable(Instant::now());
            self.worker
                .specs
                .write()
                .expect("worker specs lock")
                .clear();
            return Ok(None);
        }
        if !matches!(*state, WorkerState::Ready(_)) {
            return Ok(None);
        }
        if !self
            .worker
            .specs
            .read()
            .expect("worker specs lock")
            .iter()
            .any(|spec| spec.name == name)
        {
            return Ok(None);
        }
        if let Some(approval) = approval {
            approval.recheck()?;
        }
        // Keep the live channel outside the slot while awaiting the reply.
        // Dropping this future also closes the in-flight channel.
        let WorkerState::Ready(mut worker) = std::mem::take(&mut *state) else {
            unreachable!("worker state checked under the same lock");
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(anyhow!("Remote qt tool cancelled")),
            result = tokio::time::timeout(TOOL_TIMEOUT, worker.call(name, args, progress)) => {
                result.context("Remote qt tool timed out").and_then(|output| output)
            }
        };
        if result.is_ok() {
            *state = WorkerState::Ready(worker);
        } else {
            self.worker
                .specs
                .write()
                .expect("worker specs lock")
                .clear();
        }
        result.map(Some)
    }

    async fn ensure_worker(&self, state: &mut WorkerState) -> Result<()> {
        match state {
            WorkerState::Ready(_) => return Ok(()),
            WorkerState::Unavailable(checked) if checked.elapsed() < PROBE_AGAIN => return Ok(()),
            _ => {}
        }
        let started = tokio::time::timeout(
            PROBE_TIMEOUT,
            Worker::start(&self.connection, &self.project.folder),
        )
        .await
        .context("Starting the remote qt worker timed out")??;
        if let Some((worker, tools)) = started {
            *self.worker.specs.write().expect("worker specs lock") = tools;
            *state = WorkerState::Ready(Box::new(worker));
        } else {
            self.worker
                .specs
                .write()
                .expect("worker specs lock")
                .clear();
            *state = WorkerState::Unavailable(Instant::now());
        }
        Ok(())
    }
}

impl Worker {
    async fn start(
        connection: &SshConnection,
        folder: &str,
    ) -> Result<Option<(Self, Vec<ToolSpec>)>> {
        let (channel, permit) = connection.channel().await?;
        let command = format!(
            r#"cd {} || exit $?
if command -v qt-cli >/dev/null 2>&1; then
    qt_agent=qt-cli
elif [ -x "$HOME/.local/bin/qt-cli" ]; then
    qt_agent="$HOME/.local/bin/qt-cli"
elif [ -x "$HOME/.cargo/bin/qt-cli" ]; then
    qt_agent="$HOME/.cargo/bin/qt-cli"
else
    qt_agent=
fi
if [ -n "$qt_agent" ] && "$qt_agent" --help 2>&1 | grep -Fq workspace-agent; then
    exec "$qt_agent" workspace-agent
fi
printf '%s\n' '{{"type":"unavailable"}}'"#,
            shell_quote(folder)
        );
        channel.exec(true, command.as_bytes()).await?;
        let mut worker = Self {
            channel: Some(channel),
            received: Vec::new(),
            runtime: Handle::current(),
            _channel: permit,
            next_id: 0,
        };
        match worker
            .read_frame()
            .await
            .context("reading the remote qt worker handshake")?
        {
            WorkerFrame::Ready {
                protocol: WORKER_PROTOCOL,
                tools,
            } => Ok(Some((worker, tools))),
            WorkerFrame::Ready { .. } | WorkerFrame::Unavailable => Ok(None),
            _ => bail!("Remote qt worker returned an invalid handshake"),
        }
    }

    async fn call(
        &mut self,
        name: &str,
        args: Value,
        progress: Option<ProgressFn>,
    ) -> Result<ToolOutput> {
        self.next_id += 1;
        let id = self.next_id;
        let request = WorkerRequest {
            id,
            tool: name.into(),
            arguments: args,
        };
        let mut bytes = serde_json::to_vec(&request)?;
        ensure!(
            bytes.len() < MAX_FRAME_BYTES,
            "Remote qt tool request exceeds the frame limit"
        );
        bytes.push(b'\n');
        self.channel
            .as_ref()
            .expect("worker channel")
            .data_bytes(bytes)
            .await
            .context("sending the remote qt tool request")?;
        loop {
            match self
                .read_frame()
                .await
                .context("waiting for the remote qt tool result")?
            {
                WorkerFrame::Progress {
                    id: response_id,
                    output,
                } if response_id == id => {
                    if let Some(progress) = &progress {
                        progress(output);
                    }
                }
                WorkerFrame::Result {
                    id: response_id,
                    output,
                } if response_id == id => return Ok(output),
                _ => bail!("Remote qt worker returned an unexpected tool reply"),
            }
        }
    }

    async fn read_frame(&mut self) -> Result<WorkerFrame> {
        let mut scanned = 0;
        loop {
            if let Some(offset) = self.received[scanned..]
                .iter()
                .position(|&byte| byte == b'\n')
            {
                let newline = scanned + offset;
                let frame = serde_json::from_slice(&self.received[..newline])?;
                self.received.drain(..=newline);
                return Ok(frame);
            }
            scanned = self.received.len();
            let channel = self.channel.as_mut().expect("worker channel");
            match channel.wait().await {
                Some(ChannelMsg::Data { data }) => {
                    ensure!(
                        self.received.len() + data.len() <= MAX_FRAME_BYTES,
                        "Remote qt reply exceeds the frame limit"
                    );
                    self.received.extend_from_slice(&data);
                }
                Some(ChannelMsg::Failure) => bail!("The SSH host rejected the qt worker command"),
                Some(ChannelMsg::Close | ChannelMsg::Eof) | None => {
                    bail!("Remote qt worker disconnected")
                }
                _ => {}
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(channel) = self.channel.take() {
            drop(self.runtime.spawn(async move {
                let _ = channel.eof().await;
                let _ = channel.close().await;
            }));
        }
    }
}
