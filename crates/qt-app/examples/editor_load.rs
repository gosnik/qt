//! Isolated CPU/index load for editor latency measurements.
#[path = "../src/phase_trace/generation.rs"]
mod generation;
use qt_runtime::{
    qt_index::{BackgroundService, ServiceOptions},
    qt_llama::{self, LlamaRuntime, LlamaSettings, settings::ModelSettings},
};
use std::{
    error::Error,
    io::{self, Write},
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

fn report(message: &str) -> io::Result<()> {
    println!("{message}");
    io::stdout().flush()
}

fn index(project: &Path, home: &Path) -> Result<(), Box<dyn Error>> {
    if !project.is_dir() || !home.is_dir() {
        return Err("Project and disposable agent home must already exist".into());
    }
    let service = BackgroundService::new(ServiceOptions::in_agent_home(
        project.canonicalize()?,
        &home.canonicalize()?,
    ));
    service.start()?;
    let result = (|| -> Result<(), Box<dyn Error>> {
        report("ready")?;
        let start = Instant::now();
        loop {
            let status = service.status();
            if !status.last_error.is_empty() {
                return Err(status.last_error.into());
            }
            if status.generation > 0 {
                report(&format!("indexed {}", status.files))?;
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(120) {
                return Err("Index generation timed out".into());
            }
            sleep(Duration::from_millis(50));
        }
    })();
    service.stop();
    result
}

fn infer(model: &Path) -> Result<(), Box<dyn Error>> {
    if !qt_llama::native_available() {
        return Err("Native llama backend unavailable".into());
    }
    let mut settings = LlamaSettings {
        models: vec![ModelSettings {
            id: "smol".into(),
            name: "smol".into(),
            path: model.canonicalize()?.to_string_lossy().into_owned(),
            context_window: Some(2048),
            ..Default::default()
        }],
        models_configured: true,
        ..Default::default()
    };
    settings.backend.gpu_layers = Some(0);
    settings.context.threads = Some(4);
    settings.context.batch_threads = Some(4);
    settings.generation.temperature = Some(0.);
    settings.generation.max_output_tokens = Some(128);
    let runtime = LlamaRuntime::new(settings);
    let start = Instant::now();
    let mut count = 0usize;
    while start.elapsed() < Duration::from_secs(90) {
        generation::generate(&runtime, count)?;
        count += 1;
        report(&format!("generated {count}"))?;
    }
    Ok(())
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [mode, project, home] if mode == "index" => index(Path::new(project), Path::new(home)),
        [mode, model] if mode == "infer" => infer(Path::new(model)),
        _ => Err("Usage: editor_load index <project> <disposable-home> | infer <gguf>".into()),
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
