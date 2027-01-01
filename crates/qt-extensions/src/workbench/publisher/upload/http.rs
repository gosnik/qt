//! Authenticated requests for the fixed YouTube origin. No redirects, URL
//! strings, service response bodies or credentials escape into error reports.
use super::*;
use reqwest::{Client, RequestBuilder, Url, header};
use serde_json::{Value, json};
use std::time::Duration;

const GOOGLE: &str = "https://youtube.googleapis.com";
const LIMIT: usize = 1024 * 1024;
const TRACK_NAME: &str = "QT captions";

pub struct YouTube {
    client: Client,
    base: String,
    token: String,
    pub(super) captions: bool,
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    pub(super) _fixture: Option<super::mock::Mock>,
}

pub(super) enum Ack {
    Offset(u64),
    Created(String),
}

struct Reply {
    status: u16,
    headers: header::HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn data(&self) -> Result<Value> {
        ensure!(
            (200..300).contains(&self.status),
            "YouTube request returned HTTP {}",
            self.status
        );
        serde_json::from_slice(&self.body).map_err(|_| anyhow::anyhow!("Invalid YouTube response"))
    }
}

impl YouTube {
    pub fn google(token: String, captions: bool) -> Result<Self> {
        ensure!(!token.is_empty(), "Sign in to YouTube");
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(90))
                .build()?,
            base: GOOGLE.into(),
            token,
            captions,
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            _fixture: None,
        })
    }

    #[cfg(any(test, all(feature = "publisher-loopback", debug_assertions)))]
    pub(super) fn fixture(base: &str) -> Self {
        assert!(base.starts_with("http://127.0.0.1:"));
        Self {
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(4))
                .build()
                .unwrap(),
            base: base.into(),
            token: "fixture-token".into(),
            captions: true,
            #[cfg(all(feature = "publisher-loopback", debug_assertions))]
            _fixture: None,
        }
    }

    fn session_url(&self, raw: &str) -> Result<Url> {
        let url = Url::parse(raw).map_err(|_| anyhow::anyhow!("Invalid resumable session"))?;
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && (url.origin() == Url::parse(&self.base)?.origin()
                    || (self.base == GOOGLE
                        && url.origin().ascii_serialization() == "https://www.googleapis.com")),
            "Unexpected upload session origin"
        );
        Ok(url)
    }

    fn request(&self, builder: RequestBuilder) -> Result<Reply> {
        self.request_bounded(builder, LIMIT)
    }

    fn request_bounded(&self, builder: RequestBuilder, limit: usize) -> Result<Reply> {
        let req = builder.bearer_auth(&self.token);
        let runtime =
            tokio::runtime::Handle::try_current().context("Publisher needs the host runtime")?;
        runtime.block_on(async {
            let mut response = req.send().await.map_err(|_| {
                anyhow::anyhow!("YouTube transport interrupted. Check the existing job.")
            })?;
            let mut reply = Reply {
                status: response.status().as_u16(),
                headers: response.headers().clone(),
                body: Vec::new(),
            };
            while let Some(bytes) = response
                .chunk()
                .await
                .map_err(|_| anyhow::anyhow!("YouTube response interrupted"))?
            {
                ensure!(
                    bytes.len() <= limit - reply.body.len(),
                    "Oversized YouTube response"
                );
                reply.body.extend_from_slice(&bytes);
            }
            Ok(reply)
        })
    }

    /// Call from a blocking worker inside QT's Tokio runtime.
    pub fn channel(&self) -> Result<Channel> {
        let data = self
            .request(
                self.client
                    .get(format!("{}/youtube/v3/channels", self.base))
                    .query(&[("part", "snippet"), ("mine", "true")]),
            )?
            .data()?;
        let items = data["items"].as_array().context("No authorized channel")?;
        ensure!(
            items.len() == 1 && data.get("nextPageToken").is_none(),
            "Select exactly one YouTube channel"
        );
        let id = items[0]["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Missing channel ID")?;
        Ok(Channel {
            id: id.into(),
            title: items[0]["snippet"]["title"].as_str().unwrap_or(id).into(),
            authority: digest(self.base.as_bytes()),
        })
    }

    pub(super) fn start(&self, payload: &Value, length: u64, mime: &str) -> Result<String> {
        let reply = self.request(
            self.client
                .post(format!("{}/upload/youtube/v3/videos", self.base))
                .query(&[
                    ("uploadType", "resumable"),
                    ("part", "snippet,status"),
                    ("notifySubscribers", "false"),
                ])
                .header("X-Upload-Content-Length", length)
                .header("X-Upload-Content-Type", mime)
                .json(payload),
        )?;
        ensure!(
            (200..300).contains(&reply.status),
            "Upload initiation failed (HTTP {})",
            reply.status
        );
        let raw = reply
            .headers
            .get(header::LOCATION)
            .context("Missing session location")?
            .to_str()?;
        ensure!(raw.len() <= 8192, "Oversized session location");
        Ok(self.session_url(raw)?.into())
    }

    pub(super) fn put(
        &self,
        session: &str,
        total: u64,
        offset: u64,
        body: Vec<u8>,
        mime: &str,
    ) -> Result<Ack> {
        let range = if body.is_empty() {
            format!("bytes */{total}")
        } else {
            format!("bytes {offset}-{}/{total}", offset + body.len() as u64 - 1)
        };
        let reply = self.request(
            self.client
                .put(self.session_url(session)?)
                .header(header::CONTENT_RANGE, range)
                .header(header::CONTENT_LENGTH, body.len())
                .header(header::CONTENT_TYPE, mime)
                .body(body),
        )?;
        if reply.status == 308 {
            let next = match reply.headers.get(header::RANGE) {
                Some(r) => r
                    .to_str()?
                    .strip_prefix("bytes=0-")
                    .context("Invalid acknowledged range")?
                    .parse::<u64>()?
                    .checked_add(1)
                    .context("Invalid upload offset")?,
                None => 0,
            };
            ensure!(next < total, "Completion needs reconciliation");
            return Ok(Ack::Offset(next));
        }
        let data = reply.data()?;
        let id = data["id"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
            .context("Missing video ID. Reconcile the same session.")?;
        Ok(Ack::Created(id.into()))
    }

    pub(super) fn verify(&self, id: &str, channel: &str, payload: &Value) -> Result<String> {
        let data = self
            .request(
                self.client
                    .get(format!("{}/youtube/v3/videos", self.base))
                    .query(&[("part", "snippet,status,processingDetails"), ("id", id)]),
            )?
            .data()?;
        let video = &data["items"][0];
        ensure!(
            video["id"] == id && video["snippet"]["channelId"] == channel,
            "Remote video ID or owner mismatch"
        );
        let status = &video["status"];
        ensure!(
            status["privacyStatus"] == "private" && status.get("publishAt").is_none(),
            "Remote video is not unscheduled and private"
        );
        for key in ["title", "description", "defaultLanguage"] {
            ensure!(
                video["snippet"][key] == payload["snippet"][key],
                "Remote {key} differs from review"
            );
        }
        for key in ["selfDeclaredMadeForKids", "containsSyntheticMedia"] {
            ensure!(
                status[key] == payload["status"][key],
                "Remote {key} differs from review"
            );
        }
        ensure!(
            !matches!(
                status["uploadStatus"].as_str(),
                Some("rejected" | "deleted" | "failed")
            ),
            "Remote upload failed"
        );
        let processing = video["processingDetails"]["processingStatus"]
            .as_str()
            .context("Missing processing status")?;
        ensure!(
            matches!(
                processing,
                "processing" | "succeeded" | "failed" | "terminated"
            ),
            "Unknown processing status"
        );
        Ok(processing.into())
    }

    pub(super) fn thumbnail(&self, id: &str, body: Vec<u8>, png: bool) -> Result<()> {
        let reply = self.request(
            self.client
                .post(format!("{}/upload/youtube/v3/thumbnails/set", self.base))
                .query(&[("videoId", id), ("uploadType", "media")])
                .header(
                    header::CONTENT_TYPE,
                    if png { "image/png" } else { "image/jpeg" },
                )
                .body(body),
        )?;
        ensure!(
            reply.data()?["items"][0].is_object(),
            "Missing thumbnail receipt"
        );
        Ok(())
    }

    /// List metadata first. Never take a download URL from a remote reply.
    /// A lost insert receipt can be recovered only from a unique exact match.
    pub(super) fn check_captions(
        &self,
        video: &str,
        language: &str,
        expected: Option<&str>,
        prepared: &Prepared,
    ) -> Result<String> {
        use super::super::{Format, Transcript};
        ensure!(self.captions, "Caption permission missing");
        let data = self
            .request(
                self.client
                    .get(format!("{}/youtube/v3/captions", self.base))
                    .query(&[("part", "snippet"), ("videoId", video)]),
            )?
            .data()?;
        ensure!(
            data.get("nextPageToken").is_none(),
            "Incomplete caption list"
        );
        let mut tracks = data["items"]
            .as_array()
            .context("Missing caption list")?
            .iter()
            .filter(|item| {
                let s = &item["snippet"];
                s["videoId"] == video && s["language"] == language && s["name"] == TRACK_NAME
            });
        let track = tracks
            .next()
            .context("No matching caption track yet. Check again or inspect YouTube Studio.")?;
        ensure!(
            tracks.next().is_none(),
            "Multiple matching tracks. Inspect YouTube Studio."
        );
        let id = track["id"]
            .as_str()
            .filter(|s| valid_track_id(s))
            .context("Invalid caption ID")?;
        ensure!(
            expected.is_none_or(|known| known == id),
            "Caption ID differs from the saved receipt"
        );
        let snippet = &track["snippet"];
        ensure!(
            snippet["trackKind"] == "standard" && snippet["isDraft"] == false,
            "Expected a published standard caption track"
        );
        ensure!(
            snippet["status"] == "serving",
            "Captions are not ready. Check processing in YouTube Studio."
        );
        let mut url = Url::parse(&format!("{}/youtube/v3/captions", self.base))?;
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("Invalid caption endpoint"))?
            .push(id);
        let response = self.request_bounded(
            self.client.get(url).query(&[("tfmt", "srt")]),
            4 * 1024 * 1024,
        )?;
        ensure!(
            response.status == 200,
            "Caption download returned HTTP {}",
            response.status
        );
        let actual = Transcript::parse(&response.body, Format::Srt, prepared.duration_ms())
            .map_err(|_| {
                anyhow::anyhow!("Cannot compare the downloaded caption timing and text")
            })?;
        ensure!(
            actual.cues() == prepared.transcript().cues(),
            "Caption timing or text differs from the reviewed transcript"
        );
        Ok(id.into())
    }

    pub(super) fn captions(&self, id: &str, language: &str, text: &str) -> Result<Option<String>> {
        ensure!(self.captions, "Caption permission missing");
        let boundary = format!("qt-{:032x}", rand::random::<u128>());
        let metadata =
            json!({"snippet":{"videoId":id,"language":language,"name":TRACK_NAME,"isDraft":false}});
        let body = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n{text}\r\n--{boundary}--\r\n"
        );
        let reply = self.request(
            self.client
                .post(format!("{}/upload/youtube/v3/captions", self.base))
                .query(&[("part", "snippet"), ("uploadType", "multipart")])
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/related; boundary={boundary}"),
                )
                .body(body),
        )?;
        // An explicit rejection permits a fresh attempt. Transport loss,
        // conflicts and server errors may hide an already-created track.
        if matches!(reply.status, 400 | 401 | 403 | 404 | 429) {
            return Ok(None);
        }
        let data = reply.data()?;
        ensure!(
            data["snippet"]["videoId"] == id && data["snippet"]["language"] == language,
            "Caption receipt mismatch"
        );
        Ok(Some(
            data["id"]
                .as_str()
                .filter(|s| valid_track_id(s))
                .context("Caption response missing ID")?
                .to_owned(),
        ))
    }
}

fn valid_track_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
}
