use crate::workbench::{Manager, digest, pack};
use qt_core::AgentHome;
use serde_json::json;
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};

#[test]
fn revision_workflow_readback_is_project_bound_and_revocable() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = AgentHome::new(tmp.path().join("home"));
    let manager = Manager::new(&home);
    let other = Manager::new(&home);
    let project = tmp.path().join("project");
    let second = tmp.path().join("second");
    fs::create_dir(&project)?;
    fs::create_dir(&second)?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/revision");
    let bytes = pack::pack(&source)?;
    let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&hash, true)?;
    let grants = BTreeSet::from(["plugin.storage".to_owned()]);
    let wb = manager.activate(&project, &hash, grants.clone())?;
    manager.activate(&second, &hash, grants)?;
    let binding = wb.workflow_binding().unwrap().clone();
    assert_eq!(binding.read(&other, &project)?.revision, 0);
    assert!(binding.read(&other, &second).is_err());
    let call = |verb: &str, input: serde_json::Value| {
        other.invoke(
            &project,
            &format!("example.revision.workflow.{verb}"),
            &input.to_string(),
            Arc::default(),
        )
    };
    call(
        "start",
        json!({"revision":0,"run_id":"r","artifact_id":"doc",
        "artifact_revision":"v1","revision_evidence":"digest"}),
    )?;
    let step = |revision, id: &str, dependencies: serde_json::Value| {
        call(
            "step",
            json!({"revision":revision,"run_id":"r","artifact_id":"doc",
            "artifact_revision":"v1","revision_evidence":"digest","step_id":id,
            "summary":"Evidence collected","depends_on":dependencies}),
        )
    };
    assert!(step(1, "  ", json!([])).is_err());
    call(
        "step",
        json!({"revision":1,"run_id":"r","artifact_id":"doc",
        "artifact_revision":"v1","revision_evidence":"digest","step_id":"a","summary":"Legacy input"}),
    )?;
    step(2, "b", json!([]))?;
    assert!(step(3, "c", json!(["missing"])).is_err());
    assert!(step(3, "c", json!(["c"])).is_err());
    assert!(step(3, "c", json!(["a", "a"])).is_err());
    step(3, "c", json!(["a", "b"]))?;
    let mut snapshot = binding.read(&other, &project)?;
    assert_eq!(snapshot.revision, 4);
    assert_eq!(snapshot.runs[0].steps.len(), 3);
    assert_eq!(snapshot.runs[0].steps[2].depends_on, ["a", "b"]);
    assert!(snapshot.runs[0].steps[0].depends_on.is_empty());
    snapshot.runs[0].steps[0].depends_on.push("c".to_owned());
    assert!(snapshot.validate().is_err());
    let second_wb = other.load(&second)?;
    assert_eq!(
        second_wb
            .workflow_binding()
            .unwrap()
            .read(&manager, &second)?
            .revision,
        0
    );
    other.enable(&hash, false)?;
    assert!(binding.read(&manager, &project).is_err());
    Ok(())
}
