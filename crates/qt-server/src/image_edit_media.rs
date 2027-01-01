//! Multipart encoding for the stable-diffusion.cpp image-edit endpoint.

use hyper::body::Bytes;
use hyper::{StatusCode, header::HeaderValue};
use rand::{Rng as _, distr::Alphanumeric};
use serde_json::{Map, Value};

use crate::media_assets::MediaAssets;

pub(crate) async fn multipart(
    assets: &MediaAssets,
    payload: &Map<String, Value>,
    limit: usize,
) -> Result<(HeaderValue, Bytes), (StatusCode, String)> {
    let prompt = payload
        .get("prompt")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or((StatusCode::BAD_REQUEST, "prompt is required".into()))?;
    let mut refs = Vec::new();
    if let Some(value) = payload
        .get("images")
        .or_else(|| payload.get("image[]"))
        .or_else(|| payload.get("image"))
    {
        if let Some(images) = value.as_array() {
            for image in images {
                refs.push(("image[]", ref_id(image)?));
            }
        } else {
            refs.push(("image[]", ref_id(value)?));
        }
    }
    if refs.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "image is required".into()));
    }
    if let Some(v) = payload.get("mask") {
        refs.push(("mask", ref_id(v)?));
    }

    let boundary: String = format!(
        "qt-{}",
        rand::rng()
            .sample_iter(Alphanumeric)
            .take(24)
            .map(char::from)
            .collect::<String>()
    );
    let mut out = Vec::new();
    for (field, id) in refs {
        let asset = assets.resolve(id).await?;
        if !asset.mime.starts_with("image/") {
            return Err((
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "Only image assets are accepted".into(),
            ));
        }
        let filename = asset
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or((StatusCode::BAD_REQUEST, "Invalid image filename".into()))?;
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: {}\r\n\r\n",
            asset.mime
        );
        let size = tokio::fs::metadata(&asset.path)
            .await
            .map_err(|_| {
                (
                    StatusCode::NOT_FOUND,
                    "Uploaded image is unavailable".into(),
                )
            })?
            .len();
        let bytes = usize::try_from(size).unwrap_or(usize::MAX);
        if out
            .len()
            .saturating_add(head.len())
            .saturating_add(bytes)
            .saturating_add(2)
            > limit
        {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("Multipart body exceeds {limit} bytes"),
            ));
        }
        let data = tokio::fs::read(&asset.path).await.map_err(|_| {
            (
                StatusCode::NOT_FOUND,
                "Uploaded image is unavailable".into(),
            )
        })?;
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(&data);
        out.extend_from_slice(b"\r\n");
    }
    append_text(&mut out, &boundary, "prompt", prompt, limit)?;
    for key in ["size", "output_format"] {
        if let Some(value) = payload.get(key) {
            let value = value
                .as_str()
                .ok_or((StatusCode::BAD_REQUEST, format!("{key} must be a string")))?;
            append_text(&mut out, &boundary, key, value, limit)?;
        }
    }
    for key in ["n", "output_compression"] {
        if let Some(value) = payload.get(key) {
            let value = value.as_u64().ok_or((
                StatusCode::BAD_REQUEST,
                format!("{key} must be a non-negative integer"),
            ))?;
            append_text(&mut out, &boundary, key, &value.to_string(), limit)?;
        }
    }
    if out.len().saturating_add(boundary.len() + 8) > limit {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("Multipart body exceeds {limit} bytes"),
        ));
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let ct = HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}")).map_err(
        |_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid multipart boundary".into(),
            )
        },
    )?;
    Ok((ct, Bytes::from(out)))
}

fn ref_id(value: &Value) -> Result<&str, (StatusCode, String)> {
    value
        .as_object()
        .filter(|object| object.len() == 1)
        .and_then(|object| object.get("asset_id"))
        .and_then(Value::as_str)
        .ok_or((
            StatusCode::BAD_REQUEST,
            "Expected an object with a string asset_id".into(),
        ))
}

fn append_text(
    out: &mut Vec<u8>,
    boundary: &str,
    name: &str,
    value: &str,
    limit: usize,
) -> Result<(), (StatusCode, String)> {
    let part = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
    );
    if out.len().saturating_add(part.len()) > limit {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("Multipart body exceeds {limit} bytes"),
        ));
    }
    out.extend_from_slice(part.as_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn sends_all_images_and_the_mask_in_native_fields() {
        let root = tempfile::tempdir().unwrap();
        let assets = MediaAssets::new(root.path().to_path_buf(), 4096);
        let ids = ["a".repeat(32), "b".repeat(32), "c".repeat(32)];
        for (id, contents) in ids.iter().zip(["front", "side", "mask"]) {
            tokio::fs::write(root.path().join(format!("{id}.meta")), "image/png")
                .await
                .unwrap();
            tokio::fs::write(root.path().join(format!("{id}.png")), contents)
                .await
                .unwrap();
        }
        let payload = json!({
            "prompt": "Keep the silhouette.",
            "images": [{"asset_id": ids[0]}, {"asset_id": ids[1]}],
            "mask": {"asset_id": ids[2]}
        });
        let (content_type, bytes) = multipart(&assets, payload.as_object().unwrap(), 4096)
            .await
            .unwrap();
        assert!(
            content_type
                .to_str()
                .unwrap()
                .starts_with("multipart/form-data; boundary=qt-")
        );
        let text = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(text.matches("name=\"image[]\"").count(), 2);
        assert!(text.contains("name=\"mask\""));
        assert!(text.find("\r\nfront\r\n").unwrap() < text.find("\r\nside\r\n").unwrap());
        assert!(!text.contains("name=\"size\""));
        assert_eq!(
            multipart(&assets, payload.as_object().unwrap(), 32)
                .await
                .unwrap_err()
                .0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }
}
