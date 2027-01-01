use super::*;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::TcpListener,
    time::{Duration, timeout},
};

#[tokio::test]
async fn cancel_during_token_exchange_preserves_existing_key() {
    let dir = tempfile::tempdir().unwrap();
    let home = AgentHome::new(dir.path());
    let mut store = AuthStore::default();
    store.set_api_key("anthropic", "original");
    store.save(&home).unwrap();
    let before = fs::read(home.auth_path()).unwrap();

    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let options = manual_login(format!("http://{}/token", server.local_addr().unwrap())).await;
    let cancel = options.cancel.clone();
    let target = home.clone();
    let task = tokio::spawn(async move {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        login_and_store(&http, &target, "anthropic", options).await
    });
    // Keep the connection open without responding. Cancellation must not
    // depend on a token response or the HTTP client's network timeout.
    let limit = Duration::from_secs(5);
    let (socket, _) = timeout(limit, server.accept()).await.unwrap().unwrap();
    let mut request = BufReader::new(socket);
    let mut line = String::new();
    timeout(limit, request.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    assert!(line.starts_with("POST /token "));
    cancel.cancel();
    let error = timeout(limit, task)
        .await
        .expect("login still waiting for tokens")
        .unwrap()
        .unwrap_err();
    assert_eq!(error.to_string(), "Login cancelled");
    assert_eq!(fs::read(home.auth_path()).unwrap(), before);
}

async fn manual_login(token_url: String) -> oauth::LoginOptions {
    let callback = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = callback.local_addr().unwrap().port();
    let (tx, rx) = async_channel::bounded(1);
    tx.try_send("test-code".to_owned()).unwrap();
    let mut options = oauth::LoginOptions::new(|_| {});
    options.manual_input = Some(rx);
    options.callback_listener = Some(callback);
    options.endpoints = Some(oauth::Endpoints {
        authorize_url: "http://127.0.0.1:9/authorize".into(),
        token_url,
        callback_host: "127.0.0.1".into(),
        callback_port: port,
        callback_path: "/callback".into(),
        redirect_uri: format!("http://127.0.0.1:{port}/callback"),
    });
    options
}

#[tokio::test]
async fn failed_token_requests_keep_response_secrets_out_of_errors_and_storage() {
    use crate::provider::test_server::{MockResponse, serve};
    let dir = tempfile::tempdir().unwrap();
    let home = AgentHome::new(dir.path());
    let mut store = AuthStore::default();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct"}}"#);
    let access = format!("h.{payload}.private-marker");
    for (provider, name) in [("anthropic", "Anthropic"), ("openai-codex", "OpenAI Codex")] {
        store.set_api_key(provider, "original");
        store.save(&home).unwrap();
        let before = fs::read(home.auth_path()).unwrap();
        for (status, body) in [
            (401, "private-marker".to_owned()),
            (200, "{private-marker".to_owned()),
            (200, json!({"access_token":access}).to_string()),
            (
                200,
                json!({"access_token":access,"refresh_token":" ","expires_in":7200}).to_string(),
            ),
            (
                200,
                json!({"access_token":access,"refresh_token":"refresh","expires_in":i64::MAX})
                    .to_string(),
            ),
            (
                200,
                json!({"access_token":access,"refresh_token":"refresh","expires_in":0}).to_string(),
            ),
        ] {
            let (base, requests) = serve(vec![
                MockResponse::json(status, body.clone()),
                MockResponse::json(status, body),
            ])
            .await;
            let url = format!("{base}/token?code=private-marker");
            let options = manual_login(url.clone()).await;
            let login = login_and_store(&http, &home, provider, options)
                .await
                .unwrap_err();
            let refresh = oauth::refresh_with(&http, provider, "original-refresh", &url)
                .await
                .unwrap_err();
            assert_eq!(requests.lock().unwrap().len(), 2);
            for (err, operation) in [(login, "exchange"), (refresh, "refresh")] {
                let message = format!("{err:#}");
                assert!(!message.contains("private-marker"));
                assert!(
                    message.contains(name) && message.contains(operation),
                    "{message}"
                );
                if status == 401 {
                    assert!(message.contains("401"));
                }
            }
            assert_eq!(fs::read(home.auth_path()).unwrap(), before);
        }
    }
}

#[tokio::test]
async fn pending_login_respects_concurrent_credential_changes() {
    use crate::provider::test_server::{MockResponse, serve};
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for (other, logout) in [("anthropic", false), ("anthropic", true), ("openai", false)] {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        let mut store = AuthStore::default();
        store.set_api_key("anthropic", "original");
        store.save(&home).unwrap();
        let (url, requests) = serve(vec![MockResponse::json(
            200,
            json!({
                "access_token": "accepted", "refresh_token": "refresh", "expires_in": 7200
            })
            .to_string(),
        )])
        .await;
        let mut options = manual_login(url).await;
        let second = home.clone();
        options.on_auth = Box::new(move |_| {
            let mut current = AuthStore::load(&second).unwrap();
            if logout {
                assert!(current.logout(other));
            } else {
                current.set_api_key(other, "replacement");
            }
            current.save(&second).unwrap();
        });
        let result = login_and_store(&http, &home, "anthropic", options).await;
        assert_eq!(requests.lock().unwrap().len(), 1);
        let current = AuthStore::load(&home).unwrap();
        if other == "anthropic" {
            assert!(result.unwrap_err().to_string().contains("changed"));
        } else {
            assert_eq!(result.unwrap().access, "accepted");
            assert!(matches!(
                current.credential("anthropic"),
                Some(Credential::OAuth(_))
            ));
        }
        if logout {
            assert!(current.credential(other).is_none());
        } else {
            assert_eq!(
                current.stored_api_key(other).as_deref(),
                Some("replacement")
            );
        }
    }
}
