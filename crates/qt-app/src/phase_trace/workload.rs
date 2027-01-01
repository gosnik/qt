//! Feature-gated companion to sdk/measure-editor.py. Only the disposable
//! benchmark home supplies these signals. Never read the keyboard or editor.
use anyhow::{Context, Result, ensure};
use qt_runtime::{Runtime, qt_index::IndexManager, qt_llama::LlamaRuntime};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[path = "generation.rs"]
mod generation;

pub fn install(runtime: &Runtime) {
    if std::env::var_os("QT_EDITOR_PHASES").is_none()
        || std::env::var_os("QT_EDITOR_WORKLOAD").is_none()
    {
        return;
    }
    let root = runtime.agent_home().root().to_owned();
    let index = runtime.index().clone();
    let backend = runtime.llama().clone();
    let settings = runtime.engine().settings();
    eprintln!("qt-workload pid {}", std::process::id());
    let signals = root.clone();
    thread::spawn(move || {
        if let Err(err) = scan(&signals, &index) {
            eprintln!("qt-workload error {err:#}");
        }
    });
    thread::spawn(move || {
        let run = || -> Result<()> {
            wait(&root, "start-inference")?;
            let llama = backend.runtime(&settings);
            infer(&root, &llama)
        };
        if let Err(err) = run() {
            eprintln!("qt-workload error {err:#}");
        }
    });
}

fn wait(home: &Path, signal: &str) -> Result<()> {
    let signal = home.join(signal);
    let start = Instant::now();
    while !signal.try_exists()? {
        ensure!(
            start.elapsed().as_secs() < 90,
            "Load probe signal timed out"
        );
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn infer(home: &Path, runtime: &LlamaRuntime) -> Result<()> {
    let settings = runtime.settings();
    ensure!(
        settings.backend.gpu_layers == Some(0)
            && settings.context.threads == Some(4)
            && settings.context.batch_threads == Some(4)
            && settings.generation.temperature == Some(0.)
            && settings.generation.max_output_tokens == Some(128)
            && settings.models.len() == 1
            && settings.models[0].id == "smol"
            && settings.models[0].context_window == Some(2048),
        "Unexpected model configuration"
    );
    let start = Instant::now();
    let stop = home.join("stop-inference");
    for n in 0.. {
        if stop.try_exists()? {
            eprintln!("qt-workload stopped");
            return Ok(());
        }
        ensure!(start.elapsed().as_secs() < 90, "Inference probe timed out");
        let began = super::micros();
        generation::generate(runtime, n)?;
        eprintln!(
            "qt-workload generated {} {began} {}",
            n + 1,
            super::micros()
        );
    }
    Ok(())
}

fn scan(home: &Path, index: &IndexManager) -> Result<()> {
    wait(home, "start-index")?;
    let project = home
        .parent()
        .context("Missing fixture root")?
        .join("index-project");
    ensure!(project.is_dir(), "Missing index project");
    let service = index.start(&project)?;
    let mut active = false;
    let mut confirmed = false;
    let confirm = home.join("check-index");
    let start = Instant::now();
    let result = loop {
        let status = service.status();
        if !status.last_error.is_empty() {
            break Err(anyhow::anyhow!(status.last_error));
        }
        if status.generation > 0 {
            break Ok(status.files);
        }
        if status.scan_active && !active {
            active = true;
            eprintln!("qt-workload indexing");
        }
        if status.scan_active && !confirmed && confirm.exists() {
            confirmed = true;
            eprintln!("qt-workload overlapping");
        }
        if start.elapsed().as_secs() >= 120 {
            break Err(anyhow::anyhow!("Index probe timed out"));
        }
        thread::sleep(Duration::from_millis(50));
    };
    service.stop();
    eprintln!("qt-workload indexed {}", result?);
    Ok(())
}
