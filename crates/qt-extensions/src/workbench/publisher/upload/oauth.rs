//! Installed desktop client. Access tokens live only in the host window.
//! On restart the user reconnects before resuming an existing upload.
use super::*;
use reqwest::Url;
use std::{
    net::TcpListener,
    time::{Duration, Instant},
};

const BASIC: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly";
const TRACKS: &str = "https://www.googleapis.com/auth/youtube.force-ssl";

fn callback(request: &str, state: &str) -> Result<Option<String>> {
    let target = request
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("GET /?"))
        .and_then(|l| l.strip_suffix(" HTTP/1.1"))
        .context("Invalid sign-in callback")?;
    let url = Url::parse(&format!("http://127.0.0.1/?{target}"))
        .map_err(|_| anyhow::anyhow!("Invalid callback"))?;
    let field = |key: &str| {
        let mut values = url.query_pairs().filter(|(name, _)| name == key);
        values
            .next()
            .filter(|(_, v)| !v.is_empty() && values.next().is_none())
            .map(|(_, v)| v.into_owned())
    };
    ensure!(
        field("state").as_deref() == Some(state),
        "Sign-in state mismatch"
    );
    if url.query_pairs().any(|(k, _)| k == "error") {
        return Ok(None);
    }
    field("code")
        .map(Some)
        .context("Missing Google sign-in code")
}

pub fn connect(captions: bool, open: impl FnOnce(String)) -> Result<(YouTube, Channel)> {
    let client = std::env::var("QT_YOUTUBE_CLIENT_ID")
        .context("Configure QT_YOUTUBE_CLIENT_ID for a Google desktop app")?;
    let secret = std::env::var("QT_YOUTUBE_CLIENT_SECRET")
        .context("Configure QT_YOUTUBE_CLIENT_SECRET for the desktop client")?;
    ensure!(
        client.ends_with(".apps.googleusercontent.com") && !secret.is_empty(),
        "Invalid Google desktop client"
    );
    connect_inner(
        captions,
        client,
        secret,
        "https://accounts.google.com/o/oauth2/v2/auth",
        "https://oauth2.googleapis.com/token",
        open,
        None,
    )
}

fn connect_inner(
    captions: bool,
    client: String,
    secret: String,
    auth_url: &str,
    token_url: &str,
    open: impl FnOnce(String),
    fixture_base: Option<&str>,
) -> Result<(YouTube, Channel)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let redirect = format!("http://{}/", listener.local_addr()?);
    let state = format!("{:032x}", rand::random::<u128>());
    let (verifier, challenge) = qt_core::auth::oauth::generate_pkce();
    let scope = if captions {
        format!("{BASIC} {TRACKS}")
    } else {
        BASIC.into()
    };
    let mut url = Url::parse(auth_url)?;
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", &client),
        ("redirect_uri", &redirect),
        ("scope", &scope),
        ("state", &state),
        ("code_challenge_method", "S256"),
        ("code_challenge", &challenge),
        ("access_type", "online"),
        ("prompt", "select_account"),
    ]);
    open(url.into());
    let start = Instant::now();
    let code = loop {
        ensure!(
            start.elapsed() < Duration::from_secs(150),
            "Sign-in timed out"
        );
        let (mut socket, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut request = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while request.len() < 8192 && Instant::now() < deadline {
            let mut bytes = [0; 1024];
            let Ok(n) = socket.read(&mut bytes) else {
                break;
            };
            if n == 0 {
                break;
            }
            request.extend_from_slice(&bytes[..n]);
            if request.windows(4).any(|s| s == b"\r\n\r\n") {
                break;
            }
        }
        let result = callback(&String::from_utf8_lossy(&request), &state);
        let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to QT to check your channel.");
        if let Ok(code) = result {
            break code.context("Google sign-in declined")?;
        }
    };
    drop(listener);
    let token = tokio::runtime::Handle::try_current()?
        .block_on(async {
            let mut builder = reqwest::Client::builder();
            if fixture_base.is_some() {
                builder = builder.no_proxy();
            }
            let mut response = builder
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(25))
                .build()?
                .post(token_url)
                .form(&[
                    ("client_id", client),
                    ("client_secret", secret),
                    ("code", code),
                    ("redirect_uri", redirect),
                    ("code_verifier", verifier),
                    ("grant_type", "authorization_code".into()),
                ])
                .send()
                .await?;
            ensure!(response.status().is_success(), "Sign-in exchange failed");
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(
                    body.len() + chunk.len() <= 65536,
                    "Invalid authorization response"
                );
                body.extend_from_slice(&chunk);
            }
            Ok::<serde_json::Value, anyhow::Error>(serde_json::from_slice(&body)?)
        })
        .map_err(|_| anyhow::anyhow!("Could not exchange Google sign-in code"))?;
    let granted = token["scope"].as_str().unwrap_or_default();
    ensure!(
        scope
            .split_whitespace()
            .all(|s| granted.split_whitespace().any(|g| g == s)),
        "Google did not grant all selected permissions"
    );
    let access_token = token["access_token"]
        .as_str()
        .context("Missing access token")?;
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    let api = if let Some(base) = fixture_base {
        ensure!(access_token == "fixture-token", "Invalid fixture token");
        let mut api = YouTube::fixture(base);
        api.captions = captions;
        api
    } else {
        YouTube::google(access_token.into(), captions)?
    };
    #[cfg(not(all(feature = "publisher-loopback", debug_assertions)))]
    let api = YouTube::google(access_token.into(), captions)?;
    let channel = api.channel()?;
    Ok((api, channel))
}

#[cfg(all(feature = "publisher-loopback", debug_assertions))]
pub fn connect_fixture(captions: bool) -> Result<(YouTube, Channel)> {
    let mock = super::mock::Mock::start();
    {
        let mut fixture = mock.state.lock().unwrap();
        fixture.interrupt = true;
        fixture.fail_thumbnail = captions;
        fixture.lose_caption = captions;
    }
    let base = mock.base.clone();
    let state = mock.state.clone();
    let (mut api, channel) = connect_inner(
        captions,
        "fixture.apps.googleusercontent.com".into(),
        "fixture-secret".into(),
        &format!("{base}/auth"),
        &format!("{base}/token"),
        move |url| {
            let url = Url::parse(&url).expect("fixture authorization URL");
            let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
            {
                let mut fixture = state.lock().unwrap();
                fixture.challenge = pairs.get("code_challenge").cloned();
                fixture.scope = pairs.get("scope").cloned();
            }
            let redirect = Url::parse(&pairs["redirect_uri"]).expect("fixture callback URL");
            let target = redirect
                .socket_addrs(|| None)
                .expect("fixture callback address")[0];
            if let Ok(mut socket) = std::net::TcpStream::connect(target) {
                let _ = write!(
                    socket,
                    "GET /?state={}&code=fixture-code HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    pairs["state"]
                );
            }
        },
        Some(&base),
    )?;
    mock.state.lock().unwrap().report = true;
    api._fixture = Some(mock);
    Ok((api, channel))
}

#[test]
fn only_accept_unique_matching_callback() {
    let parse = |q: &str| callback(&format!("GET /?{q} HTTP/1.1\r\n"), "expected");
    assert_eq!(
        parse("state=expected&code=x%2By").unwrap().as_deref(),
        Some("x+y")
    );
    assert!(parse("state=expected&error=denied").unwrap().is_none());
    for q in [
        "state=wrong&code=x",
        "code=x",
        "state=expected&state=wrong&code=x",
        "state=expected&code=a&code=b",
    ] {
        assert!(parse(q).is_err());
    }
}
