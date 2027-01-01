//! Exercise the packaged worker entry point on every desktop CI platform.
//! Direct Manager tests intentionally run in-process and cannot detect a
//! missing allocator, OS job setup failure or broken pipe framing.
use serde_json::{Value, json};
use std::{path::Path, process::Command};

fn workbench(root: &Path) -> impl Fn(&[&str], bool) -> (String, String) + '_ {
    let project = root.join("existing project");
    std::fs::create_dir(&project).unwrap();
    move |args: &[&str], success: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_qt-cli"))
            .current_dir(&project)
            .env("QT_CODING_AGENT_DIR", root.join("home"))
            .env_remove("QT_SAFE_MODE")
            .env_remove("QT_WASM_TIMEOUT_MS")
            .env_remove("QT_SCRIPT_TIMEOUT_MS")
            .env("QT_SCRIPT_TIMINGS", "1")
            .arg("workbench")
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.success(), success, "{args:?}: {stderr}");
        (String::from_utf8(output.stdout).unwrap(), stderr)
    }
}

#[test]
fn installed_command_reuses_worker_and_preserves_state_after_denial() {
    let temp = tempfile::tempdir().unwrap();
    let invoke = workbench(temp.path());
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/bookmarks");
    let file = temp.path().join("package.wspkg");
    let file = file.to_str().unwrap();
    let (digest, _) = invoke(&["pack", source.to_str().unwrap(), file], true);
    let hash = digest.trim();
    invoke(&["install", file, hash], true);
    invoke(&["enable", hash], true);
    invoke(&["activate", hash, "plugin.storage"], true);
    let bookmark = json!({"name":"One","target":"chapter.md"});
    let save = json!({"revision":0,"bookmark":bookmark}).to_string();
    let args = ["invoke", "example.bookmarks.save", &save];
    let (_, timings) = invoke(&args, true);
    assert!(
        timings.contains("qt-script AST miss") && timings.contains("qt-script AST hit"),
        "{timings}"
    );
    let (_, error) = invoke(&args, false);
    assert!(error.contains("stale storage revision"), "{error}");
    let (reply, _) = invoke(&["invoke", "example.bookmarks.list", "{}"], true);
    assert_eq!(
        serde_json::from_str::<Value>(&reply).unwrap(),
        json!({"revision":1,"result":{"bookmarks":[bookmark]}})
    );
}

#[test]
#[ignore = "requires trap.wasm and healthy.wasm in QT_WORKER_FIXTURES"]
fn installed_component_recovers_after_trap() {
    let fixtures = std::path::PathBuf::from(std::env::var_os("QT_WORKER_FIXTURES").unwrap());
    assert!(fixtures.is_absolute());
    let temp = tempfile::tempdir().unwrap();
    let invoke = workbench(temp.path());
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/providers/kinematics");
    let package = temp.path().join("arm package");
    std::fs::create_dir_all(package.join("schemas")).unwrap();
    std::fs::create_dir(package.join("providers")).unwrap();
    for name in [
        "plugin.toml",
        "init.rhai",
        "schemas/request.json",
        "schemas/result.json",
    ] {
        std::fs::copy(source.join(name), package.join(name)).unwrap();
    }
    // The manifest also declares a Linux alternative. Never grant native trust.
    std::fs::write(package.join("providers/arm.so"), []).unwrap();
    let component = package.join("providers/arm.wasm");
    let install = |name: &str| {
        let guest = fixtures.join(format!("{name}.wasm"));
        invoke(
            &[
                "componentize",
                guest.to_str().unwrap(),
                component.to_str().unwrap(),
            ],
            true,
        );
        let file = temp.path().join(format!("{name}.wspkg"));
        let file = file.to_str().unwrap();
        let (digest, _) = invoke(&["pack", package.to_str().unwrap(), file], true);
        let hash = digest.trim();
        invoke(&["install", file, hash], true);
        invoke(&["enable", hash], true);
        invoke(&["select", hash, "wasm", "compute.kinematics"], true);
    };
    let args = [
        "invoke",
        "example.kinematics.forward",
        r#"{"lengths":[2,3],"angles":[0,0]}"#,
    ];
    install("trap");
    let (_, error) = invoke(&args, false);
    assert!(error.contains("component sandbox failure"), "{error}");
    std::fs::remove_file(&component).unwrap();
    install("healthy");
    let (reply, _) = invoke(&args, true);
    assert_eq!(
        serde_json::from_str::<Value>(&reply).unwrap(),
        json!({"x":5.0,"y":0.0})
    );
    let (journal, _) = invoke(&["jobs"], true);
    let jobs = serde_json::from_str::<Vec<Value>>(&journal).unwrap();
    assert_eq!(jobs.len(), 2, "{journal}");
    assert_eq!(jobs[0]["outcome"], "failed");
    assert_eq!(jobs[1]["outcome"], "succeeded");
    for key in ["provider_digest", "request_id"] {
        assert!(jobs.iter().all(|job| job[key].is_string()), "{journal}");
        assert_ne!(jobs[0][key], jobs[1][key]);
    }
}
