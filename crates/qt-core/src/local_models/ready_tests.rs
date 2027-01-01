use super::*;
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

#[tokio::test]
async fn occupied_loopback_refuses_managed_start_but_allows_explicit_attach() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!(r#"touch launched; exec python3 -m http.server {port} --bind 127.0.0.1"#);
    let config = LocalModelsConfig::parse(
        &json!({"workers": [
            {"id":"managed","kind":"process","command":["sh","-c",script],"cwd":dir.path(),
             "stopTimeoutSecs":3,"apiKey":"private-marker","port":port,"readyPath":"/","models":["managed-model"]},
            {"id":"external","kind":"attach","port":port,"group":"external","models":["external-model"]}
        ]}),
        dir.path(),
    );
    assert!(config.diagnostics.is_empty(), "{:?}", config.diagnostics);
    let models = LocalModels::with_config(
        reqwest::Client::builder().no_proxy().build().unwrap(),
        config,
    );
    // A TCP port check may connect, but only explicit attachment should send HTTP.
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = [0; 4096];
            let n = socket.read(&mut data).await.unwrap();
            if n > 0 {
                socket.write_all(OK).await.unwrap();
                return String::from_utf8_lossy(&data[..n]).into_owned();
            }
        }
    });
    let outcome = models.acquire("managed").await;
    if outcome.is_ok() {
        drop(outcome);
        models.shutdown().await;
        panic!("accepted the unrelated server's response");
    }
    let error = outcome.err().unwrap();
    assert!(error.to_string().contains("already in use"), "{error:#}");
    assert!(!dir.path().join("launched").exists());
    assert!(models.active(DEFAULT_GROUP).is_none());
    assert!(models.child_slot("managed").lock().await.is_none());
    drop(models.acquire("external").await.unwrap());
    let request = server.await.unwrap();
    assert!(request.starts_with("GET /v1/models "));
    assert!(!request.contains("private-marker"));
    // A concurrently forked process can briefly hold the listener until
    // exec. Wait for actual refusal before exercising the single retry.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
                Ok(_) => tokio::time::sleep(Duration::from_millis(10)).await,
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => break,
                Err(e) => panic!("unexpected loopback probe error: {e}"),
            }
        }
    })
    .await
    .unwrap();
    // Once the foreign listener leaves, the same managed configuration works.
    drop(models.acquire("managed").await.unwrap());
    assert!(dir.path().join("launched").exists());
    models.shutdown().await;
}

#[tokio::test]
async fn child_exit_before_http_success_refuses_lease() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = LocalModelsConfig::parse(
        &json!({"workers": [
            {"id":"gone","kind":"process","command":["sh","-c","exit 3"],
             "port":port,"readyTimeoutSecs":2,"models":["gone-model"]}
        ]}),
        dir.path(),
    );
    let models = LocalModels::with_config(
        reqwest::Client::builder().no_proxy().build().unwrap(),
        config,
    );
    let worker = models.config().worker("gone").unwrap().clone();
    let slot = models.child_slot("gone");
    *slot.lock().await = Some(
        Command::new("sh")
            .args(["-c", "exec sleep 15"])
            .kill_on_drop(true)
            .spawn()
            .unwrap(),
    );
    let reply = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert!(stream.read(&mut [0; 4096]).await.unwrap() > 0);
        slot.lock().await.as_mut().unwrap().kill().await.unwrap();
        stream.write_all(OK).await.unwrap();
    };
    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(models.wait_ready(&worker), reply)
    })
    .await
    .unwrap();
    assert!(outcome.unwrap_err().to_string().contains("exited"));
    assert!(slot.lock().await.is_none());
}

#[tokio::test]
async fn background_supervisor_still_interrupts_worker() {
    const CHILD: &str = "QT_TEST_BACKGROUND_SUPERVISOR";
    if std::env::var_os(CHILD).is_none() {
        // Isolate the shell's ignored signal from the parallel test process.
        let status = Command::new("sh")
            .args(["-c", r#"trap "" INT; exec "$@""#, "sh"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "local_models::ready_tests::background_supervisor_still_interrupts_worker",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .status()
            .await
            .unwrap();
        assert!(status.success());
        return;
    }
    let dir = fixture::Fixture::new();
    let worker = dir.worker("background", "bg", json!({"stopTimeoutSecs": 2}));
    let config = LocalModelsConfig::parse(&json!({"workers":[worker]}), dir.path());
    let models = LocalModels::with_config(dir.client(), config);
    drop(models.acquire("background").await.unwrap());
    models.shutdown().await;
    assert!(
        dir.path().join("bg.test.interrupted").exists(),
        "child never handled SIGINT"
    );
    assert!(!dir.open("bg"));
}
