//! Host-only authenticated transport for reviewed temporary carousel images.
use super::{STAGING_TTL, StagedPhoto, valid_staging_origin};
use anyhow::{Result, ensure};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use std::time::Duration;

const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024;

/// Credentials remain in host memory and are never returned in errors.
pub struct StagingClient {
    origin: String,
    authorization: HeaderValue,
    client: reqwest::Client,
}

impl StagingClient {
    pub fn new(origin: &str, bearer: &str) -> Result<Self> {
        Self::create(origin, bearer, cfg!(test))
    }

    #[cfg(any(test, all(feature = "publisher-loopback", debug_assertions)))]
    pub(super) fn new_fixture(origin: &str, bearer: &str) -> Result<Self> {
        Self::create(origin, bearer, true)
    }

    fn create(origin: &str, bearer: &str, allow_loopback: bool) -> Result<Self> {
        ensure!(
            valid_staging_origin(origin, allow_loopback),
            "Invalid staging origin"
        );
        ensure!(
            !bearer.is_empty()
                && bearer.len() <= 4096
                && bearer.bytes().all(|b| (0x21..=0x7e).contains(&b)),
            "Invalid staging credential"
        );
        let mut authorization = HeaderValue::from_str(&format!("Bearer {bearer}"))
            .map_err(|_| anyhow::anyhow!("Invalid staging credential"))?;
        authorization.set_sensitive(true);
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| anyhow::anyhow!("Cannot initialize staging transport"))?;
        Ok(Self {
            origin: origin.into(),
            authorization,
            client,
        })
    }

    pub async fn stage(
        &self,
        key: &str,
        index: usize,
        jpeg: &[u8],
        ttl_secs: u64,
    ) -> Result<StagedPhoto> {
        validate_key(key)?;
        ensure!(
            index < 3 && ttl_secs == STAGING_TTL,
            "Invalid staging request"
        );
        ensure!(
            !jpeg.is_empty() && jpeg.len() <= MAX_IMAGE_BYTES,
            "Invalid staged image size"
        );
        let url = format!("{}/stage/{index}/{key}/{ttl_secs}", self.origin);
        let response = self
            .client
            .post(url)
            .header(AUTHORIZATION, self.authorization.clone())
            .header(reqwest::header::CONTENT_TYPE, "image/jpeg")
            .body(jpeg.to_vec())
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Temporary photo staging failed"))?;
        let value = read_response(response).await?;
        let photo = StagedPhoto {
            url: value
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Invalid staging response"))?
                .to_owned(),
            expires_at: value
                .get("expires_at")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow::anyhow!("Invalid staging response"))?,
        };
        photo.validate(&self.origin)?;
        Ok(photo)
    }

    pub async fn retire(&self, key: &str) -> Result<()> {
        validate_key(key)?;
        let url = format!("{}/retire/{key}", self.origin);
        let response = self
            .client
            .post(url)
            .header(AUTHORIZATION, self.authorization.clone())
            .body(Vec::new())
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Temporary photo cleanup failed"))?;
        let value = read_response(response).await?;
        ensure!(
            value.get("retired").and_then(|v| v.as_bool()) == Some(true),
            "Temporary photo cleanup failed"
        );
        Ok(())
    }
}

fn validate_key(key: &str) -> Result<()> {
    ensure!(
        key.len() == 64
            && key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "Invalid staging key"
    );
    Ok(())
}

async fn read_response(mut response: reqwest::Response) -> Result<serde_json::Value> {
    ensure!(
        response.status().is_success(),
        "Staging service rejected request"
    );
    ensure!(
        response
            .content_length()
            .is_none_or(|n| n <= MAX_RESPONSE_BYTES as u64),
        "Staging response too large"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("Staging response failed"))?
    {
        ensure!(
            chunk.len() <= MAX_RESPONSE_BYTES - bytes.len(),
            "Staging response too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("Invalid staging response"))
}
