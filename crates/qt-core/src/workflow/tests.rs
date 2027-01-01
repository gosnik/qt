use std::collections::{BTreeMap, BTreeSet};

use super::*;

fn value(kind: &str) -> ValueSpec {
    ValueSpec {
        kind: kind.into(),
        formats: Default::default(),
        metadata: Default::default(),
        items: None,
    }
}

fn node(title: &str, inputs: &[(&str, &str)], outputs: &[(&str, &str)]) -> Node {
    Node {
        title: title.into(),
        operation: Operation::Adapter {
            adapter: "fixture".into(),
            operation: title.into(),
        },
        schema: OperationSchema {
            revision: "fixture-v1".into(),
            inputs: inputs
                .iter()
                .map(|(id, kind)| {
                    (
                        id.to_string(),
                        InputPort {
                            label: id.to_string(),
                            value: value(kind),
                            sources: Count::ONE,
                        },
                    )
                })
                .collect(),
            outputs: outputs
                .iter()
                .map(|(id, kind)| {
                    (
                        id.to_string(),
                        OutputPort {
                            label: id.to_string(),
                            value: value(kind),
                        },
                    )
                })
                .collect(),
            parameters: BTreeMap::new(),
        },
        parameters: BTreeMap::new(),
        previous_settings: Vec::new(),
        prompts: BTreeMap::new(),
        input_values: BTreeMap::new(),
    }
}

fn endpoint(node: &str, port: &str) -> Endpoint {
    Endpoint {
        node: node.into(),
        port: port.into(),
    }
}

fn link(from: &str, output: &str, to: &str, input: &str) -> Link {
    Link {
        from: endpoint(from, output),
        to: endpoint(to, input),
    }
}

#[test]
fn offline_reload_preserves_repairable_links_and_allows_model_switch_back() {
    let mut workflow = Workflow::new("Relightable prop");
    let single_view = node("Reconstruct", &[("image", "image")], &[("mesh", "mesh")]);
    workflow.nodes = BTreeMap::from([
        (
            "source".into(),
            node("Reference", &[], &[("image", "image")]),
        ),
        ("reconstruct".into(), single_view.clone()),
        ("result".into(), node("Preview", &[("mesh", "mesh")], &[])),
        (
            "sibling".into(),
            node("Image preview", &[("image", "image")], &[]),
        ),
    ]);
    workflow.links = vec![
        link("source", "image", "reconstruct", "image"),
        link("reconstruct", "mesh", "result", "mesh"),
        link("source", "image", "sibling", "image"),
    ];
    workflow
        .positions
        .insert("reconstruct".into(), Position { x: 50.5, y: -32.0 });

    let reconstruct = workflow.nodes.get_mut("reconstruct").unwrap();
    reconstruct.schema.inputs = node("Multiview", &[("views", "calibrated_views")], &[])
        .schema
        .inputs;
    reconstruct.schema.revision = "multiview-v2".into();

    let saved = serde_json::to_vec(&workflow.to_json().unwrap()).unwrap();
    let mut reopened = Workflow::from_json(&saved).unwrap();
    assert_eq!(reopened, workflow);
    assert_eq!(
        reopened.link_states(),
        [
            LinkState::Repair(BindingIssue::MissingInput),
            LinkState::Active,
            LinkState::Active,
        ]
    );
    assert!(
        reopened
            .plan("result")
            .unwrap_err()
            .contains(&PlanIssue::Required {
                port: endpoint("reconstruct", "views"),
                min: 1,
                actual: 0,
            })
    );
    assert_eq!(
        reopened.plan("sibling").unwrap().order,
        ["source", "sibling"]
    );

    reopened.nodes.insert("reconstruct".into(), single_view);
    assert_eq!(
        reopened.plan("result").unwrap().order,
        ["source", "reconstruct", "result"]
    );
    assert_eq!(reopened.links, workflow.links);
}

#[test]
fn template_dependencies_are_scoped_and_restore_parked_prompt_links() {
    let mut workflow = Workflow::new("Prompt writing");
    workflow.nodes = BTreeMap::from([
        ("brief".into(), node("Brief", &[], &[("text", "text")])),
        ("writer".into(), node("Writer", &[], &[("text", "text")])),
        (
            "image".into(),
            node("Image", &[("prompt", "text")], &[("image", "image")]),
        ),
    ]);
    workflow.links = vec![link("writer", "text", "image", "prompt")];
    let prompt = Prompt::Template {
        template: "studio".into(),
        revision: "3".into(),
        body: "Studio still of {{ inputs.subject }}.".into(),
        tokens: BTreeMap::from([
            (
                "inputs.subject".into(),
                TextBinding::Output {
                    endpoint: endpoint("brief", "text"),
                },
            ),
            (
                "unused".into(),
                TextBinding::Output {
                    endpoint: endpoint("writer", "text"),
                },
            ),
        ]),
    };
    assert_eq!(
        prompt
            .resolve(|_| Some("a box labeled {{ literal }}".into()))
            .unwrap(),
        "Studio still of a box labeled {{ literal }}."
    );
    workflow
        .nodes
        .get_mut("image")
        .unwrap()
        .prompts
        .insert("prompt".into(), prompt);
    assert_eq!(workflow.link_states(), [LinkState::Parked]);
    assert_eq!(workflow.plan("image").unwrap().order, ["brief", "image"]);
    workflow.nodes.get_mut("image").unwrap().prompts.clear();
    assert_eq!(workflow.plan("image").unwrap().order, ["writer", "image"]);
}

#[test]
fn stale_nodes_follow_template_and_link_dependencies_but_ignore_presentation_edits() {
    let mut recorded = Workflow::new("Stale nodes");
    let mut source = node("Source", &[], &[("text", "text")]);
    source.operation = Operation::Input;
    source.input_values.insert(
        "text".into(),
        WorkflowValue::Text {
            text: "original".into(),
        },
    );
    recorded.nodes = BTreeMap::from([
        ("source".into(), source),
        ("linked".into(), node("Linked", &[("text", "text")], &[])),
        (
            "templated".into(),
            node("Templated", &[("prompt", "text")], &[]),
        ),
        ("sibling".into(), node("Sibling", &[], &[("text", "text")])),
    ]);
    recorded.links = vec![link("source", "text", "linked", "text")];
    recorded.nodes.get_mut("templated").unwrap().prompts.insert(
        "prompt".into(),
        Prompt::Template {
            template: "fixture".into(),
            revision: "1".into(),
            body: "Use {{ inputs.text }}".into(),
            tokens: BTreeMap::from([(
                "inputs.text".into(),
                TextBinding::Output {
                    endpoint: endpoint("source", "text"),
                },
            )]),
        },
    );

    let mut current = recorded.clone();
    current
        .positions
        .insert("linked".into(), Position { x: 10.0, y: 20.0 });
    current.nodes.get_mut("linked").unwrap().title = "Renamed".into();
    assert!(current.stale_nodes_since(&recorded).is_empty());

    current
        .nodes
        .get_mut("source")
        .unwrap()
        .input_values
        .insert(
            "text".into(),
            WorkflowValue::Text {
                text: "edited".into(),
            },
        );
    assert_eq!(
        current.stale_nodes_since(&recorded),
        BTreeSet::from(["source".into(), "linked".into(), "templated".into()])
    );
}

#[test]
fn only_reordering_sources_on_the_same_input_stales_its_consumer() {
    let mut original = Workflow::new("Ordered sources");
    let left = node("Left", &[], &[("image", "image")]);
    let right = node("Right", &[], &[("image", "image")]);
    let mut edit = node("Edit", &[("references", "image"), ("mask", "image")], &[]);
    edit.schema.inputs.get_mut("references").unwrap().sources = Count {
        min: 1,
        max: Some(2),
    };
    original.nodes = BTreeMap::from([
        ("left".into(), left),
        ("right".into(), right),
        ("edit".into(), edit),
    ]);
    original.links = vec![
        link("left", "image", "edit", "references"),
        link("right", "image", "edit", "references"),
        link("right", "image", "edit", "mask"),
    ];
    let mut edited = original.clone();
    edited.links.swap(1, 2);
    assert!(edited.stale_nodes_since(&original).is_empty());
    edited.links.swap(0, 2);
    assert_eq!(
        edited.stale_nodes_since(&original),
        BTreeSet::from(["edit".into()])
    );
}

#[test]
fn calibrated_sets_require_formats_metadata_and_cardinality() {
    let mut required = value("calibrated_views");
    required
        .formats
        .insert("application/vnd.qt.views+json".into());
    required.metadata.insert("intrinsics".into());
    required.items = Some(Count {
        min: 4,
        max: Some(4),
    });

    let mut provided = value("calibrated_views");
    assert_eq!(required.accepts(&provided), Err(Mismatch::Format));
    provided.formats = required.formats.clone();
    assert_eq!(
        required.accepts(&provided),
        Err(Mismatch::Metadata(vec!["intrinsics".into()]))
    );
    provided.metadata = required.metadata.clone();
    provided.items = Some(Count { min: 4, max: None });
    assert_eq!(required.accepts(&provided), Err(Mismatch::Items));
    provided.items = required.items;
    assert_eq!(required.accepts(&provided), Ok(()));
}

#[test]
fn restoring_a_port_does_not_reactivate_a_cycle() {
    let mut workflow = Workflow::new("Cycle after model switch");
    workflow.nodes = BTreeMap::from([
        (
            "a".into(),
            node("A", &[("text", "text")], &[("text", "text")]),
        ),
        (
            "b".into(),
            node("B", &[("text", "text")], &[("text", "text")]),
        ),
    ]);
    workflow.links = vec![
        link("a", "text", "b", "text"),
        link("b", "text", "a", "text"),
    ];
    assert_eq!(
        workflow.link_states(),
        [LinkState::Active, LinkState::Repair(BindingIssue::Cycle)]
    );
    assert!(workflow.plan("b").unwrap_err().contains(&PlanIssue::Link(
        workflow.links[1].clone(),
        BindingIssue::Cycle,
    )));
}

#[test]
fn store_rejects_a_stale_save_and_keeps_projects_separate() {
    let root = tempfile::tempdir().unwrap();
    let home = crate::AgentHome::new(root.path().join("home"));
    let first = root.path().join("first");
    let second = root.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let first_store = WorkflowStore::open(&home, &first).unwrap();
    let second_store = WorkflowStore::open(&home, &second).unwrap();
    let id = "relightable-prop";
    let original = Workflow::new("Original");
    let revision = first_store.save(id, None, &original).unwrap();
    let version_one = first_store.load(id).unwrap().unwrap();
    assert_eq!(version_one.revision, revision);
    assert_eq!(version_one.document, original);
    assert_eq!(first_store.list().unwrap(), [id]);

    let changed = Workflow::new("Concurrent editor");
    first_store.save(id, Some(&revision), &changed).unwrap();
    let stale = first_store
        .save(id, Some(&revision), &original)
        .unwrap_err();
    assert!(stale.downcast_ref::<WorkflowConflict>().is_some());
    assert_eq!(first_store.load(id).unwrap().unwrap().document, changed);

    assert!(second_store.load(id).unwrap().is_none());
    second_store.save(id, None, &original).unwrap();
    assert_eq!(second_store.load(id).unwrap().unwrap().document, original);
    assert!(first_store.load("../second").is_err());
}

#[test]
fn saved_prompt_revisions_preserve_bindings_without_sharing_node_context() {
    let root = tempfile::tempdir().unwrap();
    let home = crate::AgentHome::new(root.path().join("home"));
    let first = root.path().join("first");
    let second = root.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let store = WorkflowStore::open(&home, &first).unwrap();
    let original = SavedPromptTemplate {
        id: "prop".into(),
        revision: "1".into(),
        body: "Render {{inputs.subject}} as {{style}}.".into(),
    };
    store.save_prompt_template(original.clone()).unwrap();
    let mut draft = original.clone();
    draft.body = "Model {{inputs.subject}} at {{scale}} scale.".into();
    assert!(store.save_prompt_template(draft.clone()).is_err());
    draft.revision = "2".into();
    store.save_prompt_template(draft.clone()).unwrap();
    let reopened = WorkflowStore::open(&home, &first).unwrap();
    assert_eq!(
        reopened.prompt_templates().unwrap(),
        [original.clone(), draft.clone()]
    );
    assert!(reopened.list().unwrap().is_empty());
    assert!(
        WorkflowStore::open(&home, &second)
            .unwrap()
            .prompt_templates()
            .unwrap()
            .is_empty()
    );

    let bindings = BTreeMap::from([
        (
            "inputs.subject".into(),
            TextBinding::Output {
                endpoint: endpoint("brief", "text"),
            },
        ),
        (
            "style".into(),
            TextBinding::Literal {
                text: "hand-painted".into(),
            },
        ),
    ]);
    let old = original.bind(&bindings).unwrap();
    assert_eq!(
        old.resolve(|_| Some("a lantern".into())).unwrap(),
        "Render a lantern as hand-painted."
    );
    let newer = draft.bind(&bindings).unwrap();
    assert!(
        matches!(newer.output_bindings(), Err(BindingIssue::MissingToken(name)) if name == "scale")
    );
    assert_eq!(
        newer,
        Prompt::Template {
            template: "prop".into(),
            revision: "2".into(),
            body: "Model {{inputs.subject}} at {{scale}} scale.".into(),
            tokens: BTreeMap::from([("inputs.subject".into(), bindings["inputs.subject"].clone())]),
        }
    );
}

#[test]
fn operation_preview_restores_compatible_settings_without_mutating_current_document() {
    let mut workflow = Workflow::new("Render");
    let mut fast = node("Render image", &[("prompt", "text")], &[("image", "image")]);
    let quality = Parameter {
        label: "Quality".into(),
        default: "draft".into(),
        constraint: ParameterConstraint::Choice {
            values: vec!["draft".into(), "high".into()],
        },
    };
    fast.schema.parameters.insert("quality".into(), quality);
    fast.parameters.insert("quality".into(), "high".into());
    let other = node(
        "Edit image",
        &[("reference", "image")],
        &[("image", "image")],
    );
    workflow.nodes.insert("render".into(), fast.clone());
    workflow
        .nodes
        .insert("brief".into(), node("Brief", &[], &[("text", "text")]));
    workflow
        .links
        .push(link("brief", "text", "render", "prompt"));

    let edit = workflow
        .preview_operation("render", other.operation, other.schema)
        .unwrap();
    assert_eq!(
        edit.links[0].after,
        LinkState::Repair(BindingIssue::MissingInput)
    );
    assert_eq!(workflow.nodes["render"].parameters["quality"], "high");
    assert!(edit.document.nodes["render"].parameters.is_empty());

    let restored = edit
        .document
        .preview_operation("render", fast.operation, fast.schema)
        .unwrap();
    assert_eq!(restored.links[0].after, LinkState::Active);
    assert_eq!(
        restored.document.nodes["render"].parameters["quality"],
        "high"
    );
}

#[test]
fn explicit_reconnection_preserves_order_and_rejects_invalid_replacements() {
    let mut workflow = Workflow::new("Views");
    let mut target = node("Join", &[("images", "image")], &[]);
    target.schema.inputs.get_mut("images").unwrap().sources = Count {
        min: 2,
        max: Some(2),
    };
    workflow.nodes.insert("join".into(), target);
    for id in ["front", "back", "replacement"] {
        workflow
            .nodes
            .insert(id.into(), node(id, &[], &[("value", "image")]));
    }
    workflow
        .nodes
        .insert("bad".into(), node("Bad", &[], &[("value", "text")]));
    let old = link("front", "value", "join", "images");
    let back = link("back", "value", "join", "images");
    workflow.connect(old.clone(), None).unwrap();
    workflow.connect(back.clone(), None).unwrap();
    let new = link("replacement", "value", "join", "images");
    assert_eq!(
        workflow.connect(new.clone(), None),
        Err(ConnectError::Invalid(BindingIssue::Capacity))
    );
    assert!(matches!(
        workflow.connect(link("bad", "value", "join", "images"), Some(&old)),
        Err(ConnectError::Invalid(BindingIssue::Type(_)))
    ));
    assert_eq!(workflow.links, [old.clone(), back.clone()]);
    workflow.connect(new.clone(), Some(&old)).unwrap();
    assert_eq!(workflow.plan("join").unwrap().links, [new, back]);
}

#[tokio::test]
async fn fixture_run_records_inputs_and_retries_materials_from_retained_artifacts() {
    use std::future::ready;
    use tokio_util::sync::CancellationToken;

    let root = tempfile::tempdir().unwrap();
    let home = crate::AgentHome::new(root.path().join("home"));
    let store = WorkflowStore::open(&home, root.path()).unwrap();
    let mut workflow = Workflow::new("Fixture prop");
    let mut brief = node("Brief", &[], &[("text", "text")]);
    brief.operation = Operation::Input;
    let mut image = node(
        "Generate image",
        &[("prompt", "text")],
        &[("image", "image")],
    );
    image.prompts.insert(
        "prompt".into(),
        Prompt::Template {
            template: "fixture-studio".into(),
            revision: "1".into(),
            body: "Studio photo of {{subject}}".into(),
            tokens: BTreeMap::from([(
                "subject".into(),
                TextBinding::Output {
                    endpoint: endpoint("brief", "text"),
                },
            )]),
        },
    );
    let mesh = node("Reconstruct", &[("image", "image")], &[("mesh", "mesh")]);
    let mut prep = node(
        "Prepare observations",
        &[("image", "image"), ("mesh", "mesh")],
        &[("bundle", "aligned_materials")],
    );
    let mut pbr = node(
        "PBR",
        &[("bundle", "aligned_materials")],
        &[("mesh", "mesh")],
    );
    for contract in [
        &mut prep.schema.outputs.get_mut("bundle").unwrap().value,
        &mut pbr.schema.inputs.get_mut("bundle").unwrap().value,
    ] {
        contract.metadata.insert("camera".into());
    }
    let mut output = node("Export", &[("mesh", "mesh")], &[("mesh", "mesh")]);
    output.operation = Operation::Output;
    workflow.nodes = BTreeMap::from([
        ("brief".into(), brief),
        ("image".into(), image),
        ("mesh".into(), mesh),
        ("prep".into(), prep),
        ("pbr".into(), pbr),
        ("export".into(), output),
    ]);
    workflow.links = vec![
        link("image", "image", "mesh", "image"),
        link("image", "image", "prep", "image"),
        link("mesh", "mesh", "prep", "mesh"),
        link("prep", "bundle", "pbr", "bundle"),
        link("pbr", "mesh", "export", "mesh"),
    ];
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(1, 1, image::Rgba([217, 128, 56, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let image = fixture_asset(&store, "image", "image/png", png.get_ref());
    let mesh = fixture_asset(&store, "mesh", "model/gltf-binary", b"fixture mesh");
    let mut bundle = fixture_asset(
        &store,
        "aligned_materials",
        "application/json",
        br#"{"fixture":true}"#,
    );
    if let WorkflowValue::Artifact { metadata, .. } = &mut bundle {
        metadata.insert("camera".into(), serde_json::json!({"distance": 2.0}));
    }
    let source = WorkflowValue::Text {
        text: "a lantern".into(),
    };
    let inputs = BTreeMap::from([("brief".into(), BTreeMap::from([("text".into(), source)]))]);
    let cancel = CancellationToken::new();
    let mut calls = Vec::new();
    let first = store
        .run(
            RunRequest {
                workflow_id: "fixture".into(),
                document: workflow.clone(),
                target: "export".into(),
                inputs,
            },
            &cancel,
            |call| {
                calls.push(call.id.clone());
                let receipt = match call.id.as_str() {
                    "image" => {
                        assert_eq!(
                            call.inputs["prompt"],
                            [WorkflowValue::Text {
                                text: "Studio photo of a lantern".into()
                            }]
                        );
                        Ok(fixture_receipt("image", image.clone()))
                    }
                    "mesh" => {
                        assert_eq!(
                            call.inputs["image"].as_slice(),
                            std::slice::from_ref(&image)
                        );
                        Ok(fixture_receipt("mesh", mesh.clone()))
                    }
                    "prep" => {
                        assert_eq!(
                            call.inputs["image"].as_slice(),
                            std::slice::from_ref(&image)
                        );
                        assert_eq!(call.inputs["mesh"].as_slice(), std::slice::from_ref(&mesh));
                        Ok(fixture_receipt("bundle", bundle.clone()))
                    }
                    "pbr" => Err(NodeJobError {
                        job_id: "pbr-first".into(),
                        message: "Fixture worker disconnected".into(),
                    }
                    .into()),
                    found => panic!("Unexpected adapter: {found}"),
                };
                ready(receipt)
            },
        )
        .await
        .unwrap();
    assert_eq!(calls, ["image", "mesh", "prep", "pbr"]);
    assert_eq!(first.status, RunStatus::Failed);
    assert_eq!(first.nodes["export"].status, RunStatus::Blocked);
    assert_eq!(first.nodes["pbr"].job_id.as_deref(), Some("pbr-first"));
    assert_eq!(
        first.value_for_link(&link("image", "image", "prep", "image")),
        Some(&image)
    );
    assert_eq!(
        first.value_for_link(&link("pbr", "mesh", "export", "mesh")),
        None
    );

    let reopened = WorkflowStore::open(&home, root.path()).unwrap();
    let mut edited = workflow;
    edited.nodes.get_mut("pbr").unwrap().schema.revision = "new-revision".into();
    reopened.save("fixture", None, &edited).unwrap();
    let second = reopened
        .retry("fixture", &first.id, &cancel, |call| {
            assert_eq!(call.id, "pbr");
            assert_eq!(call.schema.revision, "fixture-v1");
            assert_eq!(
                call.inputs["bundle"].as_slice(),
                std::slice::from_ref(&bundle)
            );
            ready(Ok(fixture_receipt("mesh", mesh.clone())))
        })
        .await
        .unwrap();

    assert_eq!(second.status, RunStatus::Succeeded);
    assert_eq!(second.retry_of.as_deref(), Some(first.id.as_str()));
    assert_eq!(second.nodes["export"].outputs["mesh"], mesh);
    assert_eq!(
        second.value_for_link(&link("pbr", "mesh", "export", "mesh")),
        Some(&mesh)
    );
    assert_eq!(
        second.value_for_link(&link("mesh", "mesh", "export", "mesh")),
        None
    );
    assert_eq!(
        second.nodes["mesh"].reused_from.as_deref(),
        Some(first.id.as_str())
    );
    let listed = reopened.list_runs("fixture").await.unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&first.id) && listed.contains(&second.id));
    assert!(reopened.list_runs("unrelated").await.unwrap().is_empty());
    let persisted = reopened.load_run("fixture", &first.id).await.unwrap();
    assert_eq!(persisted.status, RunStatus::Failed);
    assert_eq!(persisted.nodes["prep"].inputs, first.nodes["prep"].inputs);
    if let WorkflowValue::Artifact { asset, .. } = image {
        let mut restored = Vec::new();
        reopened.copy_asset(&asset, &mut restored).unwrap();
        assert_eq!(&restored, png.get_ref());
        std::fs::write(
            reopened.directory.join("assets").join(asset.hash()),
            b"corrupt",
        )
        .unwrap();
        let error = reopened
            .retry(
                "fixture",
                &first.id,
                &cancel,
                |_| -> std::future::Ready<anyhow::Result<NodeReceipt>> {
                    panic!("Retry with a corrupt artifact must stop before dispatch");
                },
            )
            .await
            .unwrap_err();
        assert!(format!("{error:#}").contains("has changed"));
    } else {
        unreachable!("image fixture must be an artifact");
    }
}

#[tokio::test]
async fn active_cancellation_prevents_downstream_dispatch() {
    use tokio_util::sync::CancellationToken;

    let root = tempfile::tempdir().unwrap();
    let home = crate::AgentHome::new(root.path().join("home"));
    let store = WorkflowStore::open(&home, root.path()).unwrap();
    let mut workflow = Workflow::new("Cancellation");
    workflow
        .nodes
        .insert("first".into(), node("First", &[], &[("text", "text")]));
    workflow
        .nodes
        .insert("next".into(), node("Next", &[("text", "text")], &[]));
    workflow.links.push(link("first", "text", "next", "text"));

    let cancel = CancellationToken::new();
    let (tx, mut rx) = tokio::sync::watch::channel(None);
    let execution = store.run(
        RunRequest {
            workflow_id: "cancel-fixture".into(),
            document: workflow,
            target: "next".into(),
            inputs: BTreeMap::new(),
        },
        RunControl {
            cancel: &cancel,
            updates: Some(&tx),
        },
        |call| async move {
            assert_eq!(call.id, "first");
            call.report_job("cancelled-job");
            call.cancel.cancelled().await;
            Ok(NodeReceipt {
                outputs: [(
                    "text".into(),
                    WorkflowValue::Text {
                        text: "Late result".into(),
                    },
                )]
                .into(),
                job_id: None,
            })
        },
    );
    let cancel_active_job = async {
        let attempt = rx
            .wait_for(|update| {
                update.as_ref().is_some_and(|run| {
                    run.nodes["first"].job_id.as_deref() == Some("cancelled-job")
                })
            })
            .await
            .unwrap()
            .as_ref()
            .unwrap()
            .id
            .clone();
        let active = store.load_run("cancel-fixture", &attempt).await.unwrap();
        assert_eq!(active.nodes["first"].status, RunStatus::Running);
        assert_eq!(
            active.nodes["first"].job_id.as_deref(),
            Some("cancelled-job")
        );
        cancel.cancel();
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(execution, cancel_active_job)
    })
    .await
    .unwrap();
    let result = result.unwrap();
    let saved = store.load_run("cancel-fixture", &result.id).await.unwrap();
    assert_eq!(saved.status, RunStatus::Cancelled);
    assert_eq!(rx.borrow().as_ref().unwrap().status, saved.status);
    assert_eq!(saved.nodes["first"].status, RunStatus::Cancelled);
    assert!(saved.nodes["first"].outputs.is_empty());
    assert_eq!(
        saved.nodes["first"].job_id.as_deref(),
        Some("cancelled-job")
    );
    assert_eq!(saved.nodes["next"].status, RunStatus::Cancelled);
}

fn fixture_asset(store: &WorkflowStore, kind: &str, format: &str, bytes: &[u8]) -> WorkflowValue {
    WorkflowValue::Artifact {
        asset: store.retain_asset(bytes).unwrap(),
        kind: kind.into(),
        format: format.into(),
        metadata: BTreeMap::new(),
        items: None,
    }
}

fn fixture_receipt(port: &str, value: WorkflowValue) -> NodeReceipt {
    NodeReceipt {
        outputs: BTreeMap::from([(port.into(), value)]),
        job_id: Some(format!("fixture-{port}")),
    }
}
