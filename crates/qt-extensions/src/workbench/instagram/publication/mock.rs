//! Local HTTP fixture for the publication boundary. One request per connection.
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
    pub username: String,
    pub publish: bool,
    pub reject_card: bool,
    pub expire_parent: bool,
    pub lose_reply: bool,
    pub stages: Vec<Vec<u8>>,
    pub stage_requests: Vec<(String, usize, u64)>,
    pub retire_requests: Vec<String>,
    pub fail_retire: bool,
    pub fail_account_after_stage: bool,
    pub stage_mode: String,
    pub children: Vec<Value>,
    pub parents: Vec<Value>,
    pub posts: usize,
    expired: Vec<String>,
    published: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            username: "studio".into(),
            publish: true,
            reject_card: false,
            expire_parent: false,
            lose_reply: false,
            stages: vec![],
            stage_requests: vec![],
            retire_requests: vec![],
            fail_retire: false,
            fail_account_after_stage: false,
            stage_mode: String::new(),
            children: vec![],
            parents: vec![],
            posts: 0,
            expired: vec![],
            published: vec![],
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
    /// Client handle for a separately owned loopback fixture server.
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    pub fn remote(port: u16) -> Self {
        Self {
            base: format!("http://127.0.0.1:{port}"),
            state: Arc::new(Mutex::new(State::default())),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }

    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    pub fn is_local_server(&self) -> bool {
        self.worker.is_some()
    }

    pub fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("loopback listener");
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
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

fn reply(stream: &mut TcpStream, code: u16, value: Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(&value).unwrap();
    write!(
        stream,
        "HTTP/1.1 {code} Response\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

fn handle(mut stream: TcpStream, base: &str, shared: &Mutex<State>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.by_ref().take(8192).read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts
        .next()
        .unwrap_or_default()
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut size = 0usize;
    let mut authorized = false;
    let mut jpeg = false;
    let mut headers = 0;
    loop {
        line.clear();
        let n = reader.by_ref().take(8192).read_line(&mut line)?;
        headers += n;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if headers > 65536 {
            return Ok(());
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                size = value.trim().parse().unwrap_or(usize::MAX);
            } else if name.eq_ignore_ascii_case("authorization") {
                authorized = value.trim() == "Bearer stage-only-fixture";
            } else if name.eq_ignore_ascii_case("content-type") {
                jpeg = value.trim() == "image/jpeg";
            }
        }
    }
    if size > 16 * 1024 * 1024 {
        return reply(&mut stream, 413, json!({}));
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body)?;
    let data: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut state = shared.lock().unwrap();
    if path.starts_with("/stage/") || path.starts_with("/retire/") {
        if !authorized || (path.starts_with("/stage/") && !jpeg) {
            return reply(&mut stream, 403, json!({"error":"denial-marker"}));
        }
    } else if authorized {
        return reply(&mut stream, 403, json!({}));
    }
    match (method.as_str(), path.as_str()) {
        ("GET", "/account") => {
            if state.fail_account_after_stage && !state.stage_requests.is_empty() {
                return reply(&mut stream, 503, json!({"error":"account unavailable"}));
            }
            reply(
                &mut stream,
                200,
                json!({
                    "id":"acct88","username":state.username,"professional":true,"publish":state.publish
                }),
            )
        }
        ("POST", p) if p.starts_with("/stage/") => {
            let parts: Vec<_> = p.trim_start_matches("/stage/").split('/').collect();
            let (Some(index), Some(key), Some(ttl)) = (
                parts.first().and_then(|s| s.parse::<usize>().ok()),
                parts.get(1),
                parts.get(2).and_then(|s| s.parse::<u64>().ok()),
            ) else {
                return reply(&mut stream, 400, json!({}));
            };
            if parts.len() != 3
                || key.len() != 64
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                || body.is_empty()
            {
                return reply(&mut stream, 400, json!({}));
            }
            state.stage_requests.push(((*key).into(), index, ttl));
            state.stages.push(body);
            if state.stage_mode == "redirect" {
                return write!(
                    stream,
                    "HTTP/1.1 307 Temporary Redirect\r\nLocation: /retire/{key}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let expires = match state.stage_mode.as_str() {
                "expired" => now.saturating_sub(1),
                "overlong" => now + ttl + 120,
                _ => now + ttl,
            };
            let url = if state.stage_mode == "off-origin" {
                "https://other.example/image".to_string()
            } else {
                format!("{base}/image/{index}?token=fixture-secret")
            };
            let mut result = json!({"url":url,"expires_at":expires});
            if state.stage_mode == "oversized" {
                result["padding"] = json!("x".repeat(2 * 1024 * 1024));
            }
            if state.stage_mode == "missing" {
                result.as_object_mut().unwrap().remove("expires_at");
            }
            reply(&mut stream, 200, result)
        }
        ("POST", p) if p.starts_with("/retire/") => {
            let key = &p["/retire/".len()..];
            if key.len() != 64
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return reply(&mut stream, 400, json!({}));
            }
            state.retire_requests.push(key.into());
            if state.fail_retire {
                return reply(&mut stream, 503, json!({"error":"retry retirement"}));
            }
            reply(
                &mut stream,
                200,
                json!({"retired":state.stage_mode != "not-retired"}),
            )
        }
        ("POST", "/child") => {
            if state.reject_card
                || data["is_carousel_item"] != true
                || !data["image_url"]
                    .as_str()
                    .is_some_and(|s| s.starts_with(base))
                || !data["alt_text"].is_string()
            {
                return reply(&mut stream, 400, json!({"error":"Rejected card"}));
            }
            state.children.push(data);
            let id = format!("child{}", state.children.len());
            reply(&mut stream, 200, json!({"id":id}))
        }
        ("POST", "/parent") => {
            if data["media_type"] != "CAROUSEL"
                || !data["children"].is_array()
                || !data["caption"].is_string()
            {
                return reply(&mut stream, 400, json!({}));
            }
            state.parents.push(data);
            let id = format!("parent{}", state.parents.len());
            reply(&mut stream, 200, json!({"id":id}))
        }
        ("GET", p) if p.starts_with("/status/") => {
            let id = &p["/status/".len()..];
            let status = if state.published.iter().any(|v| v == id) {
                "PUBLISHED"
            } else if state.expired.iter().any(|v| v == id) {
                "EXPIRED"
            } else if state.expire_parent && id.starts_with("parent") {
                state.expire_parent = false;
                state.expired.push(id.into());
                "EXPIRED"
            } else {
                "FINISHED"
            };
            reply(&mut stream, 200, json!({"status":status}))
        }
        ("POST", "/publish") => {
            let Some(id) = data["creation_id"]
                .as_str()
                .filter(|id| id.starts_with("parent"))
            else {
                return reply(&mut stream, 400, json!({}));
            };
            state.posts += 1;
            state.published.push(id.into());
            if state.lose_reply {
                state.lose_reply = false;
                return Ok(());
            }
            reply(&mut stream, 200, json!({"id":"post88"}))
        }
        ("GET", p) if p.starts_with("/post/") => {
            let id = &p["/post/".len()..];
            if !state.published.iter().any(|v| v == id) {
                return reply(&mut stream, 404, json!({}));
            }
            let Some(index) = id
                .strip_prefix("parent")
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
            else {
                return reply(&mut stream, 404, json!({}));
            };
            let Some(parent) = state.parents.get(index) else {
                return reply(&mut stream, 404, json!({}));
            };
            let children = parent["children"].clone();
            let alt: Vec<Value> = children
                .as_array()
                .into_iter()
                .flatten()
                .map(|child| {
                    child
                        .as_str()
                        .and_then(|s| s.strip_prefix("child"))
                        .and_then(|s| s.parse::<usize>().ok())
                        .and_then(|n| n.checked_sub(1))
                        .and_then(|i| state.children.get(i))
                        .map_or(Value::Null, |c| c["alt_text"].clone())
                })
                .collect();
            reply(
                &mut stream,
                200,
                json!({"id":"post88","account":"acct88","children":children,
                "caption":parent["caption"],"alt":alt,"permalink":"https://example.test/post88"}),
            )
        }
        _ => reply(&mut stream, 404, json!({})),
    }
}
