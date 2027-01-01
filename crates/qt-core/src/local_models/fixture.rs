//! Subprocesses choose their own loopback port. A private resolver reads the
//! address only while the child owns its announcement, including on restart.
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{
    fs::File,
    io::{Error, ErrorKind, Read},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct Fixture(tempfile::TempDir);

impl Fixture {
    pub(super) fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    pub(super) fn path(&self) -> &Path {
        self.0.path()
    }
    pub(super) fn client(&self) -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .dns_resolver(Arc::new(Endpoints(self.path().to_owned())))
            .build()
            .unwrap()
    }
    pub(super) fn open(&self, name: &str) -> bool {
        address(&self.path().join(format!("{name}.test")))
            .and_then(TcpStream::connect)
            .is_ok()
    }

    pub(super) fn worker(
        &self,
        id: &str,
        name: &str,
        extra: serde_json::Value,
    ) -> serde_json::Value {
        let host = format!("{name}.test");
        let script = format!(
            r#"exec python3 -c 'import fcntl, http.server as h
class Handler(h.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"{{}}")
    def log_message(self,*args): pass
server = h.HTTPServer(("127.0.0.1", 0), Handler)
with open("{host}", "w") as announcement:
    fcntl.flock(announcement, fcntl.LOCK_EX)
    print(server.server_port, file=announcement, flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        open("{host}.interrupted", "w").close()'"#
        );
        let mut worker = serde_json::json!({
            "id": id, "kind": "process", "command": ["sh", "-c", script],
            "cwd": self.path(), "baseUrl": format!("http://{host}"),
            "readyTimeoutSecs": 20, "stopTimeoutSecs": 5, "models": [format!("{id}-model")]
        });
        worker
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        worker
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if std::thread::panicking()
            && let Ok(entries) = self.path().join("local-models").read_dir()
        {
            for entry in entries.flatten() {
                if let Ok(log) = std::fs::read_to_string(entry.path()) {
                    eprintln!("{:?}: {log}", entry.file_name());
                }
            }
        }
    }
}

fn address(path: &Path) -> std::io::Result<SocketAddr> {
    let mut file = File::open(path)?;
    match file.try_lock_shared() {
        Err(std::fs::TryLockError::WouldBlock) => {}
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
        Ok(()) => return Err(ErrorKind::NotConnected.into()),
    }
    let mut value = String::new();
    file.read_to_string(&mut value)?;
    let port: u16 = value.trim().parse().map_err(Error::other)?;
    Ok(SocketAddr::from(([127, 0, 0, 1], port)))
}

struct Endpoints(PathBuf);

impl Resolve for Endpoints {
    fn resolve(&self, name: Name) -> Resolving {
        let path = self.0.join(name.as_str());
        Box::pin(async move { Ok(Box::new(std::iter::once(address(&path)?)) as Addrs) })
    }
}
