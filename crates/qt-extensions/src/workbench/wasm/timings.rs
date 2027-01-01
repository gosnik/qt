//! Test-only reuse of one known guest. Production calls keep their own engine.
use super::*;
use crate::workbench::{
    native,
    timings::{SAMPLES, Samples},
};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

#[test]
#[ignore = "run via sdk/measure-boundaries.sh with the local kinematics example"]
fn provider_timings() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tempfile::tempdir()?;
    let library = dir.path().join("arm.so");
    ensure!(
        Command::new("cc")
            .args(["-std=c11", "-fPIC", "-shared", "-I"])
            .arg(root.join("sdk/native"))
            .arg(root.join("examples/providers/native/planar_2link/planar_2link.c"))
            .args(["-lm", "-o"])
            .arg(&library)
            .status()?
            .success(),
        "fixture compilation failed"
    );
    let bytes = fs::read(library)?;
    let hash = Sha256::digest(&bytes).into();
    let target = native::host_target();
    let wasm = fs::read(std::env::var("QT_WASM_HEALTHY_COMPONENT")?)?;
    let cancelled = Arc::new(AtomicBool::default());
    let mut compile = Samples::default();
    let mut instantiate = Samples::default();
    let mut load = Samples::default();
    let mut native_calls = [Samples::default(), Samples::default()];
    let mut wasm_calls = [Samples::default(), Samples::default()];
    // Both parsers accept whitespace before the first number. The C example
    // caps requests at 4096 bytes and rejects trailing whitespace.
    let compact = r#"{"lengths":[2,3],"angles":[0,0]}"#;
    let padded = compact.replacen(
        '2',
        &format!("{:>width$}", 2, width = 4097 - compact.len()),
        1,
    );
    assert_eq!(padded.len(), 4096);
    for _ in 0..SAMPLES {
        let mut provider =
            load.time(|| native::NativeProvider::load(&bytes, hash, &target, b"{}", true))?;
        let (engine, component) = compile.time(|| -> Result<_> {
            let engine = Engine::new(&component_config())?;
            let component = Component::from_binary(&engine, &wasm)?;
            Ok((engine, component))
        })?;
        let _watchdog = EpochWatchdog::start(engine.clone(), cancelled.clone());
        let (mut store, world) = instantiate.time(|| -> Result<_> {
            let mut linker = Linker::<State>::new(&engine);
            WorkspaceProvider::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)?;
            let mut store = component_store(&engine, &cancelled, None)?;
            let world = WorkspaceProvider::instantiate(&mut store, &component, &linker)?;
            world
                .workspace_plugin_provider()
                .call_initialize(&mut store, b"{}")?
                .map_err(transport)?;
            Ok((store, world))
        })?;
        let api = world.workspace_plugin_provider();
        for (i, request) in [compact, compact, &padded].into_iter().enumerate() {
            let n = || provider.invoke(request.as_bytes(), &cancelled);
            let w = || {
                api.call_invoke(&mut store, request.as_bytes())?
                    .map_err(transport)
            };
            let (a, b) = if i == 0 {
                let (mut n, mut w) = (n, w);
                (n()?, w()?)
            } else {
                (native_calls[i - 1].time(n)?, wasm_calls[i - 1].time(w)?)
            };
            for reply in [a, b] {
                let point: serde_json::Value = serde_json::from_slice(&reply)?;
                assert_eq!(point["x"].as_f64(), Some(5.));
                assert_eq!(point["y"].as_f64(), Some(0.));
            }
        }
        api.call_shutdown(&mut store)?.map_err(transport)?;
    }
    load.report("Native verify/load/create");
    compile.report("Wasm engine/compile");
    instantiate.report("Wasm link/store/initialize");
    for (calls, name) in [(native_calls, "Native"), (wasm_calls, "Wasm")] {
        for (samples, size) in calls.into_iter().zip([compact.len(), padded.len()]) {
            samples.report(&format!("{name} {size} B"));
        }
    }
    Ok(())
}
