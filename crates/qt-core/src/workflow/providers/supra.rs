//! Explicit handoff for SUPRA-Tex's single-view existing-mesh entry point.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Cursor, Read as _, Seek as _, Write as _},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use zip::{ZipArchive, ZipWriter, write::FileOptions};

use super::{input, output, schema, value};
use crate::workflow::{
    AssetRef, Count, Node, NodeInvocation, NodeOutputs, NodeReceipt, Operation, ValueSpec,
    WorkflowStore, WorkflowValue,
};

pub const BUNDLE_MIME: &str = "application/vnd.qt.supra-observations+zip";
pub const ALIGNMENT_MIME: &str = "application/vnd.qt.supra-alignment+json";
pub const GEOMETRY_MIME: &str = "application/x-npz";
pub const WORKER: &str = "supra-tex";
pub const BUNDLE_WORKER: &str = "supra-tex-bundle";
pub const ROUTE: &str = "/v1/3d/texturing";
pub const PREPARE: &str = "prepare-observations";
pub const PREPARE_WORKER: &str = "supra-prepare";
pub const PREPARE_ROUTE: &str = "/v1/3d/observation-generations";
pub const PREPARE_RESULT_MIME: &str = "application/vnd.qt.supra-preparation+zip";
pub(super) const PREPARE_OPERATION: &str = "supra-tex/prepare-single-view";
const MAX_BUNDLE: u64 = 64 * 1024 * 1024;
const MAX_PREPARATION: u64 = 512 * 1024 * 1024;

pub(super) fn retain_preparation(
    store: &WorkflowStore,
    file: File,
    reference_hash: &str,
    cancel: &CancellationToken,
) -> Result<NodeOutputs> {
    ensure!(
        file.metadata()?.len() <= MAX_PREPARATION,
        "Preparation archive exceeds 512 MiB"
    );
    let mut outer = ZipArchive::new(file).context("Invalid SUPRA preparation archive")?;
    ensure!(
        outer.len() == 2,
        "Preparation archive must contain two entries"
    );
    let mut mesh = tempfile::tempfile()?;
    let mut bundle = tempfile::tempfile()?;
    let mesh_hash = copy_prepared_member(
        stored_member(&mut outer, "reconstruction.glb", MAX_PREPARATION)?,
        &mut mesh,
        cancel,
    )?;
    super::plex::validate_glb(&mut mesh)?;
    copy_prepared_member(
        stored_member(&mut outer, "observations.zip", MAX_BUNDLE)?,
        &mut bundle,
        cancel,
    )?;
    bundle.rewind()?;
    let mut inner = ZipArchive::new(bundle).context("Invalid aligned-observations archive")?;
    ensure!(
        inner.len() == 6,
        "Observations archive must contain six entries"
    );
    let mut decoded = 0u64;
    for index in 0..inner.len() {
        decoded = decoded.saturating_add(inner.by_index(index)?.size());
    }
    ensure!(decoded <= MAX_BUNDLE, "Observation members exceed 64 MiB");

    let mut alignment_bytes = Vec::new();
    stored_member(&mut inner, "alignment.json", 16 * 1024)?.read_to_end(&mut alignment_bytes)?;
    let note = alignment(&alignment_bytes)?;
    ensure!(
        note.reference_sha256 == reference_hash,
        "Preparation reference fingerprint does not match"
    );
    ensure!(
        note.mesh_sha256 == mesh_hash,
        "Preparation mesh fingerprint does not match"
    );
    let mut camera_bytes = Vec::new();
    stored_member(&mut inner, "camera.json", 16 * 1024)?.read_to_end(&mut camera_bytes)?;
    let camera: ObservationCamera =
        serde_json::from_slice(&camera_bytes).context("Invalid preparation camera record")?;
    ensure!(
        camera == note.camera(),
        "Preparation camera does not match alignment"
    );

    for (entry, port, hash) in [
        ("geometry.npz", "geometry", &note.geometry_sha256),
        ("condition_rgba.png", "condition", &note.condition_sha256),
        ("albedo.png", "albedo", &note.albedo_sha256),
        ("mra.png", "mra", &note.mra_sha256),
    ] {
        let mut staged = tempfile::NamedTempFile::new()?;
        let actual = copy_prepared_member(
            stored_member(&mut inner, entry, MAX_BUNDLE)?,
            staged.as_file_mut(),
            cancel,
        )?;
        ensure!(
            &actual == hash,
            "Preparation fingerprint does not match {entry}"
        );
        if port == "geometry" {
            validate_geometry(staged.reopen()?)?;
        } else {
            validate_png(staged.path(), port)?;
        }
    }

    ensure!(!cancel.is_cancelled(), "Preparation cancelled");
    let mut bundle = inner.into_inner();
    bundle.rewind()?;
    let mesh = super::plex::mesh_value(store.retain_asset(mesh)?);
    let bundle = note.bundle_value(store.retain_asset(bundle)?);
    Ok([("mesh".into(), mesh), ("bundle".into(), bundle)].into())
}

fn stored_member<'a>(
    archive: &'a mut ZipArchive<File>,
    name: &str,
    limit: u64,
) -> Result<zip::read::ZipFile<'a>> {
    let entry = archive
        .by_name(name)
        .with_context(|| format!("Missing preparation entry {name}"))?;
    ensure!(
        entry.compression() == zip::CompressionMethod::Stored
            && entry.compressed_size() == entry.size()
            && (1..=limit).contains(&entry.size()),
        "Invalid format or size for preparation entry {name}"
    );
    Ok(entry)
}

fn copy_prepared_member(
    mut member: zip::read::ZipFile<'_>,
    destination: &mut File,
    cancel: &CancellationToken,
) -> Result<String> {
    let mut digest = Sha256::new();
    let mut bytes = [0; 64 * 1024];
    let mut remaining = member.size();
    loop {
        ensure!(!cancel.is_cancelled(), "Preparation cancelled");
        let read = member.read(&mut bytes)?;
        if read == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(read as u64)
            .context("Preparation entry exceeds its declared size")?;
        digest.update(&bytes[..read]);
        destination.write_all(&bytes[..read])?;
    }
    ensure!(remaining == 0, "Incomplete preparation entry");
    Ok(format!("{:x}", digest.finalize()))
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Alignment {
    camera_angle_x: f64,
    distance: f64,
    #[serde(default = "unit_scale")]
    mesh_scale: f64,
    reference_sha256: String,
    mesh_sha256: String,
    geometry_sha256: String,
    condition_sha256: String,
    albedo_sha256: String,
    mra_sha256: String,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct ObservationCamera {
    camera_angle_x: f64,
    distance: f64,
    mesh_scale: f64,
}

impl Alignment {
    fn camera(&self) -> ObservationCamera {
        ObservationCamera {
            camera_angle_x: self.camera_angle_x,
            distance: self.distance,
            mesh_scale: self.mesh_scale,
        }
    }

    fn bundle_value(self, asset: AssetRef) -> WorkflowValue {
        WorkflowValue::Artifact {
            asset,
            kind: "aligned_materials".into(),
            format: BUNDLE_MIME.into(),
            items: None,
            metadata: BTreeMap::from([
                ("camera".into(), json!(self.camera())),
                ("reference_sha256".into(), self.reference_sha256.into()),
                ("mesh_sha256".into(), self.mesh_sha256.into()),
            ]),
        }
    }
}

fn unit_scale() -> f64 {
    1.0
}

fn alignment(bytes: &[u8]) -> Result<Alignment> {
    ensure!(bytes.len() <= 16 * 1024, "Alignment record is too large");
    let note: Alignment =
        serde_json::from_slice(bytes).context("Invalid SUPRA-Tex alignment record")?;
    ensure!(
        note.camera_angle_x > 0.0
            && note.camera_angle_x < std::f64::consts::PI
            && note.distance > 0.0
            && note.mesh_scale > 0.0
            && note.distance * note.mesh_scale > 0.0
            && (note.distance * note.mesh_scale).is_finite(),
        "Alignment camera requires a horizontal FOV in radians and positive distance and scale"
    );
    for hash in [
        &note.reference_sha256,
        &note.mesh_sha256,
        &note.geometry_sha256,
        &note.condition_sha256,
        &note.albedo_sha256,
        &note.mra_sha256,
    ] {
        ensure!(
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|ch| matches!(ch, b'0'..=b'9' | b'a'..=b'f')),
            "Alignment requires lowercase SHA-256 receipts for all six source artifacts"
        );
    }
    Ok(note)
}

pub fn validate_alignment_record(bytes: &[u8]) -> Result<()> {
    alignment(bytes).map(|_| ())
}

pub(super) fn bundle_spec() -> ValueSpec {
    let mut bundle = value("aligned_materials", &[BUNDLE_MIME]);
    bundle.metadata.extend([
        "camera".into(),
        "mesh_sha256".into(),
        "reference_sha256".into(),
    ]);
    bundle
}

pub fn preparation_node() -> Node {
    let mut schema = schema("supra-observations-v1");
    for (id, label, kind, formats) in [
        (
            "reference",
            "Reference image",
            "image",
            &["image/png", "image/jpeg", "image/webp"][..],
        ),
        (
            "mesh",
            "Reconstructed mesh",
            "mesh",
            &["model/gltf-binary"][..],
        ),
        (
            "geometry",
            "Aligned geometry",
            "geometry",
            &[GEOMETRY_MIME][..],
        ),
        (
            "alignment",
            "Alignment record",
            "alignment",
            &[ALIGNMENT_MIME][..],
        ),
        (
            "condition",
            "Foreground observation",
            "image",
            &["image/png"][..],
        ),
        ("albedo", "Reference albedo", "image", &["image/png"][..]),
        (
            "mra",
            "Reference metallic / roughness / alpha",
            "image",
            &["image/png"][..],
        ),
    ] {
        schema
            .inputs
            .insert(id.into(), input(label, value(kind, formats), Count::ONE));
    }
    schema.outputs.insert(
        "bundle".into(),
        output("Aligned observations", bundle_spec()),
    );
    Node {
        title: "Prepare observations".into(),
        operation: Operation::Adapter {
            adapter: WORKER.into(),
            operation: PREPARE.into(),
        },
        schema,
        parameters: BTreeMap::new(),
        previous_settings: vec![],
        prompts: BTreeMap::new(),
        input_values: BTreeMap::new(),
    }
}

pub async fn prepare(store: WorkflowStore, call: NodeInvocation) -> Result<NodeReceipt> {
    let expected = preparation_node();
    ensure!(
        call.operation == expected.operation && call.schema == expected.schema,
        "The saved alignment node needs a schema update"
    );
    let cancel = call.cancel.clone();
    let output = tokio::task::spawn_blocking(move || build_bundle(&store, &call)).await??;
    ensure!(!cancel.is_cancelled(), "Observation preparation cancelled");
    Ok(NodeReceipt {
        job_id: None,
        outputs: [("bundle".into(), output)].into(),
    })
}

fn source<'a>(call: &'a NodeInvocation, port: &str) -> Result<&'a AssetRef> {
    let [WorkflowValue::Artifact { asset, .. }] =
        call.inputs.get(port).map(Vec::as_slice).unwrap_or(&[])
    else {
        anyhow::bail!("Alignment requires one {port} artifact");
    };
    Ok(asset)
}

fn build_bundle(store: &WorkflowStore, call: &NodeInvocation) -> Result<WorkflowValue> {
    let record = source(call, "alignment")?;
    ensure!(record.len() <= 16 * 1024, "Alignment record is too large");
    let mut bytes = Vec::new();
    store.copy_asset(record, &mut bytes)?;
    let note = alignment(&bytes)?;
    let assets = [
        ("reference", &note.reference_sha256, None),
        ("mesh", &note.mesh_sha256, None),
        ("geometry", &note.geometry_sha256, Some("geometry.npz")),
        (
            "condition",
            &note.condition_sha256,
            Some("condition_rgba.png"),
        ),
        ("albedo", &note.albedo_sha256, Some("albedo.png")),
        ("mra", &note.mra_sha256, Some("mra.png")),
    ];
    let mut paths = Vec::new();
    let stage = tempfile::tempdir()?;
    let mut total = 0u64;
    for (port, hash, name) in assets {
        ensure!(
            !call.cancel.is_cancelled(),
            "Observation preparation cancelled"
        );
        let asset = source(call, port)?;
        ensure!(
            asset.hash() == hash,
            "Alignment record does not match the {port} artifact"
        );
        if let Some(name) = name {
            total = total.saturating_add(asset.len());
            ensure!(
                total <= MAX_BUNDLE - 4096,
                "Aligned observations exceed the workflow upload limit"
            );
            let path = stage.path().join(name);
            store.copy_asset(asset, File::create(&path)?)?;
            match port {
                "geometry" => validate_geometry(File::open(&path)?)?,
                _ => validate_png(&path, port)?,
            }
            paths.push((name, path));
        } else {
            store.copy_asset(asset, std::io::sink())?;
        }
    }
    let file = tempfile::tempfile()?;
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, path) in paths {
        zip.start_file(name, options)?;
        std::io::copy(&mut File::open(path)?, &mut zip)?;
    }
    let camera = note.camera();
    zip.start_file("camera.json", options)?;
    zip.write_all(&serde_json::to_vec(&camera)?)?;
    zip.start_file("alignment.json", options)?;
    zip.write_all(&serde_json::to_vec(&note)?)?;
    let mut file = zip.finish()?;
    std::io::Seek::rewind(&mut file)?;
    Ok(note.bundle_value(store.retain_asset(file)?))
}

fn validate_geometry(file: File) -> Result<()> {
    let archive = ZipArchive::new(file).context("Aligned geometry is not an NPZ archive")?;
    let mut names = archive.file_names().collect::<Vec<_>>();
    names.sort_unstable();
    ensure!(
        archive.len() == 2 && names == ["faces.npy", "verts.npy"],
        "Aligned geometry must contain verts.npy and faces.npy"
    );
    Ok(())
}

fn validate_png(path: &std::path::Path, port: &str) -> Result<()> {
    let file = std::fs::read(path)?;
    let decoder = image::codecs::png::PngDecoder::new(Cursor::new(file))
        .context("Invalid SUPRA-Tex observation PNG")?;
    use image::ImageDecoder as _;
    let (width, height) = decoder.dimensions();
    let color = decoder.color_type();
    if port == "condition" {
        ensure!(
            width == height && width <= 4096 && color == image::ColorType::Rgba8,
            "Foreground observation must be a square RGBA8 PNG up to 4096 pixels"
        );
    } else {
        ensure!(
            (width, height) == (1024, 1024) && color == image::ColorType::Rgb8,
            "Reference {port} must be a 1024 by 1024 RGB8 PNG"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retain(store: &WorkflowStore, bytes: &[u8], kind: &str, format: &str) -> WorkflowValue {
        WorkflowValue::Artifact {
            asset: store.retain_asset(bytes).unwrap(),
            kind: kind.into(),
            format: format.into(),
            metadata: BTreeMap::new(),
            items: None,
        }
    }

    #[tokio::test]
    async fn preparation_rejects_a_mismatched_reference_and_retains_a_typed_bundle() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkflowStore::open(
            &crate::AgentHome::new(temp.path().join("agent")),
            temp.path(),
        )
        .unwrap();
        let mut geometry = ZipWriter::new(Cursor::new(Vec::new()));
        for path in ["verts.npy", "faces.npy"] {
            geometry
                .start_file(
                    path,
                    FileOptions::default().compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            geometry.write_all(b"fixture geometry").unwrap();
        }
        let geometry = geometry.finish().unwrap();
        let mut rgb = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(1024, 1024, image::Rgb([50, 100, 150]))
            .write_to(&mut rgb, image::ImageFormat::Png)
            .unwrap();
        let mut rgba = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(12, 12, image::Rgba([8, 16, 24, 255]))
            .write_to(&mut rgba, image::ImageFormat::Png)
            .unwrap();

        let artifact = |bytes: &[u8], kind, format| vec![retain(&store, bytes, kind, format)];
        let mut inputs = BTreeMap::from([
            (
                "reference".into(),
                artifact(rgb.get_ref(), "image", "image/png"),
            ),
            (
                "mesh".into(),
                artifact(
                    b"glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ",
                    "mesh",
                    "model/gltf-binary",
                ),
            ),
            (
                "geometry".into(),
                artifact(geometry.get_ref(), "geometry", GEOMETRY_MIME),
            ),
            (
                "condition".into(),
                artifact(rgba.get_ref(), "image", "image/png"),
            ),
            (
                "albedo".into(),
                artifact(rgb.get_ref(), "image", "image/png"),
            ),
            ("mra".into(), artifact(rgb.get_ref(), "image", "image/png")),
        ]);
        let node = preparation_node();
        let mut call = NodeInvocation {
            id: "prepare".into(),
            operation: node.operation,
            schema: node.schema,
            parameters: BTreeMap::new(),
            inputs: inputs.clone(),
            cancel: Default::default(),
            job_updates: None,
        };
        let mut record = json!({"camera_angle_x":0.9,"distance":2.1,"mesh_scale":1.0});
        for port in [
            "reference",
            "mesh",
            "geometry",
            "condition",
            "albedo",
            "mra",
        ] {
            record[format!("{port}_sha256")] = source(&call, port).unwrap().hash().into();
        }
        inputs.insert(
            "alignment".into(),
            artifact(
                &serde_json::to_vec(&record).unwrap(),
                "alignment",
                ALIGNMENT_MIME,
            ),
        );
        call.inputs = inputs;
        let mut invalid = call.clone();
        invalid.inputs.insert(
            "reference".into(),
            artifact(rgba.get_ref(), "image", "image/png"),
        );
        assert!(
            prepare(store.clone(), invalid)
                .await
                .unwrap_err()
                .to_string()
                .contains("reference artifact")
        );

        let receipt = prepare(store.clone(), call).await.unwrap();
        let WorkflowValue::Artifact {
            asset,
            format,
            metadata,
            ..
        } = &receipt.outputs["bundle"]
        else {
            panic!("Expected an observation bundle")
        };
        assert_eq!(format, BUNDLE_MIME);
        assert_eq!(metadata["reference_sha256"], record["reference_sha256"]);
        let mut bytes = Vec::new();
        store.copy_asset(asset, &mut bytes).unwrap();
        let prepared = || {
            let mut zip = ZipWriter::new(tempfile::tempfile().unwrap());
            let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("reconstruction.glb", options).unwrap();
            zip.write_all(b"glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ")
                .unwrap();
            zip.start_file("observations.zip", options).unwrap();
            zip.write_all(&bytes).unwrap();
            zip.finish().unwrap()
        };
        let reference = record["reference_sha256"].as_str().unwrap();
        let outputs =
            retain_preparation(&store, prepared(), reference, &Default::default()).unwrap();
        assert_eq!(outputs["bundle"], receipt.outputs["bundle"]);
        let error = retain_preparation(&store, prepared(), &"0".repeat(64), &Default::default())
            .unwrap_err();
        assert!(error.to_string().contains("reference fingerprint"));
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let camera: serde_json::Value =
            serde_json::from_reader(archive.by_name("camera.json").unwrap()).unwrap();
        assert_eq!(
            camera,
            json!({"camera_angle_x":0.9,"distance":2.1,"mesh_scale":1.0})
        );
        assert_eq!(archive.len(), 6);
    }
}
