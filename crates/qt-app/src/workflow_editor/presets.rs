use std::collections::BTreeMap;

use qt_core::workflow::{
    Count, InputPort, Node, Operation, OperationSchema, OutputPort, ValueSpec, WorkflowValue,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Profile {
    Text,
    Image,
    GuidedImage,
    SingleView,
    MultiView,
    Materials,
}

impl Profile {
    pub const ALL: [Self; 6] = [
        Self::Text,
        Self::Image,
        Self::GuidedImage,
        Self::SingleView,
        Self::MultiView,
        Self::Materials,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Image => "Image",
            Self::GuidedImage => "Image with reference and caption",
            Self::SingleView => "Single-view reconstruction",
            Self::MultiView => "Calibrated reconstruction",
            Self::Materials => "Material completion",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::GuidedImage => "guided-image",
            Self::SingleView => "single-view",
            Self::MultiView => "multi-view",
            Self::Materials => "materials",
        }
    }

    pub fn current(operation: &Operation) -> Option<Self> {
        let Operation::Model {
            connection, model, ..
        } = operation
        else {
            return None;
        };
        (connection == "fixture")
            .then(|| Self::ALL.into_iter().find(|profile| profile.id() == model))
            .flatten()
    }

    pub fn operation(self) -> Operation {
        Operation::Model {
            connection: "fixture".into(),
            model: self.id().into(),
            operation: self.id().into(),
        }
    }

    pub fn schema(self) -> OperationSchema {
        let mut schema = empty_schema();
        let text = spec("text", "text/plain");
        let image = spec("image", "image/png");
        let mesh = spec("mesh", "model/gltf-binary");
        let mut inputs = |id, label, value, sources| {
            schema.inputs.insert(
                String::from(id),
                InputPort {
                    label: String::from(label),
                    value,
                    sources,
                },
            );
        };
        let mut outputs = |id, label, value| {
            schema.outputs.insert(
                String::from(id),
                OutputPort {
                    label: String::from(label),
                    value,
                },
            );
        };
        match self {
            Self::Text => {
                inputs("prompt", "Prompt", text.clone(), Count::ONE);
                outputs("text", "Text", text);
            }
            Self::Image | Self::GuidedImage => {
                inputs("prompt", "Prompt", text.clone(), Count::ONE);
                outputs("image", "Image", image.clone());
                if self == Self::GuidedImage {
                    inputs("reference", "Reference image", image, Count::OPTIONAL);
                    outputs("caption", "Caption", text);
                }
            }
            Self::SingleView => {
                inputs("image", "Reference image", image, Count::ONE);
                outputs("mesh", "Mesh", mesh);
            }
            Self::MultiView => {
                let mut views = spec("calibrated_views", "application/json");
                views.metadata.insert("camera".into());
                views.items = Some(Count { min: 4, max: None });
                inputs("views", "Calibrated views", views, Count::ONE);
                outputs("mesh", "Mesh", mesh);
            }
            Self::Materials => {
                let mut bundle = spec("aligned_materials", "application/json");
                bundle.metadata.insert("camera".into());
                inputs("bundle", "Aligned observations", bundle, Count::ONE);
                outputs("mesh", "PBR mesh", mesh);
            }
        }
        schema
    }

    pub fn node(self) -> Node {
        node(self.label(), self.operation(), self.schema())
    }
}

pub(super) fn spec(kind: &str, media: &str) -> ValueSpec {
    ValueSpec {
        kind: kind.into(),
        formats: [media.into()].into(),
        metadata: Default::default(),
        items: None,
    }
}

fn empty_schema() -> OperationSchema {
    OperationSchema {
        revision: "fixture-v1".into(),
        inputs: BTreeMap::new(),
        outputs: BTreeMap::new(),
        parameters: BTreeMap::new(),
    }
}

pub(super) fn input(label: &str, port: &str, value: ValueSpec, content: WorkflowValue) -> Node {
    let mut schema = empty_schema();
    schema.outputs.insert(
        port.into(),
        OutputPort {
            label: port.into(),
            value,
        },
    );
    let mut input = node(label, Operation::Input, schema);
    input.input_values.insert(port.into(), content);
    input
}

pub(super) fn template() -> Node {
    let mut schema = empty_schema();
    let value = spec("text", "text/plain");
    schema.inputs.insert(
        "text".into(),
        InputPort {
            label: "Prompt".into(),
            value: value.clone(),
            sources: Count::ONE,
        },
    );
    schema.outputs.insert(
        "text".into(),
        OutputPort {
            label: "Resolved prompt".into(),
            value,
        },
    );
    node("Prompt template", Operation::Template, schema)
}

pub(super) fn output(value: ValueSpec) -> Node {
    let mut schema = empty_schema();
    schema.inputs.insert(
        "output".into(),
        InputPort {
            label: value.kind.clone(),
            value: value.clone(),
            sources: Count::ONE,
        },
    );
    schema.outputs.insert(
        "output".into(),
        OutputPort {
            label: value.kind.clone(),
            value,
        },
    );
    node("Output", Operation::Output, schema)
}

pub(super) fn node(title: &str, operation: Operation, schema: OperationSchema) -> Node {
    Node {
        title: title.into(),
        operation,
        schema,
        parameters: BTreeMap::new(),
        previous_settings: Vec::new(),
        prompts: BTreeMap::new(),
        input_values: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_core::workflow::{BindingIssue, Endpoint, Link, LinkState, Workflow};

    fn link(from: (&str, &str), to: (&str, &str)) -> Link {
        let endpoint = |(node, port): (&str, &str)| Endpoint {
            node: node.into(),
            port: port.into(),
        };
        Link {
            from: endpoint(from),
            to: endpoint(to),
        }
    }

    #[test]
    fn fixture_model_switches_keep_compatible_links_and_restore_removed_ports() {
        let mut workflow = Workflow::new("Model switch");
        workflow.nodes = [
            ("reference".into(), Profile::Image.node()),
            ("generator".into(), Profile::Image.node()),
            ("reconstruction".into(), Profile::SingleView.node()),
            ("caption_reader".into(), Profile::Text.node()),
            (
                "mesh_output".into(),
                output(spec("mesh", "model/gltf-binary")),
            ),
        ]
        .into();
        let image = link(("generator", "image"), ("reconstruction", "image"));
        let mesh = link(("reconstruction", "mesh"), ("mesh_output", "output"));
        workflow.connect(image.clone(), None).unwrap();
        workflow.connect(mesh.clone(), None).unwrap();

        let switch = |document: &Workflow, node, profile: Profile| {
            document
                .preview_operation(node, profile.operation(), profile.schema())
                .unwrap()
                .document
        };
        let mut guided = switch(&workflow, "generator", Profile::GuidedImage);
        assert_eq!(guided.links, [image.clone(), mesh.clone()]);
        assert_eq!(guided.link_states(), [LinkState::Active, LinkState::Active]);
        let reference = link(("reference", "image"), ("generator", "reference"));
        let caption = link(("generator", "caption"), ("caption_reader", "prompt"));
        guided.connect(reference.clone(), None).unwrap();
        guided.connect(caption.clone(), None).unwrap();

        let plain = switch(&guided, "generator", Profile::Image);
        assert_eq!(plain.links, [image.clone(), mesh, reference, caption]);
        assert_eq!(
            plain.link_states(),
            [
                LinkState::Active,
                LinkState::Active,
                LinkState::Repair(BindingIssue::MissingInput),
                LinkState::Repair(BindingIssue::MissingOutput),
            ]
        );
        let restored = switch(&plain, "generator", Profile::GuidedImage);
        assert_eq!(restored.links, guided.links);
        assert_eq!(restored.link_states(), vec![LinkState::Active; 4]);

        let calibrated = switch(&restored, "reconstruction", Profile::MultiView);
        assert_eq!(calibrated.links, restored.links);
        assert_eq!(
            calibrated.link_states(),
            [
                LinkState::Repair(BindingIssue::MissingInput),
                LinkState::Active,
                LinkState::Active,
                LinkState::Active,
            ]
        );
        let single = switch(&calibrated, "reconstruction", Profile::SingleView);
        assert_eq!(single.links, restored.links);
        assert_eq!(single.link_states(), vec![LinkState::Active; 4]);
    }
}
