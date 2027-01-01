//! Bounded rust-analyzer requests for the project editor.
//!
//! This module deliberately starts a short-lived server per operation.  That
//! makes editor requests independent, ensures an unavailable or wedged server
//! cannot outlive a UI action, and lets every request include the current
//! unsaved text of all open Rust buffers.  Callers must run these synchronous
//! functions away from their UI thread.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use thiserror::Error;
use url::Url;

/// Maximum number of locations returned for one editor navigation request.
pub const MAX_LSP_RESULTS: usize = 200;
/// Maximum time spent waiting for any individual rust-analyzer response.
pub const LSP_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Upper bound for all initialize, document-open, and query work together.
pub const LSP_TOTAL_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 8 * 1024;
/// Aggregate size of the open documents submitted for one request.
pub const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of open documents submitted for one request.
pub const MAX_SNAPSHOT_DOCUMENTS: usize = 64;

/// A text snapshot that is open in the editor. `path` may be relative to the
/// project root; absolute paths are also accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspDocument {
    pub path: PathBuf,
    pub text: String,
}

/// An LSP position. `character` is a UTF-16 code-unit offset, as required by
/// the Language Server Protocol (not a Rust byte or scalar offset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspPosition {
    pub line: u32,
    pub character: u32,
}

/// An LSP half-open range using UTF-16 positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspRange {
    pub start: LspPosition,
    pub end: LspPosition,
}

/// Convert a Unicode-scalar offset in `text` to an LSP UTF-16 position.
pub fn scalar_position(text: &str, offset: usize) -> Option<LspPosition> {
    let mut line = 0;
    let mut character = 0;
    let mut chars = text.chars().peekable();
    for _ in 0..offset {
        let ch = chars.next()?;
        if ch == '\n' {
            line += 1;
            character = 0;
        } else if ch != '\r' || chars.peek() != Some(&'\n') {
            character += ch.len_utf16() as u32;
        }
    }
    Some(LspPosition { line, character })
}

/// Convert an LSP UTF-16 range to Unicode-scalar offsets in `text`.
pub fn scalar_span(text: &str, range: LspRange) -> Option<[usize; 2]> {
    fn offset(text: &str, target: LspPosition) -> Option<usize> {
        let mut line = 0;
        let mut units = 0;
        let mut scalar = 0;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if line == target.line && units == target.character {
                return Some(scalar);
            }
            if ch == '\n' {
                if line == target.line {
                    return (units == target.character).then_some(scalar);
                }
                line += 1;
                units = 0;
            } else if (ch != '\r' || chars.peek() != Some(&'\n')) && line == target.line {
                let next = units + ch.len_utf16() as u32;
                if target.character < next {
                    return None;
                }
                units = next;
            }
            scalar += 1;
        }
        (line == target.line && units == target.character).then_some(scalar)
    }
    let start = offset(text, range.start)?;
    let end = offset(text, range.end)?;
    (start <= end).then_some([start, end])
}

/// A semantic navigation result returned by rust-analyzer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspLocation {
    /// Absolute source path, decoded from the server's `file:` URI.
    pub path: PathBuf,
    pub range: LspRange,
}

/// Errors from a bounded rust-analyzer operation.
#[derive(Debug, Error)]
pub enum RustAnalyzerError {
    #[error("rust-analyzer is unavailable: {0}")]
    Unavailable(#[source] io::Error),
    #[error("invalid editor document path: {0}")]
    InvalidPath(PathBuf),
    #[error("rust-analyzer protocol error: {0}")]
    Protocol(String),
    #[error("rust-analyzer did not respond before the navigation deadline")]
    TimedOut,
    #[error("rust-analyzer returned an error: {0}")]
    Server(String),
}

/// Find semantic definitions at `position` in `document`.
///
/// The current document and every Rust snapshot in `open_documents` are sent
/// via `textDocument/didOpen`, so dirty buffers participate in the lookup.
pub fn rust_analyzer_definition(
    root: &Path,
    document: &LspDocument,
    position: LspPosition,
    open_documents: &[LspDocument],
) -> Result<Vec<LspLocation>, RustAnalyzerError> {
    query(
        root,
        document,
        position,
        open_documents,
        "textDocument/definition",
        None,
    )
}

/// Find semantic references at `position` in `document`.
pub fn rust_analyzer_references(
    root: &Path,
    document: &LspDocument,
    position: LspPosition,
    open_documents: &[LspDocument],
    include_declaration: bool,
) -> Result<Vec<LspLocation>, RustAnalyzerError> {
    query(
        root,
        document,
        position,
        open_documents,
        "textDocument/references",
        Some(include_declaration),
    )
}

fn query(
    root: &Path,
    document: &LspDocument,
    position: LspPosition,
    open_documents: &[LspDocument],
    method: &str,
    include_declaration: Option<bool>,
) -> Result<Vec<LspLocation>, RustAnalyzerError> {
    let mut command = Command::new("rust-analyzer");
    request_with_command(
        &mut command,
        root,
        document,
        position,
        open_documents,
        method,
        include_declaration,
    )
}

fn request_with_command(
    command: &mut Command,
    root: &Path,
    document: &LspDocument,
    position: LspPosition,
    open_documents: &[LspDocument],
    method: &str,
    include_declaration: Option<bool>,
) -> Result<Vec<LspLocation>, RustAnalyzerError> {
    let root = absolute(root)?;
    let mut child = command
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(RustAnalyzerError::Unavailable)?;
    let result = run_request(
        &mut child,
        &root,
        document,
        position,
        open_documents,
        method,
        include_declaration,
    );
    // A per-request process must never be retained after either a success or a
    // timeout.  rust-analyzer normally exits from stdin closure, but kill is
    // needed for servers stuck during project loading.
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn run_request(
    child: &mut Child,
    root: &Path,
    document: &LspDocument,
    position: LspPosition,
    open_documents: &[LspDocument],
    method: &str,
    include_declaration: Option<bool>,
) -> Result<Vec<LspLocation>, RustAnalyzerError> {
    let document_path = resolve_path(root, &document.path)?;
    let mut transport = Transport::new(child);
    let deadline = Instant::now() + LSP_TOTAL_TIMEOUT;
    let root_uri = file_uri(root)?;
    transport.send(
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "processId": null,
                "rootUri": root_uri,
                "workspaceFolders": [{"uri": root_uri, "name": root.file_name().and_then(|name| name.to_str()).unwrap_or("workspace")}],
                "capabilities": {
                    "general": {"positionEncodings":["utf-16"]},
                    "workspace": {"configuration": true},
                    "window": {"workDoneProgress": true},
                    "experimental": {"serverStatusNotification": true},
                },
                "initializationOptions": analyzer_settings(),
            }
        }),
        deadline,
    )?;
    transport.response(1, deadline.min(Instant::now() + LSP_REQUEST_TIMEOUT))?;
    transport.send(
        json!({"jsonrpc":"2.0", "method":"initialized", "params": {}}),
        deadline,
    )?;

    let mut opened = std::collections::HashSet::new();
    let mut bytes = 0;
    for snapshot in std::iter::once(document).chain(open_documents) {
        if !is_rust(&snapshot.path) {
            continue;
        }
        let path = resolve_path(root, &snapshot.path)?;
        if !opened.insert(path.clone()) {
            continue;
        }
        bytes += snapshot.text.len();
        if bytes > MAX_SNAPSHOT_BYTES || opened.len() > MAX_SNAPSHOT_DOCUMENTS {
            return Err(RustAnalyzerError::Protocol(
                "open Rust buffers exceed the snapshot limit".into(),
            ));
        }
        transport.send(
            json!({
                "jsonrpc":"2.0", "method":"textDocument/didOpen",
                "params":{"textDocument":{"uri": file_uri(&path)?, "languageId":"rust", "version":1, "text":snapshot.text}}
            }),
            deadline,
        )?;
    }

    let mut params = json!({
        "textDocument": {"uri": file_uri(&document_path)?},
        "position": {"line": position.line, "character": position.character},
    });
    if let Some(include_declaration) = include_declaration {
        params["context"] = json!({"includeDeclaration": include_declaration});
    }

    // Leave time for requests even when a server never announces readiness.
    transport.wait_until_ready(deadline.min(Instant::now() + Duration::from_secs(6)))?;
    for id in 2..=3 {
        transport.send(
            json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}),
            deadline,
        )?;
        let value = match transport.response(id, deadline.min(Instant::now() + LSP_REQUEST_TIMEOUT))
        {
            Ok(value) => value,
            Err(error) if id == 2 && transient_server_error(&error) => continue,
            Err(error) => return Err(error),
        };
        let locations = parse_locations(value.get("result"));
        if id == 3 || transport.ready || !locations.is_empty() {
            return Ok(locations);
        }
        transport.wait_until_ready(deadline.min(Instant::now() + Duration::from_secs(1)))?;
    }
    Ok(Vec::new())
}

type ServerMessage = Result<Value, RustAnalyzerError>;
type WriteRequest = (Value, mpsc::SyncSender<Result<(), RustAnalyzerError>>);

struct Transport {
    input: mpsc::Sender<WriteRequest>,
    output: mpsc::Receiver<ServerMessage>,
    ready: bool,
}

impl Transport {
    fn new(child: &mut Child) -> Self {
        let mut stdin = child.stdin.take().expect("stdin piped");
        let stdout = child.stdout.take().expect("stdout piped");
        let mut stderr = child.stderr.take().expect("stderr piped");
        let (input, writes) = mpsc::channel::<WriteRequest>();
        thread::spawn(move || {
            for (value, done) in writes {
                let result = write_message(&mut stdin, &value);
                if done.send(result).is_err() {
                    break;
                }
            }
        });
        let (messages, output) = mpsc::sync_channel(32);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let message = read_message(&mut reader);
                let done = message.is_err();
                if messages.send(message).is_err() || done {
                    break;
                }
            }
        });
        thread::spawn(move || {
            let _ = io::copy(&mut stderr, &mut io::sink());
        });
        Self {
            input,
            output,
            ready: false,
        }
    }

    fn send(&self, value: Value, deadline: Instant) -> Result<(), RustAnalyzerError> {
        let (done, result) = mpsc::sync_channel(1);
        self.input
            .send((value, done))
            .map_err(|_| RustAnalyzerError::Protocol("server closed stdin".into()))?;
        result
            .recv_timeout(remaining(deadline)?)
            .map_err(recv_error)?
    }

    fn receive(&mut self, deadline: Instant) -> Result<Value, RustAnalyzerError> {
        let value = self
            .output
            .recv_timeout(remaining(deadline)?)
            .map_err(recv_error)??;
        if let Some(method) = value.get("method").and_then(Value::as_str) {
            if method == "experimental/serverStatus" {
                self.ready =
                    value.pointer("/params/quiescent").and_then(Value::as_bool) == Some(true);
            }
            if let Some(id) = value.get("id") {
                let response = match method {
                    "workspace/configuration" => {
                        let items = value.pointer("/params/items").and_then(Value::as_array);
                        let settings: Vec<Value> = items
                            .into_iter()
                            .flatten()
                            .map(|item| match item.get("section").and_then(Value::as_str) {
                                None | Some("rust-analyzer" | "") => analyzer_settings(),
                                Some(section) => section
                                    .trim_start_matches("rust-analyzer.")
                                    .split('.')
                                    .try_fold(analyzer_settings(), |value, key| {
                                        value.get(key).cloned()
                                    })
                                    .unwrap_or(Value::Null),
                            })
                            .collect();
                        json!({"jsonrpc": "2.0", "id": id, "result": settings})
                    }
                    "window/workDoneProgress/create"
                    | "client/registerCapability"
                    | "client/unregisterCapability" => {
                        json!({"jsonrpc": "2.0", "id": id, "result": null})
                    }
                    _ => {
                        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message":"Unsupported client request"}})
                    }
                };
                self.send(response, deadline)?;
            }
        }
        Ok(value)
    }

    fn wait_until_ready(&mut self, deadline: Instant) -> Result<(), RustAnalyzerError> {
        while !self.ready {
            match self.receive(deadline) {
                Ok(_) => {}
                Err(RustAnalyzerError::TimedOut) => break,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn response(&mut self, id: i64, deadline: Instant) -> Result<Value, RustAnalyzerError> {
        loop {
            let value = self.receive(deadline)?;
            if value.get("method").is_some() || value.get("id").and_then(Value::as_i64) != Some(id)
            {
                continue;
            }
            if let Some(error) = value.get("error") {
                return Err(RustAnalyzerError::Server(error.to_string()));
            }
            return Ok(value);
        }
    }
}

fn recv_error(error: mpsc::RecvTimeoutError) -> RustAnalyzerError {
    match error {
        mpsc::RecvTimeoutError::Timeout => RustAnalyzerError::TimedOut,
        mpsc::RecvTimeoutError::Disconnected => {
            RustAnalyzerError::Protocol("server closed its pipe".into())
        }
    }
}

fn analyzer_settings() -> Value {
    // Do not let opening an editor project execute build scripts or procedural
    // macros.  This is supplied both during initialize and as configuration
    // for rust-analyzer versions that read settings after initialization.
    json!({"checkOnSave":false,"cargo":{"buildScripts":{"enable":false}}, "procMacro":{"enable":false}})
}

fn remaining(deadline: Instant) -> Result<Duration, RustAnalyzerError> {
    deadline
        .checked_duration_since(Instant::now())
        .ok_or(RustAnalyzerError::TimedOut)
}

fn transient_server_error(error: &RustAnalyzerError) -> bool {
    matches!(error, RustAnalyzerError::Server(message) if message.contains("-32800") || message.contains("-32801") || message.contains("-32802") || message.to_ascii_lowercase().contains("content modified") || message.to_ascii_lowercase().contains("cancelled"))
}

fn write_message(writer: &mut impl Write, value: &Value) -> Result<(), RustAnalyzerError> {
    let payload = serde_json::to_vec(value)
        .map_err(|error| RustAnalyzerError::Protocol(error.to_string()))?;
    writer
        .write_all(format!("Content-Length: {}\r\n\r\n", payload.len()).as_bytes())
        .and_then(|()| writer.write_all(&payload))
        .and_then(|()| writer.flush())
        .map_err(|error| RustAnalyzerError::Protocol(error.to_string()))
}

fn read_message(reader: &mut impl BufRead) -> Result<Value, RustAnalyzerError> {
    let mut length = None;
    let mut headers = (&mut *reader).take(MAX_HEADER_BYTES);
    loop {
        let mut line = String::new();
        let read = headers
            .read_line(&mut line)
            .map_err(|error| RustAnalyzerError::Protocol(error.to_string()))?;
        if read == 0 {
            return Err(RustAnalyzerError::Protocol("server closed stdout".into()));
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("Content-Length")
        {
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| RustAnalyzerError::Protocol("invalid Content-Length".into()))?,
            );
        }
    }
    let length =
        length.ok_or_else(|| RustAnalyzerError::Protocol("missing Content-Length".into()))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(RustAnalyzerError::Protocol(
            "server message exceeds limit".into(),
        ));
    }
    let mut payload = vec![0; length];
    reader
        .read_exact(&mut payload)
        .map_err(|error| RustAnalyzerError::Protocol(error.to_string()))?;
    serde_json::from_slice(&payload).map_err(|error| RustAnalyzerError::Protocol(error.to_string()))
}

fn parse_locations(result: Option<&Value>) -> Vec<LspLocation> {
    match result {
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(location_from_value)
            .take(MAX_LSP_RESULTS)
            .collect(),
        value => value.and_then(location_from_value).into_iter().collect(),
    }
}

fn location_from_value(value: &Value) -> Option<LspLocation> {
    // Definition requests may use either Location or LocationLink.
    let target = value
        .get("targetUri")
        .zip(value.get("targetSelectionRange"))
        .or_else(|| value.get("uri").zip(value.get("range")))?;
    let path = Url::parse(target.0.as_str()?).ok()?.to_file_path().ok()?;
    let range = target.1;
    Some(LspLocation {
        path,
        range: LspRange {
            start: position(range.get("start")?)?,
            end: position(range.get("end")?)?,
        },
    })
}

fn position(value: &Value) -> Option<LspPosition> {
    Some(LspPosition {
        line: value.get("line")?.as_u64()?.try_into().ok()?,
        character: value.get("character")?.as_u64()?.try_into().ok()?,
    })
}

fn absolute(path: &Path) -> Result<PathBuf, RustAnalyzerError> {
    path.canonicalize()
        .map_err(|_| RustAnalyzerError::InvalidPath(path.to_path_buf()))
}

fn resolve_path(root: &Path, path: &Path) -> Result<PathBuf, RustAnalyzerError> {
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(RustAnalyzerError::InvalidPath(path.to_path_buf()));
    }
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    if path.starts_with(root) {
        Ok(path)
    } else {
        Err(RustAnalyzerError::InvalidPath(path))
    }
}

fn file_uri(path: &Path) -> Result<String, RustAnalyzerError> {
    Url::from_file_path(path)
        .map(|url| url.into())
        .map_err(|_| RustAnalyzerError::InvalidPath(path.to_path_buf()))
}

fn is_rust(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "rs")
}

#[cfg(test)]
mod tests {
    use super::{LspPosition, LspRange, MAX_LSP_RESULTS, parse_locations, read_message};
    use serde_json::json;
    use std::io::Cursor;
    use std::path::Path;

    #[test]
    fn reads_content_length_framed_json() {
        let mut stream = Cursor::new(b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: 13\r\n\r\n{\"jsonrpc\":2}".to_vec());
        assert_eq!(read_message(&mut stream).unwrap(), json!({"jsonrpc": 2}));
    }

    #[test]
    fn parses_and_bounds_location_links() {
        let location = json!({
            "targetUri":"file:///tmp/%F0%9F%A6%80.rs",
            "targetSelectionRange":{"start":{"line":2,"character":3},"end":{"line":2,"character":7}}
        });
        let many = serde_json::Value::Array(vec![location; MAX_LSP_RESULTS + 1]);
        let locations = parse_locations(Some(&many));
        assert_eq!(locations.len(), MAX_LSP_RESULTS);
        assert_eq!(
            locations[0].range,
            LspRange {
                start: LspPosition {
                    line: 2,
                    character: 3
                },
                end: LspPosition {
                    line: 2,
                    character: 7
                }
            }
        );
    }

    #[test]
    fn rejects_parent_relative_document_paths() {
        assert!(super::resolve_path(Path::new("/workspace"), Path::new("../outside.rs")).is_err());
    }

    #[test]
    fn scalar_positions_handle_utf16_crlf_and_trailing_lines() {
        assert_eq!(
            super::scalar_position("a😀\r\nb\n", 2),
            Some(LspPosition {
                line: 0,
                character: 3
            })
        );
        assert_eq!(
            super::scalar_position("a😀\r\nb\n", 4),
            Some(LspPosition {
                line: 1,
                character: 0
            })
        );
        assert_eq!(
            super::scalar_position("a\n", 2),
            Some(LspPosition {
                line: 1,
                character: 0
            })
        );
        assert_eq!(super::scalar_position("a", 2), None);
    }

    #[test]
    fn scalar_spans_reject_invalid_utf16_boundaries_and_reversed_ranges() {
        let text = "a😀\r\nb";
        assert_eq!(
            super::scalar_span(
                text,
                LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 1
                    },
                    end: LspPosition {
                        line: 0,
                        character: 3
                    }
                }
            ),
            Some([1, 2])
        );
        assert_eq!(
            super::scalar_span(
                text,
                LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 2
                    },
                    end: LspPosition {
                        line: 0,
                        character: 3
                    }
                }
            ),
            None
        );
        assert_eq!(
            super::scalar_span(
                text,
                LspRange {
                    start: LspPosition {
                        line: 1,
                        character: 1
                    },
                    end: LspPosition {
                        line: 1,
                        character: 0
                    }
                }
            ),
            None
        );
    }
}
