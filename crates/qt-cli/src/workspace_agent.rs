//! Restricted NDJSON tool worker used by an SSH-hosted qt workspace.
//!
//! This process intentionally has no `Runtime`: it does not load providers,
//! credentials, extensions, sessions, or conversations.  It owns only a
//! workspace-confined native tool registry and the host-local project index.

use std::io::{self, BufRead, Read as _, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};

use qt_core::config::AgentHome;
use qt_core::ssh::{WORKER_PROTOCOL, WorkerFrame, WorkerRequest};
use qt_core::tools::{ProgressFn, ToolContext, ToolRegistry};
use qt_index::{BackgroundService, IndexManager, ServiceOptions, index_tools};
use tokio_util::sync::CancellationToken;

const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Run until the controlling SSH channel closes. Stdout is exclusively the
/// NDJSON protocol, so diagnostics are deliberately not printed here.
pub fn run(cwd: &Path, home: &AgentHome) -> i32 {
    let manager = Arc::new(IndexManager::new(home.root()));
    let mut options = ServiceOptions::in_agent_home(cwd, home.root());
    options.compile_commands_output = options.state_directory.join("compile_commands.json");
    manager.insert(Arc::new(BackgroundService::new(options)));
    if manager.start(cwd).is_err() {
        return 1;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return 1;
    };

    let mut tools = ToolRegistry::coding();
    for tool in index_tools(manager, |_| true) {
        tools = tools.with(tool);
    }

    let stdout = Arc::new(Mutex::new(io::stdout()));
    if write_frame(
        &stdout,
        &WorkerFrame::Ready {
            protocol: WORKER_PROTOCOL,
            tools: tools.specs(),
        },
    )
    .is_err()
    {
        return 1;
    }

    let cancellation = CancellationToken::new();
    let (requests, receiver) = std::sync::mpsc::sync_channel(1);
    let reader_cancellation = cancellation.clone();
    std::thread::spawn(move || read_requests(requests, reader_cancellation));
    while let Ok(line) = receiver.recv() {
        let Ok(request) = serde_json::from_slice::<WorkerRequest>(&line) else {
            // A malformed client frame has no safe request id to answer.
            continue;
        };
        let id = request.id;
        let progress_stdout = stdout.clone();
        let progress_cancellation = cancellation.clone();
        let progress: ProgressFn = Arc::new(move |output| {
            if write_frame(&progress_stdout, &WorkerFrame::Progress { id, output }).is_err() {
                progress_cancellation.cancel();
            }
        });
        let context = ToolContext::new(cwd)
            .with_cancel(cancellation.child_token())
            .with_progress(progress);
        let output = runtime.block_on(tools.execute(&request.tool, request.arguments, context));
        if write_frame(&stdout, &WorkerFrame::Result { id, output }).is_err() {
            cancellation.cancel();
            return 1;
        }
    }
    0
}

/// Reads one bounded request ahead while a synchronous tool call runs. EOF
/// cancels the active call when its owning SSH channel disappears.
fn read_requests(sender: std::sync::mpsc::SyncSender<Vec<u8>>, cancellation: CancellationToken) {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    loop {
        let mut line = Vec::new();
        let result = reader
            .by_ref()
            .take((MAX_FRAME_BYTES + 1) as u64)
            .read_until(b'\n', &mut line);
        let Ok(read) = result else { break };
        if read == 0 {
            break;
        }
        if line.len() > MAX_FRAME_BYTES {
            if line.last() != Some(&b'\n') {
                discard_line(&mut reader);
            }
            continue;
        }
        if sender.send(line).is_err() {
            return;
        }
    }
    cancellation.cancel();
}

fn discard_line(reader: &mut impl BufRead) {
    loop {
        let Ok(bytes) = reader.fill_buf() else { return };
        let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') else {
            let len = bytes.len();
            if len == 0 {
                return;
            }
            reader.consume(len);
            continue;
        };
        reader.consume(newline + 1);
        return;
    }
}

fn write_frame(stdout: &Mutex<io::Stdout>, frame: &WorkerFrame) -> io::Result<()> {
    let encoded = serde_json::to_vec(frame).map_err(io::Error::other)?;
    if encoded.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "worker frame too large",
        ));
    }
    let mut stdout = stdout
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    stdout.write_all(&encoded)?;
    stdout.write_all(b"\n")?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_exposes_native_and_index_tools_only() {
        let manager = Arc::new(IndexManager::new("/tmp/qt-worker-test"));
        let mut tools = ToolRegistry::coding();
        for tool in index_tools(manager, |_| true) {
            tools = tools.with(tool);
        }
        let names = tools.names();
        assert!(names.contains(&"read"));
        assert!(names.contains(&"index"));
        assert!(names.contains(&"search_index"));
        assert!(!names.contains(&"web_fetch"));
        assert!(!names.contains(&"clipboard"));
    }
}
