//! Explicit host actions. Legacy extension commands never discover or enable these packages.
use anyhow::{Result, bail};
use qt_core::AgentHome;
use qt_extensions::workbench::{Manager, archive::Package, digest, pack::pack, read_archive};
use std::{fs::OpenOptions, io::Write, path::Path};

const HELP: &str = "qt-cli workbench <command>
  componentize MODULE.wasm COMPONENT.wasm
  pack DIR FILE.wspkg
  inspect FILE.wspkg
  install FILE.wspkg TRUSTED_SHA256
  list
  enable SHA256
  disable SHA256
  review SHA256                 (inspect verified sources and grants)
  select SHA256 wasm|--trust-native SCOPE ... [--reviewed KEY]
  invoke COMMAND JSON
  jobs                        (inspect project provider history)
  acknowledge REQUEST_ID      (release an inspected quarantine)
  activate SHA256 [SCOPE ...] [--reviewed KEY]
  revoke PLUGIN_ID             (current project)
  rollback                     (current project)
  status                       (current project)";

pub fn run(home: &AgentHome, project: &Path, args: &[String]) -> Result<()> {
    let manager = Manager::new(home).with_component_worker();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["componentize", module, file] => {
            let data = read_archive(Path::new(module))?;
            let bytes = wit_component::ComponentEncoder::default()
                .module(&data)?
                .validate(true)
                .encode()?;
            let mut out = OpenOptions::new().write(true).create_new(true).open(file)?;
            out.write_all(&bytes)?;
            out.sync_all()?;
            println!("{}", digest(&bytes));
        }
        ["pack", dir, file] => {
            let data = pack(Path::new(dir))?;
            Package::inspect(&data)?;
            let mut out = OpenOptions::new().write(true).create_new(true).open(file)?;
            out.write_all(&data)?;
            out.sync_all()?;
            println!("{}", digest(&data));
        }
        ["inspect", file] => {
            let bytes = read_archive(Path::new(file))?;
            let manifest = Package::inspect(&bytes)?;
            println!("Untrusted archive  {}\n{manifest:#?}", digest(&bytes));
        }
        ["install", file, hash] => println!(
            "Installed  {}",
            manager.install_pinned(&read_archive(Path::new(file))?, hash)?
        ),
        ["enable", hash] => manager.enable(hash, true)?,
        ["disable", hash] => manager.enable(hash, false)?,
        ["review", hash] => println!(
            "{}",
            serde_json::to_string_pretty(&manager.review_candidate(project, hash)?)?
        ),
        ["select", hash, choice, grants @ ..] => {
            use qt_extensions::workbench::providers::Choice;
            let backend = match *choice {
                "wasm" => Choice::Wasm,
                "--trust-native" => Choice::TrustedNative,
                _ => bail!("select wasm or explicitly pass --trust-native"),
            };
            let (grants, reviewed) = review_option(grants);
            let active = manager.activate_reviewed(
                project,
                hash,
                grants.iter().map(|g| g.to_string()).collect(),
                Some(backend),
                reviewed,
            )?;
            println!("Activated project generation {}", active.generation);
        }
        ["invoke", command, input] => {
            let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            println!("{}", manager.invoke(project, command, input, cancelled)?);
        }
        ["activate", hash, grants @ ..] => {
            let (grants, reviewed) = review_option(grants);
            let active = manager.activate_reviewed(
                project,
                hash,
                grants.iter().map(|g| g.to_string()).collect(),
                None,
                reviewed,
            )?;
            println!("Activated project generation {}", active.generation);
        }
        ["revoke", id] => manager.revoke(project, id)?,
        ["rollback"] => println!(
            "Restored project generation {}",
            manager.rollback(project)?.generation
        ),
        ["jobs"] => println!(
            "{}",
            serde_json::to_string_pretty(&manager.provider_history(project)?)?
        ),
        ["acknowledge", id] => manager.acknowledge_interruption(project, id)?,
        ["status"] => println!("{:#?}", manager.load(project)?),
        ["list"] => {
            for (hash, enabled) in manager.list()? {
                let state = if enabled { "enabled" } else { "disabled" };
                let package = manager.open(&hash);
                match package {
                    Ok(package) => println!(
                        "{hash}  {state}  {} {}",
                        package.manifest().plugin.id,
                        package.manifest().plugin.version
                    ),
                    Err(e) => println!("{hash}  unavailable  {e:#}"),
                }
            }
        }
        [] | ["help" | "--help"] => println!("{HELP}"),
        _ => bail!("{HELP}"),
    }
    Ok(())
}

fn review_option<'a>(args: &'a [&'a str]) -> (&'a [&'a str], Option<&'a str>) {
    match args {
        [grants @ .., "--reviewed", key] => (grants, Some(*key)),
        _ => (args, None),
    }
}
