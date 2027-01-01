//! Packing calibrated Pixal3D views without inferring cameras from images.
use anyhow::{Context, Result, ensure};
use image::ImageDecoder as _;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Seek, Write},
};
use zip::{CompressionMethod, ZipWriter, write::FileOptions};

use super::{input, output, schema, value};
use crate::workflow::{
    AssetRef, Count, Node, NodeInvocation, NodeReceipt, Operation, ValueSpec, WorkflowStore,
    WorkflowValue,
};

pub const BUNDLE_MIME: &str = "application/vnd.qt.pixal3d-views+zip";
pub const RIG_MIME: &str = "application/vnd.qt.pixal3d-rig+json";
pub const ROUTE: &str = "/v1/3d/calibrated-generations";
pub const WORKER: &str = "pixal3d-multiview";
pub const PACK: &str = "pack-calibrated-views";
const MAX_BUNDLE: u64 = 64 * 1024 * 1024;
const MAX_RIG: u64 = 16 * 1024;
const VIEW_COUNT: Count = Count {
    min: 2,
    max: Some(8),
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rig {
    mesh_scale: f64,
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    name: String,
    image_sha256: String,
    camera_angle_x: f64,
    transform_matrix: [[f64; 4]; 4],
}

fn parse_rig(bytes: &[u8]) -> Result<Rig> {
    ensure!(
        bytes.len() as u64 <= MAX_RIG,
        "Calibration record exceeds 16 KiB"
    );
    let rig: Rig = serde_json::from_slice(bytes).context("Invalid Pixal3D calibration record")?;
    ensure!(
        (2..=8).contains(&rig.frames.len()),
        "Pixal3D requires 2 to 8 calibrated views in this bundle"
    );
    ensure!(
        rig.mesh_scale.is_finite() && (rig.mesh_scale as f32).is_normal() && rig.mesh_scale > 0.0,
        "Calibration requires a positive mesh scale"
    );
    let mut names = BTreeSet::new();
    let mut hashes = BTreeSet::new();
    for frame in &rig.frames {
        ensure!(
            !frame.name.trim().is_empty()
                && frame.name.len() <= 64
                && !frame.name.chars().any(char::is_control)
                && names.insert(frame.name.as_str()),
            "Calibration requires distinct named views"
        );
        ensure!(
            frame.image_sha256.len() == 64
                && frame
                    .image_sha256
                    .bytes()
                    .all(|ch| matches!(ch, b'0'..=b'9' | b'a'..=b'f'))
                && hashes.insert(frame.image_sha256.as_str()),
            "Calibration requires a distinct PNG fingerprint for each view"
        );
        ensure!(
            frame.camera_angle_x > 0.0
                && frame.camera_angle_x < std::f64::consts::PI
                && (frame.camera_angle_x as f32).is_normal(),
            "View {} has an invalid horizontal field of view",
            frame.name
        );
        let pose = &frame.transform_matrix;
        ensure!(
            rigid_pose(pose),
            "View {} needs a right-handed rigid camera-to-world transform",
            frame.name
        );
    }
    let front = &rig.frames[0].transform_matrix;
    // Upstream's main conditioning path is in this canonical Z-up frame.
    let axis = [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]];
    ensure!(
        front[1][3] < 0.0
            && close(front[0][3], 0.0)
            && close(front[2][3], 0.0)
            && (0..3).all(|row| (0..3).all(|col| close(front[row][col], axis[row][col]))),
        "The first Pixal3D view must use the canonical front camera"
    );
    Ok(rig)
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-4
}

fn rigid_pose(pose: &[[f64; 4]; 4]) -> bool {
    if !pose.iter().flatten().all(|v| (*v as f32).is_finite())
        || !pose[3]
            .into_iter()
            .zip([0., 0., 0., 1.])
            .all(|(l, r)| close(l, r))
    {
        return false;
    }
    let dot = |a, b| (0..3).map(|row| pose[row][a] * pose[row][b]).sum::<f64>();
    let det = pose[0][0] * (pose[1][1] * pose[2][2] - pose[1][2] * pose[2][1])
        - pose[0][1] * (pose[1][0] * pose[2][2] - pose[1][2] * pose[2][0])
        + pose[0][2] * (pose[1][0] * pose[2][1] - pose[1][1] * pose[2][0]);
    let distance_squared = pose[..3].iter().map(|row| row[3] * row[3]).sum::<f64>();
    (0..3).all(|a| (0..3).all(|b| close(dot(a, b), if a == b { 1. } else { 0. })))
        && close(det, 1.0)
        && (distance_squared as f32).is_normal()
}

pub fn validate_rig(bytes: &[u8]) -> Result<()> {
    parse_rig(bytes).map(|_| ())
}

pub(super) fn bundle_spec() -> ValueSpec {
    let mut result = value("calibrated_views", &[BUNDLE_MIME]);
    result
        .metadata
        .extend(["camera".into(), "mesh_scale".into()]);
    result.items = Some(VIEW_COUNT);
    result
}

pub fn pack_node() -> Node {
    let mut schema = schema("pixal3d-calibrated-views-v1");
    schema.inputs.insert(
        "rig".into(),
        input(
            "Calibration record",
            value("camera_rig", &[RIG_MIME]),
            Count::ONE,
        ),
    );
    schema.inputs.insert(
        "images".into(),
        input(
            "Calibrated PNG images",
            value("image", &["image/png"]),
            VIEW_COUNT,
        ),
    );
    schema
        .outputs
        .insert("views".into(), output("Calibrated views", bundle_spec()));
    Node {
        title: "Pack calibrated views".into(),
        operation: Operation::Adapter {
            adapter: WORKER.into(),
            operation: PACK.into(),
        },
        schema,
        parameters: BTreeMap::new(),
        previous_settings: vec![],
        prompts: BTreeMap::new(),
        input_values: BTreeMap::new(),
    }
}

pub async fn pack(store: WorkflowStore, call: NodeInvocation) -> Result<NodeReceipt> {
    let expected = pack_node();
    ensure!(
        call.operation == expected.operation && call.schema == expected.schema,
        "The saved calibration node needs a schema update"
    );
    let output = tokio::task::spawn_blocking(move || pack_views(&store, &call)).await??;
    Ok(NodeReceipt {
        job_id: None,
        outputs: [("views".into(), output)].into(),
    })
}

fn pack_views(store: &WorkflowStore, call: &NodeInvocation) -> Result<WorkflowValue> {
    let Some([WorkflowValue::Artifact { asset, format, .. }]) =
        call.inputs.get("rig").map(Vec::as_slice)
    else {
        anyhow::bail!("Supply one calibrated rig record");
    };
    ensure!(
        format == RIG_MIME && asset.len() <= MAX_RIG,
        "Expected a calibrated rig record of at most 16 KiB"
    );
    let mut bytes = Vec::new();
    store.copy_asset(asset, &mut bytes)?;
    let rig = parse_rig(&bytes)?;
    let assets = call
        .inputs
        .get("images")
        .context("Supply the calibrated PNGs")?
        .iter()
        .map(|image| {
            let WorkflowValue::Artifact { asset, format, .. } = image else {
                anyhow::bail!("Views must be PNG artifacts");
            };
            ensure!(format == "image/png", "Views must be PNG artifacts");
            Ok((asset.hash(), asset))
        })
        .collect::<Result<BTreeMap<_, &AssetRef>>>()?;
    ensure!(
        assets.len() == rig.frames.len() && call.inputs["images"].len() == rig.frames.len(),
        "The number of distinct linked images must match the calibration record"
    );
    let file = tempfile::tempfile()?;
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(CompressionMethod::Stored);
    let mut frames = Vec::new();
    let mut total = 0u64;
    let mut dimensions = None;
    for (idx, frame) in rig.frames.iter().enumerate() {
        ensure!(
            !call.cancel.is_cancelled(),
            "Calibrated view packing cancelled"
        );
        let asset = assets
            .get(frame.image_sha256.as_str())
            .with_context(|| format!("Missing PNG linked for calibrated view {}", frame.name))?;
        total = total.saturating_add(asset.len());
        ensure!(
            total <= MAX_BUNDLE - 32 * 1024,
            "Calibrated images exceed the workflow upload limit"
        );
        let mut png = tempfile::tempfile()?;
        store.copy_asset(asset, &mut png)?;
        png.rewind()?;
        let decoder = image::codecs::png::PngDecoder::new(std::io::BufReader::new(&mut png))
            .context("Invalid calibrated PNG")?;
        let size = decoder.dimensions();
        ensure!(
            size.0 == size.1 && size.0 <= 4096 && dimensions.is_none_or(|prior| prior == size),
            "Calibrated views must use one square image size up to 4096 pixels"
        );
        dimensions = Some(size);
        png.rewind()?;
        let filename = format!("view-{idx:02}.png");
        zip.start_file(&filename, options)?;
        std::io::copy(&mut png, &mut zip)?;
        frames.push(json!({
            "file_path":filename,"name":frame.name,"image_sha256":frame.image_sha256,
            "camera_angle_x":frame.camera_angle_x,"transform_matrix":frame.transform_matrix
        }));
    }
    let count = frames.len() as u32;
    zip.start_file("transforms.json", options)?;
    zip.write_all(&serde_json::to_vec(
        &json!({"mesh_scale":rig.mesh_scale,"frames":frames}),
    )?)?;
    let mut file = zip.finish()?;
    file.rewind()?;
    let bundle = store.retain_asset(file)?;
    Ok(WorkflowValue::Artifact {
        asset: bundle,
        kind: "calibrated_views".into(),
        format: BUNDLE_MIME.into(),
        items: Some(count),
        metadata: BTreeMap::from([
            ("camera".into(), "blender-nerf-camera-to-world".into()),
            ("mesh_scale".into(), json!(rig.mesh_scale)),
        ]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    #[tokio::test]
    async fn calibrated_bundle_uses_camera_order_and_rejects_a_different_png() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::open(
            &crate::AgentHome::new(temp.path().join("agent")),
            temp.path(),
        )
        .unwrap();
        let artifact = |bytes: &[u8], kind: &str, format: &str| WorkflowValue::Artifact {
            asset: store.retain_asset(bytes).unwrap(),
            kind: kind.into(),
            format: format.into(),
            metadata: BTreeMap::new(),
            items: None,
        };
        let png = |color| {
            let mut bytes = Cursor::new(Vec::new());
            image::RgbImage::from_pixel(8, 8, image::Rgb([color, 0, 0]))
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        let front = png(120);
        let side = png(180);
        let hash = |bytes: &[u8]| store.retain_asset(bytes).unwrap().hash().to_owned();
        let mut rig = json!({
            "mesh_scale": 1.0,
            "frames": [
                {"name": "front", "image_sha256": hash(&front), "camera_angle_x": 0.9,
                 "transform_matrix": [[1,0,0,0],[0,0,-1,-3],[0,1,0,0],[0,0,0,1]]},
                {"name": "right", "image_sha256": hash(&side), "camera_angle_x": 0.9,
                 "transform_matrix": [[0,0,1,3],[1,0,0,0],[0,1,0,0],[0,0,0,1]]}
            ]
        });
        let node = pack_node();
        let call = NodeInvocation {
            id: "views".into(),
            operation: node.operation,
            schema: node.schema,
            parameters: BTreeMap::new(),
            inputs: BTreeMap::from([
                (
                    "rig".into(),
                    vec![artifact(
                        &serde_json::to_vec(&rig).unwrap(),
                        "camera_rig",
                        RIG_MIME,
                    )],
                ),
                (
                    "images".into(),
                    vec![
                        artifact(&side, "image", "image/png"),
                        artifact(&front, "image", "image/png"),
                    ],
                ),
            ]),
            cancel: Default::default(),
            job_updates: None,
        };
        let receipt = pack(store.clone(), call.clone()).await.unwrap();
        let WorkflowValue::Artifact {
            asset,
            format,
            items,
            ..
        } = &receipt.outputs["views"]
        else {
            panic!("Expected an archive artifact");
        };
        assert_eq!(format, BUNDLE_MIME);
        assert_eq!(*items, Some(2));
        let mut bytes = Vec::new();
        store.copy_asset(asset, &mut bytes).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut first = Vec::new();
        zip.by_name("view-00.png")
            .unwrap()
            .read_to_end(&mut first)
            .unwrap();
        assert_eq!(first, front);
        let manifest: serde_json::Value =
            serde_json::from_reader(zip.by_name("transforms.json").unwrap()).unwrap();
        assert_eq!(manifest["frames"][1]["image_sha256"], hash(&side));

        let mut invalid = call;
        invalid.inputs.get_mut("images").unwrap()[0] = artifact(&png(200), "image", "image/png");
        assert!(
            pack(store, invalid)
                .await
                .unwrap_err()
                .to_string()
                .contains("Missing PNG")
        );
        rig["frames"].as_array_mut().unwrap().swap(0, 1);
        assert!(
            validate_rig(&serde_json::to_vec(&rig).unwrap())
                .unwrap_err()
                .to_string()
                .contains("canonical front")
        );
    }
}
