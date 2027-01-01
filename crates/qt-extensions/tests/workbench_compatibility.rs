//! Exercise the public host surface against the original script-only SDK.
//! Keep the frozen inputs independent of evolving templates and package APIs.
use anyhow::Result;
use qt_core::AgentHome;
use qt_extensions::workbench::{Manager, digest, pack::pack, script::Source};
use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn script_only_v1_project_survives_reload_and_rejects_future_sdk() -> Result<()> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("existing");
    fs::create_dir(&project)?;
    let home = AgentHome::new(root.path().join("home"));
    let manager = Manager::new(&home);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/fixtures/v1.0-development");
    let bytes = pack(&fixture)?;
    let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&hash, true)?;
    let grants = BTreeSet::from(["graph.calls.read".to_owned(), "layout.compose".to_owned()]);
    let activated = manager.activate(&project, &hash, grants.clone())?;
    let next = root.path().join("future");
    fs::create_dir(&next)?;
    fs::copy(fixture.join("init.rhai"), next.join("init.rhai"))?;
    let manifest = fs::read_to_string(fixture.join("plugin.toml"))?;
    fs::write(
        next.join("plugin.toml"),
        manifest.replace(">=1.0.0, <2.0.0", ">=2.0.0"),
    )?;
    let bytes = pack(&next)?;
    let future = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&future, true)?;
    let error = manager.activate(&project, &future, grants).unwrap_err();
    assert!(error.to_string().contains("incompatible SDK"));
    let loaded = Manager::new(&home).load(&project)?;
    assert_eq!(loaded.generation, activated.generation);
    assert_eq!(loaded.pins, activated.pins);
    let views = loaded.registration.views;
    let layouts = loaded.registration.layouts;
    assert_eq!(views.len(), 1);
    assert_eq!(layouts.len(), 1);
    assert_eq!(views[0].source, Source::Calls);
    assert_eq!(views[0].id, "example.development.workbench.calls");
    assert_eq!(layouts[0].graph, views[0].id);
    assert_eq!(
        layouts[0].panels,
        ["Explorer", "Editor", "Assistant", "Threads"]
    );
    assert_eq!(fs::read_dir(project)?.count(), 0);
    Ok(())
}
