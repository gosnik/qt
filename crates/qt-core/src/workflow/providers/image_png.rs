//! Local image normalization adapter.  This deliberately has no provider
//! dependency: it makes image inputs deterministic before dispatch.
use std::{
    collections::BTreeMap,
    io::{Cursor, Seek as _},
};

use anyhow::{Context, Result, ensure};
use image::{ImageFormat, ImageReader};

use super::{input, output, schema, value};
use crate::workflow::{
    Count, Node, NodeInvocation, NodeReceipt, Operation, WorkflowStore, WorkflowValue,
};

pub const WORKER: &str = "image";
pub const CONVERT: &str = "normalize-png";
const MAX_SOURCE: u64 = 64 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;

pub fn node() -> Node {
    let mut contract = schema("image/normalize-png-v1");
    contract.inputs.insert(
        "image".into(),
        input(
            "Image",
            value("image", &["image/jpeg", "image/webp", "image/png"]),
            Count::ONE,
        ),
    );
    contract.outputs.insert(
        "image".into(),
        output("PNG image", value("image", &["image/png"])),
    );
    Node {
        title: "Normalize PNG".into(),
        operation: Operation::Adapter {
            adapter: WORKER.into(),
            operation: CONVERT.into(),
        },
        schema: contract,
        parameters: BTreeMap::new(),
        previous_settings: vec![],
        prompts: BTreeMap::new(),
        input_values: BTreeMap::new(),
    }
}

pub async fn convert(store: WorkflowStore, call: NodeInvocation) -> Result<NodeReceipt> {
    let expected = node();
    ensure!(
        call.operation == expected.operation && call.schema == expected.schema,
        "The PNG normalization node needs a schema update"
    );
    let Some(
        [
            WorkflowValue::Artifact {
                asset,
                kind,
                format,
                ..
            },
        ],
    ) = call.inputs.get("image").map(Vec::as_slice)
    else {
        anyhow::bail!("PNG normalization requires one image artifact");
    };
    let expected = match (kind.as_str(), format.as_str()) {
        ("image", "image/png") => ImageFormat::Png,
        ("image", "image/jpeg") => ImageFormat::Jpeg,
        ("image", "image/webp") => ImageFormat::WebP,
        _ => anyhow::bail!("Unsupported image format"),
    };
    ensure!(asset.len() <= MAX_SOURCE, "Image exceeds 64 MiB");
    let asset = asset.clone();
    let cancel = call.cancel;
    let output = tokio::task::spawn_blocking(move || {
        ensure!(!cancel.is_cancelled(), "Image normalization cancelled");
        let mut source = Vec::with_capacity(asset.len() as usize);
        store.copy_asset(&asset, &mut source)?;
        let mut reader = ImageReader::new(Cursor::new(source))
            .with_guessed_format()
            .context("Invalid image data")?;
        ensure!(
            reader.format() == Some(expected),
            "Image bytes do not match the declared format"
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_DIMENSION);
        limits.max_image_height = Some(MAX_DIMENSION);
        reader.limits(limits);
        let image = reader.decode().context("Unable to decode image")?;
        ensure!(!cancel.is_cancelled(), "Image normalization cancelled");
        let mut png = tempfile::tempfile()?;
        image
            .write_to(&mut png, ImageFormat::Png)
            .context("Unable to encode PNG")?;
        ensure!(
            png.metadata()?.len() <= MAX_SOURCE,
            "Converted PNG exceeds 64 MiB"
        );
        ensure!(!cancel.is_cancelled(), "Image normalization cancelled");
        png.rewind()?;
        store.retain_asset(png)
    })
    .await??;
    Ok(NodeReceipt {
        job_id: None,
        outputs: [(
            "image".into(),
            WorkflowValue::Artifact {
                asset: output,
                kind: "image".into(),
                format: "image/png".into(),
                metadata: BTreeMap::new(),
                items: None,
            },
        )]
        .into(),
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::workflow::{Endpoint, Link, LinkState, Position, RunRequest, RunStatus, Workflow};

    #[tokio::test]
    async fn explicitly_inserted_converter_repairs_a_jpeg_to_png_link() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::open(
            &crate::AgentHome::new(temp.path().join("agent")),
            temp.path(),
        )
        .unwrap();
        let mut image = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 3, image::Rgb([20, 100, 80]))
            .write_to(&mut image, ImageFormat::Jpeg)
            .unwrap();
        let source_asset = store.retain_asset(image.get_ref().as_slice()).unwrap();
        let mut source = node();
        source.operation = Operation::Input;
        source.schema.inputs.clear();
        source.schema.outputs.insert(
            "image".into(),
            output("JPEG", value("image", &["image/jpeg"])),
        );
        let mut destination = node();
        destination.operation = Operation::Output;
        destination.schema.inputs.insert(
            "image".into(),
            input("PNG", value("image", &["image/png"]), Count::ONE),
        );
        let endpoint = |node: &str| Endpoint {
            node: node.into(),
            port: "image".into(),
        };
        let original_link = Link {
            from: endpoint("source"),
            to: endpoint("target"),
        };
        let mut draft = Workflow::new("Conversion");
        draft.nodes.insert("source".into(), source);
        draft.nodes.insert("target".into(), destination);
        draft.links.push(original_link.clone());
        assert!(matches!(
            draft.link_states().as_slice(),
            [LinkState::Repair(_)]
        ));
        let document = draft
            .preview_adapter_on_link(
                &original_link,
                "png".into(),
                node(),
                Position { x: 0.0, y: 0.0 },
            )
            .unwrap();
        assert_eq!(draft.links, [original_link]);
        assert_eq!(
            document.plan("target").unwrap().order,
            ["source", "png", "target"]
        );

        let inputs = [(
            "source".into(),
            [(
                "image".into(),
                WorkflowValue::Artifact {
                    asset: source_asset,
                    kind: "image".into(),
                    format: "image/jpeg".into(),
                    metadata: BTreeMap::new(),
                    items: None,
                },
            )]
            .into(),
        )]
        .into();
        let cancel = tokio_util::sync::CancellationToken::new();
        let run = store
            .run(
                RunRequest {
                    workflow_id: "format".into(),
                    document,
                    target: "target".into(),
                    inputs,
                },
                &cancel,
                |call| convert(store.clone(), call),
            )
            .await
            .unwrap();
        assert_eq!(run.status, RunStatus::Succeeded);
        let WorkflowValue::Artifact { asset, format, .. } = &run.nodes["target"].outputs["image"]
        else {
            panic!("Expected a normalized image");
        };
        assert_eq!(format, "image/png");
        let mut bytes = Vec::new();
        store.copy_asset(asset, &mut bytes).unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 3));
    }
}
