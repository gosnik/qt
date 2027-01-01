//! Project-owned script snapshots. Only the selection is a commit point.
//! Three slots allow one live value, one rollback value and one staged write.
use super::*;
use qt_core::capabilities::{
    CapabilityKind, CapabilityRegistry, CapabilitySpec, DispatchRequest, Grant, Grants,
    HostBinding, HostInvocation, ReturnEnvelope, SchemaBounds,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const GRANT: &str = "plugin.storage";
const QUOTA: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Head {
    pub(super) schema: u32,
    pub(super) revision: u64,
    slot: u8,
    hash: String,
}

fn next(revision: u64) -> Result<u64> {
    ensure!(revision < i64::MAX as u64, "storage revision exhausted");
    Ok(revision + 1)
}

fn check_value(value: &Value, depth: usize) -> Result<()> {
    ensure!(depth <= 16, "storage value too deep");
    match value {
        Value::Object(map) => {
            ensure!(map.len() <= 128, "too many storage fields");
            for (key, value) in map {
                ensure!(key.len() <= 256, "storage key too long");
                check_value(value, depth + 1)?;
            }
        }
        Value::Array(items) => {
            ensure!(items.len() <= 512, "storage array too large");
            for value in items {
                check_value(value, depth + 1)?;
            }
        }
        Value::String(s) => ensure!(s.len() <= 8192, "storage string too long"),
        Value::Number(n) => ensure!(n.is_i64() || n.is_f64(), "integer outside SDK range"),
        _ => {}
    }
    Ok(())
}

fn field_count(value: &Value) -> usize {
    match value {
        Value::Array(a) => a.len() + a.iter().map(field_count).sum::<usize>(),
        Value::Object(m) => m.len() + m.values().map(field_count).sum::<usize>(),
        _ => 0,
    }
}

fn checksum(value: &Value) -> Result<String> {
    ensure!(value.is_object(), "storage state must be an object");
    check_value(value, 0)?;
    // Leave room for the host envelope when the value is read back. A
    // migration does not travel through dispatch and needs the same bound.
    ensure!(field_count(value) <= 1000, "too many storage entries");
    let bytes = serde_json::to_vec_pretty(value)?;
    ensure!(bytes.len() < QUOTA, "plugin storage quota exceeded");
    Ok(digest(&bytes))
}

impl Manager {
    fn slot(&self, path: &Path, id: &str, slot: u8) -> Result<PathBuf> {
        ensure!(slot < 3, "invalid storage slot");
        Ok(self
            .root
            .join("data")
            .join(path.file_stem().context("missing project identity")?)
            .join(format!("{}-{slot}.json", digest(id.as_bytes()))))
    }

    pub(super) fn snapshot(&self, path: &Path, id: &str, head: &Head) -> Result<Value> {
        let value: Value = read(&self.slot(path, id, head.slot)?)?;
        ensure!(
            checksum(&value)? == head.hash,
            "damaged storage snapshot for {id}"
        );
        Ok(value)
    }

    // Execute migrations without holding registry.lock. update() rechecks the
    // entire read set under the project lease before publishing any staged slots.
    pub(super) fn prepare_data(
        &self,
        path: &Path,
        state: &mut Selection,
        rollback: bool,
    ) -> Result<Vec<(PathBuf, Value)>> {
        let previous = std::mem::take(&mut state.undo);
        let mut writes = Vec::new();
        for (id, pin) in &state.active {
            if !pin.grants.contains(GRANT) {
                continue;
            }
            let package = self.open(&pin.digest)?;
            let plugin = &package.manifest().plugin;
            let schema = plugin.state_schema.context("missing state schema")?;
            let (slot, revision, value) = if let Some(current) = state.data.get(id) {
                if current.schema == schema {
                    self.snapshot(path, id, current)?;
                    continue;
                }
                state.undo.insert(id.clone(), current.clone());
                let revision = next(current.revision)?;
                if rollback {
                    let saved = previous
                        .get(id)
                        .filter(|s| s.schema == schema)
                        .context("missing rollback snapshot")?;
                    self.snapshot(path, id, saved)?;
                    state.data.insert(
                        id.clone(),
                        Head {
                            revision,
                            ..saved.clone()
                        },
                    );
                    continue;
                }
                ensure!(
                    schema > current.schema,
                    "schema downgrade requires rollback"
                );
                let old = self.snapshot(path, id, current)?;
                let (source, modules) = verified_scripts(
                    &package,
                    plugin.entry.as_deref().context("missing migration entry")?,
                )?;
                let value = script::call(
                    &source,
                    &modules,
                    &super::script_lock(
                        path,
                        state.generation,
                        &state.active.values().cloned().collect::<Vec<_>>(),
                        id,
                    )?,
                    &pin.grants,
                    "migrate_state",
                    &json!({"from":current.schema,"to":schema,"state":old}),
                    &AtomicBool::default(),
                )?;
                let slot = (0..3)
                    .find(|s| *s != current.slot && previous.get(id).is_none_or(|p| p.slot != *s))
                    .context("no free migration slot")?;
                (slot, revision, value)
            } else {
                ensure!(
                    state.data.len() < 32,
                    "project storage namespace quota exceeded"
                );
                (0, 0, json!({}))
            };
            state.data.insert(
                id.clone(),
                Head {
                    schema,
                    revision,
                    slot,
                    hash: checksum(&value)?,
                },
            );
            writes.push((self.slot(path, id, slot)?, value));
        }
        Ok(writes)
    }

    pub(super) fn invoke_script(
        &self,
        project: &Path,
        path: &Path,
        active: &Workbench,
        command: &str,
        input: &str,
        cancelled: &AtomicBool,
    ) -> Result<Value> {
        let mut owner = None;
        for pin in &active.pins {
            if pin.grants.contains(GRANT) {
                let package = self.open(&pin.digest)?;
                if package
                    .manifest()
                    .exports
                    .commands
                    .iter()
                    .any(|c| c == command)
                {
                    ensure!(owner.is_none(), "ambiguous command");
                    owner = Some((pin, package));
                }
            }
        }
        let (pin, package) = owner.context("command inactive in this project")?;
        let plugin = &package.manifest().plugin;
        let (source, modules) = verified_scripts(
            &package,
            plugin.entry.as_deref().context("missing script entry")?,
        )?;
        let _package = self.lease(&pin.digest, true)?;
        let _project = self.project_lease(path, false)?;
        let mut state: Selection = read(path)?;
        let head = state
            .data
            .get(&pin.id)
            .context("missing plugin data")?
            .clone();
        let grants = Grants::from([Grant::Read, Grant::Apply]);
        let context = || -> Result<HostInvocation> {
            ensure!(
                self.selection(project)? == path && self.enabled()?.contains(&pin.digest),
                "project or enablement changed"
            );
            let selected: Selection = read(path)?;
            ensure!(
                selected.generation == active.generation
                    && selected.active.get(&pin.id) == Some(pin)
                    && selected.data.get(&pin.id) == Some(&head)
                    && Some(head.schema) == plugin.state_schema,
                "stale storage invocation"
            );
            ensure!(!cancelled.load(Ordering::Acquire), "cancelled");
            Ok(HostInvocation {
                project_id: path
                    .file_stem()
                    .context("missing project identity")?
                    .to_string_lossy()
                    .into_owned(),
                owner_id: pin.id.clone(),
                generation: active.generation,
                current_revision: head.revision.to_string(),
                invocation_grants: grants.clone(),
                proposal_owner_id: None,
            })
        };
        let host = context()?;
        let mut registry = CapabilityRegistry::default();
        registry.register(
            CapabilitySpec {
                id: "plugin.storage@1".into(),
                major_version: 1,
                kind: CapabilityKind::Command,
                required_grants: grants.clone(),
                bounds: SchemaBounds::default(),
            },
            HostBinding::trusted(
                &host.project_id,
                &pin.id,
                &pin.digest,
                active.generation,
                grants.clone(),
                grants.clone(),
                grants.clone(),
            ),
        )?;
        let input: Value = serde_json::from_str(input)?;
        check_value(&input, 0)?;
        let request = DispatchRequest {
            request_id: format!("storage-{:032x}", rand::random::<u128>()),
            correlation_id: pin.digest.clone(),
            capability: "plugin.storage@1".into(),
            major_version: 1,
            expected_revision: host.current_revision.clone(),
            requested_grants: grants.clone(),
            arguments: json!({"command":command,"input":input,"revision":head.revision,
                "assets":package.assets()?, "state":self.snapshot(path, &pin.id, &head)?}),
        };
        let permit = registry.dispatch(&request, &host)?;
        let result = script::command(
            &source,
            &modules,
            &super::script_lock(path, active.generation, &active.pins, &pin.id)?,
            &pin.grants,
            &request.arguments,
            cancelled,
        )?;
        let reply = ReturnEnvelope {
            request_id: request.request_id,
            correlation_id: request.correlation_id,
            result,
        };
        registry.validate_return(&permit, &reply, &context()?)?;
        let output = reply
            .result
            .as_object()
            .context("command must return an object")?;
        let result = output.get("result").context("missing command result")?;
        let revision = if let Some(value) = output.get("state") {
            ensure!(
                output.len() == 3
                    && output.get("expected_revision").and_then(Value::as_u64)
                        == Some(head.revision),
                "missing or stale storage revision"
            );
            let slot = (0..3)
                .find(|s| *s != head.slot && state.undo.get(&pin.id).is_none_or(|p| p.slot != *s))
                .context("no free storage slot")?;
            let revision = next(head.revision)?;
            let updated = Head {
                slot,
                revision,
                hash: checksum(value)?,
                ..head.clone()
            };
            write(&self.slot(path, &pin.id, slot)?, value)?;
            registry.commit(&permit, &context()?)?;
            state.data.insert(pin.id.clone(), updated);
            write(path, &state)?;
            revision
        } else {
            ensure!(output.len() == 1, "unexpected command response fields");
            registry.finish(&permit, &context()?)?;
            head.revision
        };
        Ok(json!({"revision": revision, "result":result}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn install(manager: &Manager, dir: &Path, schema: u32, migration: &str) -> String {
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/bookmarks");
        fs::create_dir_all(dir).unwrap();
        let manifest = fs::read_to_string(source.join("plugin.toml"))
            .unwrap()
            .replace("state_schema = 1", &format!("state_schema = {schema}"));
        fs::write(dir.join("plugin.toml"), manifest).unwrap();
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::copy(source.join("assets/note.md"), dir.join("assets/note.md")).unwrap();
        let entry = fs::read_to_string(source.join("init.rhai")).unwrap();
        fs::write(dir.join("init.rhai"), format!("{entry}\n{migration}")).unwrap();
        let bytes = pack::pack(dir).unwrap();
        let hash = manager.install_pinned(&bytes, &digest(&bytes)).unwrap();
        manager.enable(&hash, true).unwrap();
        hash
    }

    #[test]
    fn upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands() {
        let root = tempfile::tempdir().unwrap();
        let manager = Manager::new(&AgentHome::new(root.path().join("agent")));
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let dir = root.path().join("source");
        let first = install(&manager, &dir, 1, "");
        let activate =
            |hash: &str| manager.activate(&project, hash, BTreeSet::from([GRANT.into()]));
        let original = activate(&first).unwrap();
        let call = |verb: &str, input: Value| {
            manager.invoke(
                &project,
                &format!("example.bookmarks.{verb}"),
                &input.to_string(),
                Arc::default(),
            )
        };
        let list = || call("list", json!({})).unwrap();
        let save = |revision: u64, bookmark: Value| {
            call("save", json!({"revision":revision,"bookmark":bookmark}))
        };
        let before = save(0, json!("first")).unwrap();
        // Simulate a process dying after staging a complete spare slot but
        // before the atomic selection rename. A new manager must ignore it.
        let path = manager.selection(&project).unwrap();
        let torn = manager.slot(&path, "example.bookmarks", 2).unwrap();
        write(&torn, &json!({"bookmarks":["never committed"]})).unwrap();
        let restarted = Manager::new(&AgentHome::new(root.path().join("agent")));
        assert_eq!(
            restarted
                .invoke(&project, "example.bookmarks.list", "{}", Arc::default())
                .unwrap(),
            before
        );
        assert!(save(0, json!("stale")).is_err());
        let huge = vec!["s".repeat(8000); 5];
        assert!(save(1, json!(huge)).is_err());
        for migration in [
            "fn migrate_state(ctx) { throw \"broken\"; }",
            "fn migrate_state(ctx) { [ctx.state] }",
            "fn migrate_state(ctx) { let text = \"x\"; for n in 0..12 {text += text;} #{data:[text,text,text,text,text,text,text,text]} }",
        ] {
            let broken = install(&manager, &dir, 2, migration);
            assert!(activate(&broken).is_err());
            assert_eq!(
                manager.load(&project).unwrap().generation,
                original.generation
            );
            assert_eq!(list(), before);
        }
        let second = install(
            &manager,
            &dir,
            2,
            r#"fn migrate_state(ctx) {
                if ctx.from != 1 || ctx.to != 2 { throw "wrong schema"; }
                let saved = ctx.state.bookmarks;
                saved.push("migrated");
                #{bookmarks:saved}
            }"#,
        );
        activate(&second).unwrap();
        let path = manager.selection(&project).unwrap();
        assert!(
            manager
                .invoke_script(
                    &project,
                    &path,
                    &original,
                    "example.bookmarks.list",
                    "{}",
                    &AtomicBool::default()
                )
                .is_err()
        );
        assert_eq!(
            list(),
            json!({"revision":2,"result":{"bookmarks":["first","migrated"]}})
        );
        for i in 2..6 {
            save(i, json!(i)).unwrap();
        }
        let upgraded = list();
        manager.rollback(&project).unwrap();
        assert_eq!(
            list(),
            json!({"revision":7,"result":{"bookmarks":["first"]}})
        );
        assert!(save(1, json!("replay")).is_err());
        manager.rollback(&project).unwrap();
        assert_eq!(list()["result"], upgraded["result"]);
        assert_eq!(list()["revision"], 8);
        // A data file damaged independently of its selection must not be
        // treated as empty or be replaced on the next write.
        let selection: Selection = read(&path).unwrap();
        let slot = manager
            .slot(
                &path,
                "example.bookmarks",
                selection.data["example.bookmarks"].slot,
            )
            .unwrap();
        fs::write(&slot, "{}").unwrap();
        assert!(save(8, json!("lost")).is_err());
        assert_eq!(fs::read_to_string(slot).unwrap(), "{}");
    }
}
