use std::{collections::BTreeMap, io::Cursor};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::*;
use crate::model_gateway::ModelGateway;
use crate::provider::test_server::{MockResponse, serve};
use crate::workflow::{NodeInvocation, WorkflowStore, WorkflowValue};

fn json_response(body: Value) -> MockResponse {
    MockResponse::json(200, body.to_string())
}

fn invocation(choice: ModelChoice, inputs: BTreeMap<String, Vec<WorkflowValue>>) -> NodeInvocation {
    let parameters = choice
        .schema
        .parameters
        .iter()
        .map(|(id, value)| (id.clone(), value.default.clone()))
        .collect();
    NodeInvocation {
        id: "node".into(),
        operation: choice.operation,
        schema: choice.schema,
        parameters,
        inputs,
        cancel: CancellationToken::new(),
        job_updates: None,
    }
}

#[tokio::test]
async fn dedicated_image_to_plex_reconstruction_retains_both_artifacts() {
    let endpoint = json!({"id":"test/image","endpoints":[{
        "provider_tag":"test-route", "provider_name":"Test",
        "input_modalities":[{"type":"text"},{"type":"image","supported_inputs":{
            "references":{"min":1,"max":2}
        }}], "output_modalities":[{"type":"image"}],
        "supported_parameters":{"quality":{"type":"enum","values":["auto","high"]}}
    },{
        "provider_tag":"incomplete-reference", "provider_name":"Incomplete reference",
        "input_modalities":[{"type":"text"},{"type":"image"}],
        "output_modalities":[{"type":"image"}]
    },{
        "provider_tag":"duplicate", "provider_name":"Duplicate A",
        "input_modalities":[{"type":"text"}], "output_modalities":[{"type":"image"}]
    },{
        "provider_tag":"duplicate", "provider_name":"Duplicate B",
        "input_modalities":[{"type":"text"}], "output_modalities":[{"type":"image"}]
    }]});
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(4, 4, image::Rgb([12, 250, 31]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let (base, requests) = serve(vec![
        json_response(json!({"data":[{"id":"test/image","name":"Fixture"}]})),
        json_response(endpoint.clone()),
        json_response(endpoint),
        json_response(
            json!({"id":"generated","data":[{"b64_json":STANDARD.encode(png.get_ref())}]}),
        ),
    ])
    .await;
    let openrouter =
        OpenRouterImages::new(&format!("{base}/api/v1"), Some("router-fixture".into())).unwrap();
    let images = openrouter.catalog().await.unwrap();
    let mut catalog = openrouter.endpoints(&images[0]).await.unwrap();
    assert_eq!(catalog.choices.len(), 1);
    assert_eq!(catalog.incomplete.len(), 3);
    let incomplete = catalog
        .incomplete
        .iter()
        .find(|entry| entry.label.contains("Incomplete reference"))
        .unwrap();
    assert_eq!(incomplete.inputs, ["text", "image"]);
    assert!(incomplete.reason.contains("minimum reference count"));
    assert_eq!(
        catalog
            .incomplete
            .iter()
            .filter(|entry| entry.reason.contains("routing tag"))
            .count(),
        2
    );
    let choice = catalog.choices.remove(0);
    assert_eq!(
        choice.schema.inputs["reference"].sources,
        Count {
            min: 1,
            max: Some(2)
        }
    );
    let temp = tempfile::tempdir().unwrap();
    let store = WorkflowStore::open(
        &crate::AgentHome::new(temp.path().join("agent")),
        temp.path(),
    )
    .unwrap();
    let artifact = store.retain_asset(png.get_ref().as_slice()).unwrap();
    let reference = WorkflowValue::Artifact {
        asset: artifact,
        kind: "image".into(),
        format: "image/png".into(),
        metadata: BTreeMap::new(),
        items: None,
    };
    let mut alternate = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(5, 5, image::Rgb([130, 10, 210]))
        .write_to(&mut alternate, image::ImageFormat::Png)
        .unwrap();
    let alternate_reference = WorkflowValue::Artifact {
        asset: store.retain_asset(alternate.get_ref().as_slice()).unwrap(),
        kind: "image".into(),
        format: "image/png".into(),
        metadata: BTreeMap::new(),
        items: None,
    };
    let image = openrouter
        .invoke(
            &store,
            invocation(
                choice,
                [
                    (
                        "prompt".into(),
                        vec![WorkflowValue::Text {
                            text: "Make a reference image".into(),
                        }],
                    ),
                    ("reference".into(), vec![reference, alternate_reference]),
                ]
                .into(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(image.job_id.as_deref(), Some("generated"));
    {
        let wire = requests.lock().unwrap();
        assert_eq!(wire[0].path, "/api/v1/images/models");
        assert!(!wire[1].headers.contains_key("authorization"));
        let posted = &wire[3];
        assert_eq!(posted.path, "/api/v1/images");
        assert_eq!(posted.headers["authorization"], "Bearer router-fixture");
        assert_eq!(posted.json()["provider"]["only"], json!(["test-route"]));
        assert_eq!(posted.json()["provider"]["allow_fallbacks"], false);
        assert_eq!(posted.json()["quality"], "auto");
        let urls = [png.get_ref(), alternate.get_ref()].map(|bytes| {
            json!({
                "type": "image_url",
                "image_url": { "url": format!("data:image/png;base64,{}", STANDARD.encode(bytes)) }
            })
        });
        assert_eq!(posted.json()["input_references"], json!(urls));
    }

    let models = json!({"data":[{
        "id":"pixal3d-fixture", "worker":"pixal3d",
        "architecture":{"input_modalities":["image"],"output_modalities":["3d"]}
    },{
        "id":"unknown", "worker":"experimental", "architecture":{"input_modalities":["image"],"output_modalities":["3d"]}
    },{
        "id":"supra-tex", "worker":supra::WORKER,
        "media":{"endpoint":supra::ROUTE,"bundle":supra::BUNDLE_MIME},
        "architecture":{"input_modalities":["aligned_materials"],"output_modalities":["3d"]}
    },{
        "id":"old-supra", "worker":supra::WORKER, "media":{"endpoint":supra::ROUTE},
        "architecture":{"input_modalities":["aligned_materials"],"output_modalities":["3d"]}
    },{
        "id":"calibrated", "worker":turnaround::WORKER,
        "media":{"endpoint":turnaround::ROUTE,"views":turnaround::BUNDLE_MIME},
        "architecture":{"input_modalities":["calibrated_views"],"output_modalities":["3d"]}
    },{
        "id":"old-calibrated", "worker":turnaround::WORKER,
        "media":{"endpoint":turnaround::ROUTE,"views":supra::BUNDLE_MIME},
        "architecture":{"input_modalities":["calibrated_views"],"output_modalities":["3d"]}
    },{
        "id":"supra-prepare", "worker":supra::PREPARE_WORKER,
        "media":{"endpoint":supra::PREPARE_ROUTE,"result":supra::PREPARE_RESULT_MIME},
        "architecture":{"input_modalities":["image"],"output_modalities":["3d","aligned_materials"]}
    },{
        "id":"supra-prepare-incomplete", "worker":supra::PREPARE_WORKER,
        "media":{"endpoint":supra::PREPARE_ROUTE},
        "architecture":{"input_modalities":["image"],"output_modalities":["3d","aligned_materials"]}
    }]});
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(24u32.to_le_bytes());
    glb.extend(4u32.to_le_bytes());
    glb.extend(b"JSON{}  ");
    let (base, requests) = serve(vec![
        json_response(models.clone()),
        json_response(models),
        json_response(json!({"id":"sent-image"})),
        MockResponse::json(202, r#"{"id":"mesh-job","status":"queued"}"#),
        json_response(json!({"status":"succeeded"})),
        MockResponse::bytes(200, "model/gltf-binary", glb.clone()),
        json_response(json!({})),
    ])
    .await;
    let plex = PlexModels::new(ModelGateway {
        endpoint: base,
        api_key: "plex-fixture".into(),
    });
    let catalog = plex.catalog().await.unwrap();
    assert_eq!(catalog.incomplete.len(), 4);
    assert!(
        catalog
            .incomplete
            .iter()
            .any(|entry| entry.label.contains("old-calibrated")
                && entry.reason.contains("calibrated views")
                && entry.outputs == ["3d"])
    );
    let choices = catalog.choices;
    assert_eq!(choices.len(), 4);
    let pixal = choices
        .iter()
        .find(|choice| {
            choice.schema.inputs.contains_key("image") && choice.schema.outputs.len() == 1
        })
        .unwrap();
    let prepare = choices
        .iter()
        .find(|choice| choice.schema.outputs.contains_key("bundle"))
        .unwrap();
    assert_eq!(prepare.schema.inputs, pixal.schema.inputs);
    assert_eq!(prepare.schema.outputs["bundle"].value, supra::bundle_spec());
    let material = choices
        .iter()
        .find(|choice| choice.schema.inputs.contains_key("bundle"))
        .unwrap();
    assert_eq!(material.schema.inputs["bundle"].value, supra::bundle_spec());
    let calibrated = choices
        .iter()
        .find(|choice| choice.schema.inputs.contains_key("views"))
        .unwrap();
    assert_eq!(
        calibrated.schema.inputs["views"].value,
        turnaround::bundle_spec()
    );
    assert_eq!(calibrated.schema.outputs, pixal.schema.outputs);
    let result = plex
        .invoke(
            &store,
            invocation(
                pixal.clone(),
                [("image".into(), vec![image.outputs["image"].clone()])].into(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(result.job_id.as_deref(), Some("mesh-job"));
    let WorkflowValue::Artifact { asset, .. } = &result.outputs["mesh"] else {
        panic!("missing mesh");
    };
    let mut bytes = Vec::new();
    store.copy_asset(asset, &mut bytes).unwrap();
    assert_eq!(bytes, glb);
    let wire = requests.lock().unwrap();
    assert_eq!(wire[2].path, "/v1/assets");
    assert_eq!(wire[2].headers["content-type"], "image/png");
    assert_eq!(wire[2].headers["authorization"], "Bearer plex-fixture");
    assert_eq!(
        wire[3].json(),
        json!({"path":"/v1/3d/generations","request":{
            "model":"pixal3d-fixture","image":{"asset_id":"sent-image"}
        }})
    );
    assert_eq!(wire[6].method, "DELETE");
    assert_eq!(wire[6].path, "/v1/assets/sent-image");
}

fn stored_fixture_zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write as _;

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in members {
        zip.start_file(
            *name,
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn fixture_glb(label: &str) -> Vec<u8> {
    let mut contents = json!({"asset":{"version":"2.0"},"extras":{"label":label}})
        .to_string()
        .into_bytes();
    contents.resize(contents.len().next_multiple_of(4), b' ');
    let len = u32::try_from(contents.len()).unwrap();
    let mut file = b"glTF".to_vec();
    file.extend(2u32.to_le_bytes());
    file.extend((20 + len).to_le_bytes());
    file.extend(len.to_le_bytes());
    file.extend(b"JSON");
    file.extend(contents);
    file
}

fn prepared_reference_fixture(reference: &[u8], mesh: &[u8]) -> (Vec<u8>, Vec<u8>) {
    use sha2::{Digest, Sha256};

    let npy = |dtype: &str, rows: u8, data: &[u8]| {
        let header =
            format!("{{'descr': '{dtype}', 'fortran_order': False, 'shape': ({rows}, 3), }}");
        let mut bytes = b"\x93NUMPY\x01\x00".to_vec();
        let padding = 16 - ((10 + header.len()) % 16);
        let length = u16::try_from(header.len() + padding).unwrap();
        bytes.extend(length.to_le_bytes());
        bytes.extend(header.as_bytes());
        bytes.extend(std::iter::repeat_n(b' ', padding - 1));
        bytes.push(b'\n');
        bytes.extend(data);
        bytes
    };
    let verts: Vec<_> = [0.0f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let faces: Vec<_> = [0i32, 1, 2]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    let geometry = stored_fixture_zip(&[
        ("verts.npy", &npy("<f4", 3, &verts)),
        ("faces.npy", &npy("<i4", 1, &faces)),
    ]);
    let mut condition = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 4, image::Rgba([32, 42, 50, 255]))
        .write_to(&mut condition, image::ImageFormat::Png)
        .unwrap();
    let mut maps = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(1024, 1024, image::Rgb([32, 42, 50]))
        .write_to(&mut maps, image::ImageFormat::Png)
        .unwrap();
    let camera = json!({"camera_angle_x":0.9,"distance":2.1,"mesh_scale":1.0});
    let mut alignment = camera.clone();
    for (role, bytes) in [
        ("reference", reference),
        ("mesh", mesh),
        ("geometry", geometry.as_slice()),
        ("condition", condition.get_ref().as_slice()),
        ("albedo", maps.get_ref().as_slice()),
        ("mra", maps.get_ref().as_slice()),
    ] {
        alignment[format!("{role}_sha256")] = format!("{:x}", Sha256::digest(bytes)).into();
    }
    let observations = stored_fixture_zip(&[
        ("geometry.npz", &geometry),
        ("condition_rgba.png", condition.get_ref()),
        ("albedo.png", maps.get_ref()),
        ("mra.png", maps.get_ref()),
        ("camera.json", &serde_json::to_vec(&camera).unwrap()),
        ("alignment.json", &serde_json::to_vec(&alignment).unwrap()),
    ]);
    let prepared = stored_fixture_zip(&[
        ("reconstruction.glb", mesh),
        ("observations.zip", &observations),
    ]);
    (prepared, observations)
}

#[tokio::test]
async fn retry_reuploads_retained_plex_observations_without_repeating_preparation() {
    use crate::workflow::{Endpoint, Link, Node, Prompt, RunRequest, RunStatus, Workflow};
    use std::time::Duration;

    let endpoint = json!({"id":"test/image","endpoints":[{
        "provider_tag":"fixture", "input_modalities":[{"type":"text"}],
        "output_modalities":[{"type":"image"}]
    }]});
    let models = json!({"data":[
        {"id":"prepare","worker":supra::PREPARE_WORKER,
         "architecture":{"input_modalities":["image"], "output_modalities":["3d","aligned_materials"]},
         "media":{"endpoint":supra::PREPARE_ROUTE,"result":supra::PREPARE_RESULT_MIME}},
        {"id":"texture","worker":supra::BUNDLE_WORKER,
         "architecture":{"input_modalities":["aligned_materials"],"output_modalities":["3d"]},
         "media":{"endpoint":supra::ROUTE,"bundle":supra::BUNDLE_MIME}}
    ]});
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(4, 4, image::Rgb([32, 42, 50]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mesh = fixture_glb("reconstruction");
    let textured_mesh = fixture_glb("textured");
    let (prepared, observations) = prepared_reference_fixture(png.get_ref(), &mesh);
    let upload = |asset| json_response(json!({"id": asset}));
    let submit = |id| MockResponse::json(202, json!({"id":id}).to_string());
    let status = |state| json_response(json!({"status":state}));
    let delete = || MockResponse::json(204, "");
    let (base, requests) = serve(vec![
        json_response(endpoint.clone()),
        json_response(models.clone()),
        json_response(endpoint),
        json_response(json!({"data":[{"b64_json":STANDARD.encode(png.get_ref())}]})),
        json_response(models.clone()),
        upload("source"),
        submit("prepare-job"),
        status("succeeded"),
        MockResponse::bytes(200, supra::PREPARE_RESULT_MIME, prepared),
        delete(),
        json_response(models.clone()),
        upload("expired"),
        submit("failed-texturing"),
        status("failed"),
        delete(),
        json_response(models),
        upload("fresh"),
        submit("successful-texturing"),
        status("succeeded"),
        MockResponse::bytes(200, "model/gltf-binary", textured_mesh.clone()),
        delete(),
    ])
    .await;
    let openrouter =
        OpenRouterImages::new(&format!("{base}/api/v1"), Some("fixture-key".into())).unwrap();
    let plex = PlexModels::new(ModelGateway {
        endpoint: base,
        api_key: "fixture-key".into(),
    });
    let image = openrouter
        .endpoints(&ImageCatalogEntry {
            id: "test/image".into(),
            label: "Image".into(),
        })
        .await
        .unwrap()
        .choices
        .remove(0);
    let choices = plex.catalog().await.unwrap().choices;
    let node = |choice: &ModelChoice| Node {
        title: choice.label.clone(),
        operation: choice.operation.clone(),
        schema: choice.schema.clone(),
        parameters: BTreeMap::new(),
        previous_settings: Vec::new(),
        prompts: BTreeMap::new(),
        input_values: BTreeMap::new(),
    };
    let mut workflow = Workflow::new("Preparation and texturing");
    workflow.nodes.insert("image".into(), node(&image));
    workflow.nodes.get_mut("image").unwrap().prompts.insert(
        "prompt".into(),
        Prompt::Literal {
            text: "Studio photo of a lantern".into(),
        },
    );
    for (id, input) in [("prepare", "image"), ("texture", "bundle")] {
        workflow.nodes.insert(
            id.into(),
            node(
                choices
                    .iter()
                    .find(|choice| choice.schema.inputs.contains_key(input))
                    .unwrap(),
            ),
        );
    }
    for (from, port, to, input) in [
        ("image", "image", "prepare", "image"),
        ("prepare", "bundle", "texture", "bundle"),
    ] {
        workflow
            .connect(
                Link {
                    from: Endpoint {
                        node: from.into(),
                        port: port.into(),
                    },
                    to: Endpoint {
                        node: to.into(),
                        port: input.into(),
                    },
                },
                None,
            )
            .unwrap();
    }

    let temp = tempfile::tempdir().unwrap();
    let home = crate::AgentHome::new(temp.path().join("agent"));
    let store = WorkflowStore::open(&home, temp.path()).unwrap();
    let cancel = CancellationToken::new();
    let result = tokio::time::timeout(Duration::from_secs(15), async {
        let first = store
            .run(
                RunRequest {
                    workflow_id: "prop".into(),
                    document: workflow,
                    target: "texture".into(),
                    inputs: BTreeMap::new(),
                },
                &cancel,
                |call| async {
                    match call.id.as_str() {
                        "image" => openrouter.invoke(&store, call).await,
                        "prepare" | "texture" => plex.invoke(&store, call).await,
                        other => panic!("Unexpected node {other}"),
                    }
                },
            )
            .await
            .unwrap();
        assert_eq!(first.status, RunStatus::Failed);
        assert_eq!(
            first.nodes["texture"].job_id.as_deref(),
            Some("failed-texturing")
        );
        assert_eq!(first.nodes["prepare"].status, RunStatus::Succeeded);
        assert_eq!(first.nodes["prepare"].outputs.len(), 2);
        let reopened = WorkflowStore::open(&home, temp.path()).unwrap();
        let retry = reopened
            .retry("prop", &first.id, &cancel, |call| async {
                assert_eq!(call.id, "texture");
                plex.invoke(&reopened, call).await
            })
            .await
            .unwrap();
        assert_eq!(retry.status, RunStatus::Succeeded);
        assert_eq!(
            retry.nodes["texture"].job_id.as_deref(),
            Some("successful-texturing")
        );
        assert_eq!(
            retry.nodes["prepare"].reused_from.as_deref(),
            Some(first.id.as_str())
        );
        assert_eq!(
            retry.nodes["prepare"].outputs,
            first.nodes["prepare"].outputs
        );
        let WorkflowValue::Artifact { asset, .. } = &retry.nodes["prepare"].outputs["mesh"] else {
            panic!("Preparation did not retain a reconstruction mesh");
        };
        let mut retained = Vec::new();
        reopened.copy_asset(asset, &mut retained).unwrap();
        assert_eq!(retained, mesh);
        let WorkflowValue::Artifact { asset, .. } = &retry.nodes["texture"].outputs["mesh"] else {
            panic!("Texturing did not retain a PBR mesh");
        };
        retained.clear();
        reopened.copy_asset(asset, &mut retained).unwrap();
        assert_eq!(retained, textured_mesh);
    })
    .await;
    assert!(result.is_ok(), "Loopback workflow timed out");
    let wire = requests.lock().unwrap();
    let uploads: Vec<_> = wire
        .iter()
        .filter(|request| request.path == "/v1/assets")
        .collect();
    assert_eq!(uploads.len(), 3);
    assert_eq!(uploads[0].body_bytes, *png.get_ref());
    for upload in &uploads[1..] {
        assert_eq!(upload.body_bytes, observations);
    }
    let jobs: Vec<_> = wire
        .iter()
        .filter(|request| request.path == "/v1/jobs")
        .map(|request| request.json())
        .collect();
    assert_eq!(
        jobs,
        [
            json!({"path":supra::PREPARE_ROUTE,"request":{"model":"prepare","image":{"asset_id":"source"}}}),
            json!({"path":supra::ROUTE,"request":{"model":"texture","bundle":{"asset_id":"expired"}}}),
            json!({"path":supra::ROUTE,"request":{"model":"texture","bundle":{"asset_id":"fresh"}}}),
        ]
    );
    assert_eq!(
        wire.iter()
            .filter(|request| request.method == "DELETE")
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        [
            "/v1/assets/source",
            "/v1/assets/expired",
            "/v1/assets/fresh"
        ]
    );
}
