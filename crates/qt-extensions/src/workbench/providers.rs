//! One deliberately narrow pure compute contract. No package can add arbitrary
//! executable operations by changing a schema or supplying an alternate name.
use super::journal::{Outcome, Record};
use super::{Manager, Package, Pin, Selection, component_worker, digest, native, read, script};
use anyhow::{Context, Result, anyhow, ensure};
use qt_core::capabilities::{
    CapabilityKind, CapabilityRegistry, CapabilitySpec, DispatchRequest, Grant, Grants,
    HostBinding, HostInvocation, ReturnEnvelope, SchemaBounds,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const COMMAND: &str = "example.kinematics.forward";
const CAPABILITY: &str = "example.kinematics.forward@1";
const PERMISSION: &str = "compute.kinematics";
const INPUT_SCHEMA: &str =
    include_str!("../../../../examples/providers/kinematics/schemas/request.json");
const OUTPUT_SCHEMA: &str =
    include_str!("../../../../examples/providers/kinematics/schemas/result.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Wasm,
    TrustedNative,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub backend: Choice,
    pub target: String,
    pub file: String,
    pub sha256: String,
    pub interface: String,
}

pub(super) fn bind(package: &Package, backend: Choice) -> Result<Binding> {
    let manifest = package.manifest();
    ensure!(
        manifest.plugin.id == "example.kinematics"
            && manifest.exports.commands == [COMMAND]
            && manifest.providers.len() == 1
            && manifest.capabilities.len() == 1,
        "unsupported provider contract"
    );
    let provider = &manifest.providers[0];
    let capability = &manifest.capabilities[0];
    ensure!(
        provider.interface == "example.kinematics@1"
            && capability.id == CAPABILITY
            && capability.mode == "query"
            && capability.idempotency == "pure"
            && !capability.ai_exposable
            && capability.required_permissions == [PERMISSION],
        "unrecognized compute capability"
    );
    for (name, expected) in [
        (&capability.input_schema, INPUT_SCHEMA),
        (&capability.output_schema, OUTPUT_SCHEMA),
    ] {
        let schema = package.read(name)?;
        ensure!(
            schema.len() <= 16 * 1024
                && serde_json::from_slice::<Value>(&schema)?
                    == serde_json::from_str::<Value>(expected)?,
            "unsupported schema {name}"
        );
    }
    let (target, file) = match backend {
        Choice::Wasm => (
            "wasm-component".to_owned(),
            provider.wasm.as_ref().context("no Wasm implementation")?,
        ),
        Choice::TrustedNative => {
            let target = native::host_target();
            let path = provider
                .native
                .get(&target)
                .context("no native implementation for this platform")?;
            (target, path)
        }
    };
    let bytes = package.read(file)?;
    ensure!(!bytes.is_empty(), "empty provider");
    if backend == Choice::Wasm {
        ensure!(
            bytes.starts_with(b"\0asm\x0d\0\x01\0"),
            "expected a WebAssembly component"
        );
    }
    Ok(Binding {
        backend,
        target,
        file: file.clone(),
        sha256: digest(&bytes),
        interface: provider.interface.clone(),
    })
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Arm {
    lengths: [f64; 2],
    angles: [f64; 2],
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Position {
    x: f64,
    y: f64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    capability: String,
    arguments: Arm,
}

impl Manager {
    /// Called synchronously on the command worker. A fresh process owns the
    /// native library for its whole lifetime. There is no backend fallback.
    pub fn invoke(
        &self,
        project: &Path,
        command: &str,
        input: &str,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Value> {
        ensure!(
            !command.is_empty() && command.len() <= 256 && input.len() <= 64 * 1024,
            "invalid command or input size"
        );
        ensure!(!cancelled.load(Ordering::Relaxed), "cancelled");
        let path = self.selection(project)?;
        let active = self.load(project)?;
        if command != COMMAND {
            return self.invoke_script(project, &path, &active, command, input, &cancelled);
        }
        let pin = active
            .pins
            .iter()
            .find(|p| p.id == "example.kinematics")
            .context("command inactive in this project")?;
        let binding = pin.provider.as_ref().context("backend not selected")?;
        let package = self.open(&pin.digest)?;
        let entry = package
            .manifest()
            .plugin
            .entry
            .as_deref()
            .context("missing command entry")?;
        let (source, modules) = super::verified_scripts(&package, entry)?;
        let input: Arm = serde_json::from_str(input)?;
        let request = script::command(
            &source,
            &modules,
            &super::script_lock(&path, active.generation, &active.pins, &pin.id)?,
            &pin.grants,
            &serde_json::to_value(input)?,
            &cancelled,
        )?;
        let intent: Intent = serde_json::from_value(request)?;
        ensure!(
            intent.capability == CAPABILITY
                && intent
                    .arguments
                    .lengths
                    .iter()
                    .all(|v| *v > 0. && v.is_finite())
                && intent.arguments.angles.iter().all(|v| v.is_finite()),
            "invalid kinematics request"
        );
        let bytes = package.read(&binding.file)?;
        ensure!(digest(&bytes) == binding.sha256, "provider digest mismatch");
        let context = || self.invocation(project, &path, pin, active.generation);
        let host = context()?;
        let mut registry = CapabilityRegistry::default();
        let execute = Grants::from([Grant::Execute]);
        registry.register(
            CapabilitySpec {
                id: CAPABILITY.into(),
                major_version: 1,
                kind: CapabilityKind::Query,
                required_grants: execute.clone(),
                bounds: SchemaBounds::default(),
            },
            HostBinding::trusted(
                &host.project_id,
                &pin.id,
                &binding.sha256,
                active.generation,
                execute.clone(),
                execute.clone(),
                execute.clone(),
            ),
        )?;
        let request = DispatchRequest {
            request_id: format!("compute-{:032x}", rand::random::<u128>()),
            correlation_id: pin.digest.clone(),
            capability: CAPABILITY.into(),
            major_version: 1,
            expected_revision: host.current_revision.clone(),
            requested_grants: execute,
            arguments: serde_json::to_value(&intent.arguments)?,
        };
        let permit = registry.dispatch(&request, &host)?;
        let payload = serde_json::to_vec(&intent.arguments)?;
        // Revalidate under shared leases before entering any provider code.
        // The OS releases both on exit, including an abrupt native failure.
        super::decode(&pin.digest)?;
        let _package = self.lease(&pin.digest, true)?;
        let _project = self.project_lease(&path, true)?;
        context()?;
        let mut journal = self.journal(&path)?;
        journal.begin(Record {
            request_id: request.request_id.clone(),
            generation: active.generation,
            package_digest: pin.digest.clone(),
            provider_digest: binding.sha256.clone(),
            backend: binding.backend,
            input_digest: digest(&payload),
            outcome: Outcome::Running,
        })?;
        let result = (|| -> Result<Value> {
            context()?;
            ensure!(!cancelled.load(Ordering::Acquire), "cancelled");
            let response = match binding.backend {
                Choice::Wasm => {
                    ensure!(self.component_worker, "component worker unavailable");
                    component_worker::invoke(&bytes, &payload, &cancelled)?
                }
                Choice::TrustedNative => {
                    let mut provider = native::NativeProvider::load(
                        &bytes,
                        super::decode(&binding.sha256)?,
                        &binding.target,
                        b"{}",
                        true,
                    )?;
                    provider.invoke(&payload, &cancelled)?
                }
            };
            ensure!(response.len() <= 64 * 1024, "oversized provider result");
            let position: Position = serde_json::from_slice(&response)?;
            ensure!(
                position.x.is_finite() && position.y.is_finite(),
                "invalid provider result"
            );
            let reply = ReturnEnvelope {
                request_id: request.request_id,
                correlation_id: request.correlation_id,
                result: serde_json::to_value(position)?,
            };
            let current = context()?;
            if cancelled.load(Ordering::Relaxed) {
                registry.cancel(permit.request_id());
            }
            registry.validate_return(&permit, &reply, &current)?;
            registry.finish(&permit, &current)?;
            Ok(reply.result)
        })();
        journal.finish(if result.is_ok() {
            Outcome::Succeeded
        } else if cancelled.load(Ordering::Acquire) {
            Outcome::Cancelled
        } else {
            Outcome::Failed
        })?;
        result
    }

    fn invocation(
        &self,
        project: &Path,
        path: &Path,
        pin: &Pin,
        generation: u64,
    ) -> Result<HostInvocation> {
        ensure!(
            self.selection(project)? == path && self.enabled()?.contains(&pin.digest),
            "project or enablement changed"
        );
        let state: Selection = read(path)?;
        ensure!(
            state.generation == generation
                && state.active.get(&pin.id) == Some(pin)
                && pin.grants.contains(PERMISSION),
            "stale or ungranted provider"
        );
        Ok(HostInvocation {
            project_id: path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| anyhow!("missing project identity"))?
                .to_owned(),
            owner_id: pin.id.clone(),
            generation,
            current_revision: pin.digest.clone(),
            invocation_grants: Grants::from([Grant::Execute]),
            proposal_owner_id: None,
        })
    }
}
