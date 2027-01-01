use super::*;
use serde_json::{Value, json};

/// Run the debug-only fixture independently of the desktop process.
#[cfg(all(feature = "publisher-loopback", debug_assertions))]
pub fn serve_fixture() -> Result<()> {
    use std::io::Write;

    let mock = mock::Mock::start();
    mock.state
        .lock()
        .map_err(|_| anyhow::anyhow!("Fixture unavailable"))?
        .lose_reply = true;
    let port = mock
        .base
        .strip_prefix("http://127.0.0.1:")
        .context("Invalid fixture address")?;
    println!("{port}");
    std::io::stdout().flush()?;
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
    let state = mock
        .state
        .lock()
        .map_err(|_| anyhow::anyhow!("Fixture unavailable"))?;
    eprintln!(
        "qt-carousel-fixture stages={} retired={} children={} parents={} posts={}",
        state.stage_requests.len(),
        state.retire_requests.len(),
        state.children.len(),
        state.parents.len(),
        state.posts
    );
    Ok(())
}

impl mock::Mock {
    fn send(&self, path: &str, body: Option<Vec<u8>>) -> Result<Value> {
        assert!(self.base.starts_with("http://127.0.0.1:"));
        let url = format!("{}{path}", self.base);
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(3))
            .build()?;
        let request = match body {
            None => client.get(url),
            Some(bytes) => client.post(url).body(bytes),
        };
        tokio::runtime::Handle::current()
            .block_on(async { Ok(request.send().await?.error_for_status()?.json().await?) })
    }
    fn create(&self, path: &str, data: Value) -> Result<String> {
        Ok(self.send(path, Some(serde_json::to_vec(&data)?))?["id"]
            .as_str()
            .context("Missing ID")?
            .into())
    }
}
impl Service for mock::Mock {
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    fn loopback_fixture(&self) -> bool {
        true
    }

    fn account(&self) -> Result<Account> {
        Ok(serde_json::from_value(self.send("/account", None)?)?)
    }
    fn staging_origin(&self) -> &str {
        &self.base
    }
    fn stage(&self, key: &str, index: usize, jpeg: &[u8], ttl_secs: u64) -> Result<StagedPhoto> {
        let service = staging::StagingClient::new_fixture(&self.base, "stage-only-fixture")?;
        tokio::runtime::Handle::current().block_on(service.stage(key, index, jpeg, ttl_secs))
    }
    fn retire(&self, key: &str) -> Result<()> {
        let service = staging::StagingClient::new_fixture(&self.base, "stage-only-fixture")?;
        tokio::runtime::Handle::current().block_on(service.retire(key))
    }
    fn child(&self, url: &str, alt: &str) -> Result<String> {
        self.create(
            "/child",
            json!({"image_url":url,"alt_text":alt,"is_carousel_item":true}),
        )
    }
    fn parent(&self, children: &[String], caption: &str) -> Result<String> {
        self.create(
            "/parent",
            json!({"children":children,"caption":caption,"media_type":"CAROUSEL"}),
        )
    }
    fn status(&self, id: &str) -> Result<Status> {
        match self.send(&format!("/status/{id}"), None)?["status"].as_str() {
            Some("FINISHED") => Ok(Status::Ready),
            Some("EXPIRED") => Ok(Status::Expired),
            Some("PUBLISHED") => Ok(Status::Published),
            _ => anyhow::bail!("Unexpected status"),
        }
    }
    fn publish(&self, parent: &str) -> Result<String> {
        self.create("/publish", json!({"creation_id":parent}))
    }
    fn resolve(&self, parent: &str) -> Result<Receipt> {
        let receipt = serde_json::from_value(self.send(&format!("/post/{parent}"), None)?)?;
        #[cfg(all(feature = "publisher-loopback", debug_assertions))]
        if self.is_local_server()
            && let Ok(state) = self.state.lock()
        {
            eprintln!(
                "qt-carousel-fixture stages={} retired={} children={} parents={} posts={}",
                state.stage_requests.len(),
                state.retire_requests.len(),
                state.children.len(),
                state.parents.len(),
                state.posts
            );
        }
        Ok(receipt)
    }
}
