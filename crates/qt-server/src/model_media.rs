//! Translate Qt upload references to the media fields a local worker expects.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use hyper::StatusCode;
use qt_core::workflow::providers::{supra, turnaround};
use serde_json::{Map, Value};

use crate::media_assets::{MediaAsset, MediaAssets};

type Error = (StatusCode, String);

fn invalid(message: impl Into<String>) -> Error {
    (StatusCode::BAD_REQUEST, message.into())
}

fn asset_reference(map: &Map<String, Value>) -> bool {
    map.contains_key("asset_id")
        && (map.len() == 1 || (map.len() == 2 && map.contains_key("encoding")))
}

pub(crate) fn contains_asset(value: &Value) -> bool {
    match value {
        Value::Object(map) => asset_reference(map) || map.values().any(contains_asset),
        Value::Array(items) => items.iter().any(contains_asset),
        _ => false,
    }
}

pub(crate) async fn resolve(
    payload: &mut Map<String, Value>,
    assets: &MediaAssets,
    worker: &str,
    path: &str,
    limit: usize,
) -> Result<(), Error> {
    let mut remaining = limit;
    let archive = match (worker, path) {
        (supra::WORKER | supra::BUNDLE_WORKER, supra::ROUTE) => {
            Some(("bundle", supra::BUNDLE_MIME))
        }
        (turnaround::WORKER, turnaround::ROUTE) => Some(("views", turnaround::BUNDLE_MIME)),
        _ => None,
    };
    if worker == supra::PREPARE_WORKER && path == supra::PREPARE_ROUTE {
        let upload = payload
            .get_mut("image")
            .ok_or_else(|| invalid("Expected an image upload reference"))?;
        if !upload.as_object().is_some_and(asset_reference) || upload.get("encoding").is_some() {
            return Err(invalid("Expected an image upload reference"));
        }
        return resolve_image(upload, assets, &mut remaining).await;
    }
    if let Some((field, mime)) = archive {
        let upload = payload
            .get_mut(field)
            .ok_or_else(|| invalid(format!("Expected a {field} upload reference")))?;
        if !upload.as_object().is_some_and(asset_reference) || upload.get("encoding").is_some() {
            return Err(invalid(format!("Expected a {field} upload reference")));
        }
        return inline_asset(upload, assets, &mut remaining, Some(mime)).await;
    }
    if worker == "magi2" {
        for (key, mime) in [("first_frame", "image/"), ("guide_audio", "audio/")] {
            if let Some(value) = payload.get_mut(key) {
                resolve_path(value, assets, mime).await?;
            }
        }
        if let Some(value) = payload.get_mut("references") {
            let groups = value
                .as_array_mut()
                .ok_or_else(|| invalid("references must be an array"))?;
            if groups.len() > 70 {
                return Err(invalid("Too many reference groups"));
            }
            let mut counts = [0; 3];
            let valid = [
                ("image", "image/"),
                ("video", "video/"),
                ("audio", "audio/"),
            ];
            for group in groups {
                let group = group
                    .as_object_mut()
                    .ok_or_else(|| invalid("Reference groups must be objects"))?;
                if group.keys().any(|key| {
                    !matches!(
                        key.as_str(),
                        "image" | "video" | "audio" | "include_video_audio"
                    )
                }) {
                    return Err(invalid("Unknown reference media field"));
                }
                for (index, (key, mime)) in valid.iter().enumerate() {
                    if let Some(value) = group.get_mut(*key) {
                        counts[index] += 1;
                        resolve_path(value, assets, mime).await?;
                    }
                }
            }
            if counts[0] > 50 || counts[1] > 10 || counts[2] > 10 {
                return Err(invalid("Too many reference images, videos or audio clips"));
            }
        }
        return Ok(());
    }

    if worker == "voxcpm" {
        for key in ["reference_audio", "prompt_audio"] {
            if let Some(value) = payload.get_mut(key) {
                resolve_path(value, assets, "audio/").await?;
            }
        }
    }

    for value in payload.values_mut() {
        inline_asset(value, assets, &mut remaining, None).await?;
    }
    Ok(())
}

async fn resolve_image(
    value: &mut Value,
    assets: &MediaAssets,
    remaining: &mut usize,
) -> Result<(), Error> {
    let asset = lookup(value, assets).await?;
    if !matches!(
        asset.mime.as_str(),
        "image/png" | "image/jpeg" | "image/webp"
    ) {
        return Err(invalid("This input requires a PNG, JPEG or WebP image"));
    }
    *value = Value::String(encode_asset(&asset, remaining, true).await?);
    Ok(())
}

async fn resolve_path(value: &mut Value, assets: &MediaAssets, mime: &str) -> Result<(), Error> {
    if value.get("encoding").is_some() {
        return Err(invalid(
            "This media field accepts an asset_id without encoding",
        ));
    }
    let asset = lookup(value, assets).await?;
    if !asset.mime.starts_with(mime) {
        return Err(invalid(format!("This input requires a {mime} media file")));
    }
    *value = Value::String(
        asset
            .path
            .to_str()
            .ok_or_else(|| invalid("Uploaded file path is not UTF-8"))?
            .to_owned(),
    );
    Ok(())
}

async fn lookup(value: &Value, assets: &MediaAssets) -> Result<MediaAsset, Error> {
    let id = value
        .as_object()
        .filter(|map| asset_reference(map))
        .and_then(|map| map.get("asset_id"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("Expected an object with a string asset_id"))?;
    assets.resolve(id).await
}

async fn inline_asset(
    value: &mut Value,
    assets: &MediaAssets,
    remaining: &mut usize,
    archive_mime: Option<&str>,
) -> Result<(), Error> {
    match value {
        Value::Object(map) if asset_reference(map) => {
            let use_data_url = match map.get("encoding") {
                None => true,
                Some(Value::String(encoding)) if encoding == "data_url" => true,
                Some(Value::String(encoding)) if encoding == "base64" => false,
                _ => return Err(invalid("Media encoding must be data_url or base64")),
            };
            let asset = lookup(value, assets).await?;
            let is_archive = matches!(
                asset.mime.as_str(),
                supra::BUNDLE_MIME | turnaround::BUNDLE_MIME
            );
            if archive_mime.map_or(is_archive, |expected| asset.mime != expected) {
                return Err(invalid("Uploaded archive does not match the worker route"));
            }
            *value = Value::String(encode_asset(&asset, remaining, use_data_url).await?);
        }
        Value::Object(map) => {
            for child in map.values_mut() {
                Box::pin(inline_asset(child, assets, remaining, archive_mime)).await?;
            }
        }
        Value::Array(items) => {
            for child in items {
                Box::pin(inline_asset(child, assets, remaining, archive_mime)).await?;
            }
        }
        _ => {}
    }
    Ok(())
}

async fn encode_asset(
    asset: &MediaAsset,
    remaining: &mut usize,
    use_data_url: bool,
) -> Result<String, Error> {
    let size = tokio::fs::metadata(&asset.path)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "Uploaded file is unavailable".into()))?
        .len();
    let encoded = size.div_ceil(3).saturating_mul(4);
    let bytes = usize::try_from(encoded)
        .unwrap_or(usize::MAX)
        .saturating_add(if use_data_url {
            asset.mime.len() + "data:;base64,".len()
        } else {
            0
        });
    *remaining = remaining.checked_sub(bytes).ok_or((
        StatusCode::PAYLOAD_TOO_LARGE,
        "Uploaded files exceed the worker request limit".into(),
    ))?;
    let data = tokio::fs::read(&asset.path)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "Uploaded file is unavailable".into()))?;
    let data = STANDARD.encode(data);
    Ok(if use_data_url {
        format!("data:{};base64,{data}", asset.mime)
    } else {
        data
    })
}
