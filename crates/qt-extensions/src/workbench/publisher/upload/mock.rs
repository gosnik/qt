//! Loopback-only resumable upload fixture. One request per connection.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub(super) struct State {
    pub channel: String,
    pub privacy: String,
    pub owner: String,
    pub revoked: bool,
    pub data: Vec<u8>,
    pub starts: usize,
    pub lose_start: bool,
    pub queries: usize,
    pub thumbnail_ids: Vec<String>,
    pub caption_ids: Vec<String>,
    pub thumbnail_bytes: Vec<Vec<u8>>,
    pub caption_languages: Vec<String>,
    pub caption_texts: Vec<String>,
    pub metadata: Value,
    pub reject_caption: bool,
    pub lose_caption: bool,
    pub caption_list: Value,
    pub downloaded: Option<String>,
    pub downloads: usize,
    pub fail_thumbnail: bool,
    pub interrupt: bool,
    pub ambiguous: bool,
    pub processing: String,
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    pub challenge: Option<String>,
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    pub scope: Option<String>,
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    pub report: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            channel: "UCfixture81".into(),
            privacy: "private".into(),
            owner: "UCfixture81".into(),
            revoked: false,
            data: vec![],
            starts: 0,
            lose_start: false,
            queries: 0,
            thumbnail_ids: vec![],
            caption_ids: vec![],
            thumbnail_bytes: vec![],
            caption_languages: vec![],
            caption_texts: vec![],
            metadata: Value::Null,
            reject_caption: false,
            lose_caption: false,
            caption_list: json!({"items":[]}),
            downloaded: None,
            downloads: 0,
            fail_thumbnail: false,
            interrupt: false,
            ambiguous: false,
            processing: "succeeded".into(),
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            challenge: None,
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            scope: None,
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            report: false,
        }
    }
}

pub(super) struct Mock {
    pub base: String,
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Mock {
    pub fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("loopback listener");
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let state = state.clone();
            let stop = stop.clone();
            let base = base.clone();
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, addr)) if addr.ip().is_loopback() => {
                            let _ = handle(stream, &base, &state);
                        }
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2))
                        }
                        Err(_) => break,
                    }
                }
            })
        };
        Self {
            base,
            state,
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn reply(stream: &mut TcpStream, code: u16, extra: &str, body: Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(&body).unwrap();
    write!(
        stream,
        "HTTP/1.1 {code} Response\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

fn handle(mut stream: TcpStream, base: &str, state: &Mutex<State>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.by_ref().take(8192).read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut headers = std::collections::HashMap::new();
    let mut total_headers = 0;
    loop {
        line.clear();
        let n = reader.by_ref().take(8192).read_line(&mut line)?;
        total_headers += n;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if total_headers > 65536 {
            return Ok(());
        }
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let mut state = state.lock().unwrap();
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    if method == "POST" && target == "/token" {
        use sha2::{Digest, Sha256};
        let size = headers
            .get("content-length")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if size > 8192 {
            return reply(&mut stream, 400, "", json!({}));
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body)?;
        let parsed = reqwest::Url::parse(&format!(
            "http://127.0.0.1/?{}",
            String::from_utf8_lossy(&body)
        ))
        .unwrap();
        let fields: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        if state.challenge.is_none()
            || fields.get("code").map(String::as_str) != Some("fixture-code")
            || fields.get("grant_type").map(String::as_str) != Some("authorization_code")
            || fields
                .get("code_verifier")
                .map(|v| URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())))
                != state.challenge
        {
            return reply(&mut stream, 400, "", json!({}));
        }
        let Some(scope) = state.scope.as_deref() else {
            return reply(&mut stream, 400, "", json!({}));
        };
        return reply(
            &mut stream,
            200,
            "",
            json!({"access_token":"fixture-token","scope":scope}),
        );
    }
    if headers.get("authorization").map(String::as_str) != Some("Bearer fixture-token")
        || state.revoked
    {
        return reply(
            &mut stream,
            401,
            "",
            json!({"error":{"message":"Unauthorized"}}),
        );
    }
    let size = headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    if size > 32 * 1024 * 1024 {
        return reply(&mut stream, 413, "", json!({}));
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body)?;
    let path = target.split('?').next().unwrap_or_default();
    let query = target.split_once('?').map_or("", |(_, q)| q);
    let param = |key: &str| -> Option<String> {
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
    };
    match (method.as_str(), path) {
        ("GET", "/youtube/v3/channels") => reply(
            &mut stream,
            200,
            "",
            json!({
                "items":[{"id":state.channel,"snippet":{"title":"Fixture Channel"}}]
            }),
        ),
        ("POST", "/upload/youtube/v3/videos") => {
            state.starts += 1;
            if state.lose_start {
                return Ok(());
            }
            state.data.clear();
            state.metadata = serde_json::from_slice(&body).unwrap_or(Value::Null);
            reply(
                &mut stream,
                200,
                &format!("Location: {base}/session/one\r\n"),
                json!({}),
            )
        }
        ("PUT", "/session/one") => {
            let range = headers
                .get("content-range")
                .map(String::as_str)
                .unwrap_or_default();
            let Some(range) = range.strip_prefix("bytes ") else {
                return reply(&mut stream, 400, "", json!({}));
            };
            let Some((span, total)) = range.split_once('/') else {
                return reply(&mut stream, 400, "", json!({}));
            };
            let Ok(total) = total.parse::<usize>() else {
                return reply(&mut stream, 400, "", json!({}));
            };
            if span == "*" {
                state.queries += 1;
            } else {
                let Some((start, end)) = span.split_once('-') else {
                    return reply(&mut stream, 400, "", json!({}));
                };
                let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>()) else {
                    return reply(&mut stream, 400, "", json!({}));
                };
                if start != state.data.len()
                    || end.checked_add(1) != start.checked_add(body.len())
                    || end >= total
                {
                    return reply(&mut stream, 400, "", json!({}));
                }
                if state.interrupt {
                    state.interrupt = false;
                    state.data.extend_from_slice(&body[..body.len().min(4096)]);
                    return Ok(());
                }
                state.data.extend_from_slice(&body);
                if state.data.len() == total && state.ambiguous {
                    state.ambiguous = false;
                    return Ok(());
                }
            }
            if state.data.len() == total {
                reply(&mut stream, 201, "", json!({"id":"video81"}))
            } else {
                let header = if state.data.is_empty() {
                    String::new()
                } else {
                    format!("Range: bytes=0-{}\r\n", state.data.len() - 1)
                };
                reply(&mut stream, 308, &header, json!({}))
            }
        }
        ("GET", "/youtube/v3/videos") => {
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            if state.report && !state.data.is_empty() {
                use sha2::{Digest, Sha256};
                eprintln!(
                    "qt-publisher-fixture starts={} queries={} bytes={} sha256={:x} private={}",
                    state.starts,
                    state.queries,
                    state.data.len(),
                    Sha256::digest(&state.data),
                    state.privacy == "private"
                        && state.metadata["status"]["privacyStatus"] == "private"
                        && state.metadata["status"].get("publishAt").is_none()
                );
            }
            let mut snippet = state
                .metadata
                .get("snippet")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !snippet.is_object() {
                snippet = json!({});
            }
            snippet["channelId"] = json!(state.owner);
            let mut status = state
                .metadata
                .get("status")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !status.is_object() {
                status = json!({});
            }
            status["privacyStatus"] = json!(state.privacy);
            status["uploadStatus"] = json!("processed");
            reply(
                &mut stream,
                200,
                "",
                json!({"items":[{
                    "id":"video81","snippet":snippet,"status":status,
                    "processingDetails":{"processingStatus":state.processing}
                }]}),
            )
        }
        ("POST", "/upload/youtube/v3/thumbnails/set") | ("POST", "/youtube/v3/thumbnails/set") => {
            if state.fail_thumbnail {
                #[cfg(all(feature = "publisher-loopback", debug_assertions))]
                if state.report {
                    state.fail_thumbnail = false;
                }
                return reply(
                    &mut stream,
                    503,
                    "",
                    json!({"error":{"message":"Unavailable"}}),
                );
            }
            let Some(id) = param("videoId").filter(|id| id == "video81") else {
                return reply(
                    &mut stream,
                    400,
                    "",
                    json!({"error":{"message":"Invalid video"}}),
                );
            };
            if body.is_empty()
                || !matches!(
                    headers.get("content-type").map(String::as_str),
                    Some("image/png" | "image/jpeg")
                )
            {
                return reply(
                    &mut stream,
                    400,
                    "",
                    json!({"error":{"message":"Invalid image"}}),
                );
            }
            state.thumbnail_ids.push(id);
            state.thumbnail_bytes.push(body);
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            report_assets(&state);
            reply(
                &mut stream,
                200,
                "",
                json!({"items":[{"id":"video81","default":{"url":format!("{base}/thumbnail.png")}}]}),
            )
        }
        ("GET", "/youtube/v3/captions") => {
            if param("videoId").as_deref() != Some("video81")
                || param("part").as_deref() != Some("snippet")
            {
                return reply(&mut stream, 400, "", json!({}));
            }
            reply(&mut stream, 200, "", state.caption_list.clone())
        }
        ("GET", "/youtube/v3/captions/caption81") => {
            if param("tfmt").as_deref() != Some("srt") {
                return reply(&mut stream, 400, "", json!({}));
            }
            state.downloads += 1;
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            report_assets(&state);
            let text = state
                .downloaded
                .as_ref()
                .or_else(|| state.caption_texts.first())
                .unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
                text.len()
            )?;
            stream.write_all(text.as_bytes())
        }
        ("POST", "/upload/youtube/v3/captions") | ("POST", "/youtube/v3/captions") => {
            let parsed = caption_parts(
                headers
                    .get("content-type")
                    .map(String::as_str)
                    .unwrap_or_default(),
                &body,
            );
            let Some((snippet, text)) = parsed else {
                return reply(
                    &mut stream,
                    400,
                    "",
                    json!({"error":{"message":"Malformed caption"}}),
                );
            };
            let Some(id) = snippet["videoId"].as_str().filter(|id| *id == "video81") else {
                return reply(
                    &mut stream,
                    400,
                    "",
                    json!({"error":{"message":"Invalid video"}}),
                );
            };
            let Some(language) = snippet["language"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
            else {
                return reply(
                    &mut stream,
                    400,
                    "",
                    json!({"error":{"message":"Invalid language"}}),
                );
            };
            if state.reject_caption {
                return reply(&mut stream, 403, "", json!({}));
            }
            state.caption_ids.push(id.to_owned());
            state.caption_languages.push(language.to_owned());
            state.caption_texts.push(text);
            let mut published = snippet.clone();
            published["status"] = json!("serving");
            published["trackKind"] = json!("standard");
            state.caption_list = json!({"items":[{"id":"caption81","snippet":published}]});
            if state.lose_caption {
                #[cfg(all(feature = "publisher-loopback", debug_assertions))]
                if state.report {
                    state.lose_caption = false;
                }
                return Ok(());
            }
            reply(
                &mut stream,
                200,
                "",
                json!({"id":"caption81","snippet":snippet}),
            )
        }
        _ => reply(
            &mut stream,
            404,
            "",
            json!({"error":{"message":"Not found"}}),
        ),
    }
}

#[cfg(all(feature = "publisher-loopback", debug_assertions))]
fn report_assets(state: &State) {
    use sha2::{Digest, Sha256};
    if state.report {
        let image = state
            .thumbnail_bytes
            .first()
            .map(Vec::as_slice)
            .unwrap_or_default();
        eprintln!(
            "qt-publisher-assets thumbnails={} thumbnail_sha256={:x} captions={} downloads={}",
            state.thumbnail_bytes.len(),
            Sha256::digest(image),
            state.caption_texts.len(),
            state.downloads
        );
    }
}

fn caption_parts(content_type: &str, body: &[u8]) -> Option<(Value, String)> {
    let boundary = content_type.strip_prefix("multipart/related; boundary=")?;
    if boundary.is_empty() || boundary.len() > 128 {
        return None;
    }
    let text = std::str::from_utf8(body).ok()?;
    let delimiter = format!("--{boundary}");
    let mut parts = text.split(&delimiter);
    if !parts.next()?.is_empty() {
        return None;
    }
    let metadata = parts.next()?.strip_prefix("\r\n")?.strip_suffix("\r\n")?;
    let (headers, metadata) = metadata.split_once("\r\n\r\n")?;
    if !headers
        .to_ascii_lowercase()
        .starts_with("content-type: application/json")
    {
        return None;
    }
    let metadata: Value = serde_json::from_str(metadata).ok()?;
    let caption = parts.next()?.strip_prefix("\r\n")?.strip_suffix("\r\n")?;
    let (headers, caption) = caption.split_once("\r\n\r\n")?;
    if !headers
        .to_ascii_lowercase()
        .starts_with("content-type: application/octet-stream")
        || caption.trim().is_empty()
        || parts.next()? != "--\r\n"
        || parts.next().is_some()
    {
        return None;
    }
    Some((metadata.get("snippet")?.clone(), caption.to_owned()))
}
