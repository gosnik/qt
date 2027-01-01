//! QT workspace packages are independent of legacy extension discovery.
//! All methods are synchronous. Run them on the project loader or a worker.
pub mod archive;
pub mod component_worker;
pub mod inspection;
pub mod instagram;
mod journal;
mod local_media;
pub mod manifest;
mod native;
mod native_abi;
mod navigation;
pub mod pack;
pub mod providers;
pub mod publisher;
pub mod script;
mod script_pool;
pub mod script_worker;
mod storage;
pub mod telemetry;
#[cfg(test)]
mod timings;
mod wasm;
#[cfg(windows)]
mod windows_job;
#[cfg(any(target_os = "macos", all(test, unix)))]
pub mod worker_heap;
pub mod workflow;

use anyhow::{Context, Result, bail, ensure};
use archive::{ArchiveTrust, Package};
use manifest::{PackageCandidate, solve_dependencies};
use qt_core::{AgentHome, projects::ProjectStore};
use script::{ActionKind, Registration, SDK, SUPPORTED, SurfaceKind};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub id: String,
    pub version: String,
    pub digest: String,
    pub grants: BTreeSet<String>,
    #[serde(default)]
    pub provider: Option<providers::Binding>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Selection {
    generation: u64,
    active: BTreeMap<String, Pin>,
    previous: Option<BTreeMap<String, Pin>>,
    #[serde(default)]
    data: BTreeMap<String, storage::Head>,
    #[serde(default)]
    undo: BTreeMap<String, storage::Head>,
}

#[derive(Clone, Debug, Default)]
pub struct Workbench {
    pub registration: Registration,
    pub pins: Vec<Pin>,
    pub previous: Option<Vec<Pin>>,
    pub generation: u64,
    pub safe_mode: bool,
    pub unavailable: BTreeMap<String, String>,
    ui_binding: Option<UiBinding>,
    telemetry: Option<telemetry::Binding>,
    workflow: Option<workflow::Binding>,
    publisher: Option<publisher::Binding>,
    instagram: Option<instagram::Binding>,
}

/// A generation-bound handle for host-provided manuscript controls. Its
/// internals are deliberately opaque: callers can only ask a `Manager` for a
/// live lease against the project from which this binding was staged.
#[derive(Clone, Debug)]
pub struct UiBinding {
    selection: PathBuf,
    owner: Pin,
    generation: u64,
    actions: BTreeSet<ActionKind>,
}

impl UiBinding {
    /// Whether this staged binding presents a particular host action. This
    /// performs no liveness or authority check; callers must acquire a lease
    /// before executing the action.
    pub fn has_action(&self, kind: ActionKind) -> bool {
        self.actions.contains(&kind)
    }

    /// Staged owner only; acquire a live lease before using this contribution.
    pub fn navigation_owner(&self) -> Option<&str> {
        (self.owner.grants.contains("document.navigation")
            && self.owner.grants.contains("manuscript.ui")
            && self.actions.contains(&ActionKind::Outline))
        .then_some(self.owner.id.as_str())
    }
}

// A concurrent fork can retain a duplicate descriptor until exec. Explicitly
// release the lock at the end of the operation, even while that copy exists.
struct WorkbenchLock(File);

impl Drop for WorkbenchLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Keeps the project and package selection stable while a host UI action runs.
pub struct UiLease {
    actions: BTreeSet<ActionKind>,
    _project: WorkbenchLock,
    _package: WorkbenchLock,
}

impl UiLease {
    /// Check another registered contribution under this same pin and lease.
    pub fn require(&self, kind: ActionKind) -> Result<()> {
        ensure!(self.actions.contains(&kind), "UI action is not registered");
        Ok(())
    }
}

impl Workbench {
    pub fn ui_binding(&self) -> Option<UiBinding> {
        self.ui_binding.clone()
    }
}

/// Scope reusable compilation to this installation, project, activation and
/// exact selected package graph. Only the digest crosses the worker boundary.
fn script_lock(path: &Path, generation: u64, pins: &[Pin], owner: &str) -> Result<String> {
    Ok(digest(&serde_json::to_vec(&(
        SDK,
        path.as_os_str().as_encoded_bytes(),
        generation,
        pins,
        owner,
    ))?))
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn decode(value: &str) -> Result<[u8; 32]> {
    ensure!(
        value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "expected a lowercase SHA-256 digest"
    );
    let mut hash = [0; 32];
    for (i, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16)?;
    }
    Ok(hash)
}

pub fn read_archive(path: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    const MAX: u64 = 64 * 1024 * 1024;
    let file = File::open(path)?;
    ensure!(file.metadata()?.is_file(), "expected an archive file");
    file.take(MAX + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= MAX as usize, "package too large");
    Ok(data)
}

/// Resolve the complete script import graph before Rhai sees any source.  Every
/// edge is re-read from the authenticated package inventory, so the resolver
/// cannot fall back to the current directory or another installed package.
fn verified_scripts(package: &Package, entry: &str) -> Result<(String, script::Modules)> {
    fn visit(
        package: &Package,
        path: &str,
        loading: &mut BTreeSet<String>,
        modules: &mut script::Modules,
    ) -> Result<()> {
        if modules.iter().any(|(name, _)| name == path) {
            return Ok(());
        }
        ensure!(
            loading.insert(path.to_owned()),
            "cyclic script import: {path}"
        );
        ensure!(
            loading.len() + modules.len() <= script::MAX_MODULES + 1,
            "too many script modules"
        );
        ensure!(!path.ends_with('/'), "script import must name a file");
        let bytes = package.read(path)?;
        ensure!(bytes.len() <= 128 * 1024, "script module exceeds 128 KiB");
        let source = std::str::from_utf8(&bytes).context("script module is not UTF-8")?;
        for imported in script::imports(source)? {
            visit(package, &imported, loading, modules)?;
        }
        loading.remove(path);
        ensure!(
            modules.len() < script::MAX_MODULES,
            "too many script modules"
        );
        modules.push((path.to_owned(), source.to_owned()));
        Ok(())
    }

    let entry_bytes = package.read(entry)?;
    ensure!(
        entry_bytes.len() <= 128 * 1024,
        "entry script exceeds 128 KiB"
    );
    let entry_source = std::str::from_utf8(&entry_bytes).context("entry script is not UTF-8")?;
    let mut loading = BTreeSet::from([entry.to_owned()]);
    let mut modules = script::Modules::new();
    for imported in script::imports(entry_source)? {
        visit(package, &imported, &mut loading, &mut modules)?;
    }
    Ok((entry_source.to_owned(), modules))
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        file.metadata()?.len() <= 1024 * 1024,
        "workspace registry is too large"
    );
    Ok(serde_json::from_reader(file.take(1024 * 1024))?)
}
fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let value = serde_json::to_value(value)?;
    ensure!(
        serde_json::to_vec_pretty(&value)?.len() < 1024 * 1024,
        "workspace registry full"
    );
    qt_core::config::write_json_atomic(path, &value, true)?;
    #[cfg(unix)]
    File::open(path.parent().context("missing state directory")?)?.sync_all()?;
    Ok(())
}

pub struct Manager {
    root: PathBuf,
    home: AgentHome,
    component_worker: bool,
}

impl Manager {
    pub fn new(home: &AgentHome) -> Self {
        Self {
            root: home.root().join("workbenches"),
            home: home.clone(),
            component_worker: false,
        }
    }
    /// Opt in only in a binary that handles component_worker::ARG before normal startup.
    pub fn with_component_worker(mut self) -> Self {
        self.component_worker = true;
        self
    }
    fn lock(&self) -> Result<WorkbenchLock> {
        fs::create_dir_all(&self.root)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("registry.lock"))?;
        file.lock()?;
        Ok(WorkbenchLock(file))
    }
    fn selection(&self, project: &Path) -> Result<PathBuf> {
        let id = ProjectStore::new(&self.home).identity(project)?;
        ensure!(
            id.strip_prefix("project-")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())),
            "invalid project identity"
        );
        Ok(self.root.join("projects").join(format!("{id}.json")))
    }
    // Do not hold registry.lock across provider code. A hung native command
    // must not prevent work in unrelated projects or block a writer forever.
    fn lease(&self, key: &str, shared: bool) -> Result<WorkbenchLock> {
        let dir = self.root.join("leases");
        fs::create_dir_all(&dir)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(key))?;
        if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        }
        .context("project or package in use, retry after the provider exits")?;
        Ok(WorkbenchLock(file))
    }
    fn project_lease(&self, selection: &Path, shared: bool) -> Result<WorkbenchLock> {
        self.lease(
            selection
                .file_stem()
                .and_then(|name| name.to_str())
                .context("invalid project key")?,
            shared,
        )
    }
    fn enabled(&self) -> Result<BTreeSet<String>> {
        read(&self.root.join("enabled.json"))
    }
    fn path(&self, hash: &str) -> Result<PathBuf> {
        decode(hash)?;
        Ok(self.root.join("packages").join(hash))
    }
    pub fn open(&self, hash: &str) -> Result<Package> {
        Package::open(&self.path(hash)?, decode(hash)?)
    }
    pub fn install(&self, bytes: &[u8], trust: ArchiveTrust) -> Result<String> {
        let _guard = self.lock()?;
        let hash = digest(bytes);
        Package::install(&self.path(&hash)?, bytes, trust)?;
        Ok(hash)
    }
    pub fn install_pinned(&self, bytes: &[u8], hash: &str) -> Result<String> {
        self.install(bytes, ArchiveTrust::Digest(decode(hash)?))
    }
    pub fn enable(&self, hash: &str, enable: bool) -> Result<()> {
        let _guard = self.lock()?;
        decode(hash)?;
        let _package = self.lease(hash, false)?;
        let mut enabled = self.enabled()?;
        if enable {
            self.open(hash)?;
            enabled.insert(hash.into());
        } else {
            enabled.remove(hash);
        }
        write(&self.root.join("enabled.json"), &enabled)
    }
    pub fn activate(
        &self,
        project: &Path,
        hash: &str,
        grants: BTreeSet<String>,
    ) -> Result<Workbench> {
        self.activate_with_provider(project, hash, grants, None)
    }

    pub fn activate_with_provider(
        &self,
        project: &Path,
        hash: &str,
        grants: BTreeSet<String>,
        backend: Option<providers::Choice>,
    ) -> Result<Workbench> {
        self.activate_reviewed(project, hash, grants, backend, None)
    }

    pub fn activate_reviewed(
        &self,
        project: &Path,
        hash: &str,
        grants: BTreeSet<String>,
        backend: Option<providers::Choice>,
        reviewed: Option<&str>,
    ) -> Result<Workbench> {
        let package = self.open(hash)?;
        let provider = backend
            .map(|choice| providers::bind(&package, choice))
            .transpose()?;
        let plugin = &package.manifest().plugin;
        let pin = Pin {
            id: plugin.id.clone(),
            version: plugin.version.to_string(),
            digest: hash.to_owned(),
            grants,
            provider,
        };
        self.update(project, false, |path, selection| {
            let previous = selection.active.get(&pin.id);
            if plugin.generated || previous.is_some_and(|old| old.grants != pin.grants) || reviewed.is_some() {
                let expected = inspection::review_key(path, selection, hash)?;
                ensure!(reviewed == Some(expected.as_str()),
                    "Review required or outdated. Run qt-cli workbench review {hash}, inspect the scripts and grants, then pass --reviewed KEY");
            }
            selection.active.insert(pin.id.clone(), pin);
            Ok(())
        })
    }
    pub fn revoke(&self, project: &Path, id: &str) -> Result<()> {
        // Revocation must work even if another installed package has been lost.
        let _guard = self.lock()?;
        let path = self.selection(project)?;
        let _project = self.project_lease(&path, false)?;
        let mut selection: Selection = read(&path)?;
        ensure!(
            selection.active.remove(id).is_some(),
            "package is not active"
        );
        selection.previous = None;
        selection.undo.clear();
        selection.generation = selection
            .generation
            .checked_add(1)
            .context("generation exhausted")?;
        write(&path, &selection)
    }
    pub fn rollback(&self, project: &Path) -> Result<Workbench> {
        self.rollback_generation(project, None)
    }

    pub fn rollback_generation(&self, project: &Path, expected: Option<u64>) -> Result<Workbench> {
        self.update(project, true, |_, selection| {
            ensure!(
                expected.is_none_or(|generation| generation == selection.generation),
                "project packages changed since review, reload to inspect"
            );
            ensure!(
                !selection
                    .previous
                    .as_ref()
                    .is_some_and(|old| old.values().any(|p| p
                        .provider
                        .as_ref()
                        .is_some_and(|b| b.backend == providers::Choice::TrustedNative))),
                "explicit native trust required to restore this selection"
            );
            selection.active = selection
                .previous
                .take()
                .context("no previous activation")?;
            Ok(())
        })
    }
    fn update(
        &self,
        project: &Path,
        rollback: bool,
        change: impl FnOnce(&Path, &mut Selection) -> Result<()>,
    ) -> Result<Workbench> {
        let path = self.selection(project)?;
        let mut state: Selection = read(&path)?;
        let generation = state.generation;
        let old = state.active.clone();
        let original_data = state.data.clone();
        change(&path, &mut state)?;
        state.generation = generation.checked_add(1).context("generation exhausted")?;
        state.previous = Some(old);
        // No file lock while executing untrusted registration code.
        ensure!(
            std::env::var_os("QT_SAFE_MODE").is_none(),
            "package registration disabled in safe mode"
        );
        let staged = self.stage(&path, &state, false)?;
        let writes = self.prepare_data(&path, &mut state, rollback)?;
        let _guard = self.lock()?;
        let _project = self.project_lease(&path, false)?;
        ensure!(
            self.selection(project)? == path && {
                let current: Selection = read(&path)?;
                current.generation == generation && current.data == original_data
            },
            "project or activation changed while staging"
        );
        let enabled = self.enabled()?;
        ensure!(
            state.active.values().all(|p| enabled.contains(&p.digest)),
            "a package was disabled while staging"
        );
        for (file, value) in writes {
            write(&file, &value)?;
        }
        write(&path, &state)?;
        Ok(staged)
    }
    pub fn load(&self, project: &Path) -> Result<Workbench> {
        if std::env::var_os("QT_SAFE_MODE").is_some() {
            return Ok(Workbench {
                safe_mode: true,
                ..Default::default()
            });
        }
        if !self.root.exists() {
            return Ok(Workbench::default());
        }
        let path = self.selection(project)?;
        let state: Selection = read(&path)?;
        self.stage(&path, &state, true)
    }

    /// Acquire a live, generation-bound authority lease for a host manuscript
    /// action. The binding is never inferred from an identifier prefix.
    pub fn lease_ui(
        &self,
        project: &Path,
        binding: &UiBinding,
        kind: ActionKind,
    ) -> Result<UiLease> {
        ensure!(
            std::env::var_os("QT_SAFE_MODE").is_none(),
            "manuscript UI disabled in safe mode"
        );
        let selection = self.selection(project)?;
        ensure!(
            selection == binding.selection,
            "UI binding belongs to a different project"
        );
        let project_lease = self.project_lease(&selection, true)?;
        let package_lease = self.lease(&binding.owner.digest, true)?;
        let state: Selection = read(&selection)?;
        ensure!(
            state.generation == binding.generation,
            "UI binding is stale; reload the workbench"
        );
        ensure!(
            state.active.get(&binding.owner.id) == Some(&binding.owner),
            "UI package is no longer active"
        );
        let enabled = self.enabled()?;
        self.verify_pin(&binding.owner.id, &binding.owner, &enabled)?;
        ensure!(
            binding.owner.grants.contains("manuscript.ui"),
            "UI package grant is missing"
        );
        ensure!(
            binding.actions.contains(&kind),
            "UI action is not registered"
        );
        Ok(UiLease {
            actions: binding.actions.clone(),
            _project: project_lease,
            _package: package_lease,
        })
    }

    fn verify_pin(&self, id: &str, pin: &Pin, enabled: &BTreeSet<String>) -> Result<Package> {
        ensure!(enabled.contains(&pin.digest), "package {id} is disabled");
        let package = self
            .open(&pin.digest)
            .with_context(|| format!("cannot verify {id}"))?;
        let manifest = package.manifest();
        ensure!(
            id == pin.id
                && id == manifest.plugin.id
                && pin.version == manifest.plugin.version.to_string(),
            "lock entry does not match {id}"
        );
        ensure!(
            manifest
                .plugin
                .sdk
                .as_ref()
                .is_some_and(|v| v.matches(&semver::Version::new(1, 0, 0))),
            "incompatible SDK for {id}"
        );
        ensure!(
            manifest
                .permissions
                .request
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                == pin.grants
                && pin.grants.iter().all(|g| SUPPORTED.contains(&g.as_str())),
            "explicit matching project grants required for {id}"
        );
        if let Some(binding) = &pin.provider {
            ensure!(
                providers::bind(&package, binding.backend)? == *binding,
                "provider identity changed"
            );
        } else {
            ensure!(
                (manifest.exports.commands.is_empty()
                    || pin.grants.contains(storage::GRANT)
                    || pin.grants.contains("manuscript.ui"))
                    && manifest.providers.is_empty()
                    && manifest.capabilities.is_empty(),
                "provider requires explicit selection in {id}"
            );
        }
        if pin.grants.contains("document.navigation") {
            ensure!(
                pin.grants.contains("manuscript.ui"),
                "document navigation requires manuscript UI"
            );
        }
        if pin.grants.contains("manuscript.ui") {
            ensure!(
                !pin.grants.contains(storage::GRANT)
                    && manifest.providers.is_empty()
                    && manifest.capabilities.is_empty(),
                "manuscript UI actions cannot mix with storage or provider commands"
            );
        }
        if pin.grants.contains(storage::GRANT) {
            ensure!(
                pin.provider.is_none()
                    && manifest.plugin.state_schema.is_some()
                    && !manifest.exports.commands.is_empty(),
                "storage requires a schema and script commands"
            );
        }
        Ok(package)
    }

    fn contribution(
        package: &Package,
        pin: &Pin,
        lock: &str,
        ids: &mut BTreeSet<String>,
        surface_kinds: &mut BTreeSet<SurfaceKind>,
        action_kinds: &mut BTreeSet<ActionKind>,
        action_owner: &mut Option<String>,
    ) -> Result<Registration> {
        let manifest = package.manifest();
        let Some(entry) = &manifest.plugin.entry else {
            bail!("{} has no registration script", pin.id)
        };
        let (script, modules) = verified_scripts(package, entry)?;
        let contribution = script::activate(
            &script,
            &modules,
            lock,
            &pin.grants,
            &manifest.exports.views,
            &manifest.exports.commands,
            &manifest.exports.layouts,
        )
        .with_context(|| format!("cannot register {}", pin.id))?;
        if pin.grants.contains("document.navigation") {
            ensure!(
                contribution
                    .actions
                    .iter()
                    .any(|a| a.kind == ActionKind::Outline),
                "document navigation requires an Outline action"
            );
        }
        let mut added = BTreeSet::new();
        let mut registered_surfaces = surface_kinds.clone();
        let mut registered_actions = action_kinds.clone();
        let mut registered_owner = action_owner.clone();
        for id in contribution
            .views
            .iter()
            .map(|v| &v.id)
            .chain(contribution.surfaces.iter().map(|s| &s.id))
            .chain(contribution.layouts.iter().map(|l| &l.id))
            .chain(&manifest.exports.commands)
        {
            ensure!(
                id.starts_with(&format!("{}.", pin.id))
                    && !ids.contains(id)
                    && added.insert(id.clone()),
                "duplicate or foreign registration {id}"
            );
        }
        for activity in &contribution.activities {
            ensure!(
                activity.id.starts_with(&format!("{}.", pin.id))
                    && !ids.contains(&activity.id)
                    && added.insert(activity.id.clone()),
                "duplicate or foreign activity {}",
                activity.id
            );
            ensure!(
                activity.surface == "Editor"
                    || contribution
                        .surfaces
                        .iter()
                        .any(|surface| surface.id == activity.surface)
                    || contribution
                        .views
                        .iter()
                        .any(|view| view.id == activity.surface),
                "activity {} references an unavailable surface or graph",
                activity.id
            );
            ensure!(
                activity.layouts.iter().all(|layout| {
                    matches!(
                        layout.as_str(),
                        "Explore"
                            | "Timeline"
                            | "Develop"
                            | "Write"
                            | "Plan"
                            | "Research"
                            | "Review"
                            | "Focus"
                    ) || manifest
                        .exports
                        .layouts
                        .iter()
                        .any(|declared| declared == layout)
                }),
                "activity {} references a foreign or undeclared layout",
                activity.id
            );
        }
        for surface in &contribution.surfaces {
            ensure!(
                registered_surfaces.insert(surface.kind),
                "duplicate surface kind {:?}",
                surface.kind
            );
        }
        if !contribution.actions.is_empty() {
            ensure!(
                registered_owner
                    .as_ref()
                    .is_none_or(|owner| owner == &pin.id),
                "manuscript actions already owned by {}",
                registered_owner.as_deref().unwrap_or_default()
            );
            ensure!(
                contribution
                    .surfaces
                    .iter()
                    .any(|surface| surface.kind == SurfaceKind::Manuscript),
                "manuscript actions require a Manuscript surface"
            );
            registered_owner = Some(pin.id.clone());
        }
        for action in &contribution.actions {
            ensure!(
                registered_actions.insert(action.kind),
                "duplicate manuscript action kind {:?}",
                action.kind
            );
        }
        ids.extend(added);
        *surface_kinds = registered_surfaces;
        *action_kinds = registered_actions;
        *action_owner = registered_owner;
        Ok(contribution)
    }

    // Loading an existing selection can omit unavailable packages. Any change
    // to the selection still requires the complete candidate set to validate.
    fn stage(&self, path: &Path, state: &Selection, recover: bool) -> Result<Workbench> {
        ensure!(state.active.len() <= 32, "too many project packages");
        let enabled = self.enabled()?;
        let mut unavailable = BTreeMap::new();
        let mut pending = BTreeMap::new();
        let mut available = Vec::new();
        for (id, pin) in &state.active {
            match self.verify_pin(id, pin, &enabled) {
                Ok(package) => {
                    available.push(PackageCandidate {
                        manifest: package.manifest().clone(),
                        digest: pin.digest.clone(),
                    });
                    pending.insert(id.clone(), package);
                }
                Err(error) if recover => {
                    unavailable.insert(id.clone(), format!("{error:#}"));
                }
                Err(error) => return Err(error),
            }
        }
        // Each dependency has exactly one pinned version. Validate each closure
        // before running any scripts, including cycles through the root.
        for candidate in &available {
            if let Err(error) =
                solve_dependencies(std::slice::from_ref(&candidate.manifest), &available)
            {
                if !recover {
                    return Err(error);
                }
                let id = &candidate.manifest.plugin.id;
                pending.remove(id);
                unavailable.insert(id.clone(), format!("{error:#}"));
            }
        }
        let pins: Vec<_> = state.active.values().cloned().collect();
        let mut registration = Registration::default();
        let mut ids = BTreeSet::new();
        let mut surface_kinds = BTreeSet::new();
        let mut action_kinds = BTreeSet::new();
        let mut action_owner = None;
        let mut telemetry = None;
        let mut workflow = None;
        let mut publisher = None;
        let mut instagram = None;
        while !pending.is_empty() {
            let id = pending
                .iter()
                .find(|(_, package)| {
                    package
                        .manifest()
                        .dependencies
                        .keys()
                        .all(|dep| !pending.contains_key(dep))
                })
                .map(|(id, _)| id.clone())
                .context("cyclic package dependency")?;
            let package = pending.remove(&id).context("missing pending package")?;
            if let Some(dep) = package
                .manifest()
                .dependencies
                .keys()
                .find(|dep| unavailable.contains_key(*dep))
            {
                unavailable.insert(id, format!("dependency {dep} unavailable"));
                continue;
            }
            let lock = script_lock(path, state.generation, &pins, &id)?;
            match Self::contribution(
                &package,
                &state.active[&id],
                &lock,
                &mut ids,
                &mut surface_kinds,
                &mut action_kinds,
                &mut action_owner,
            ) {
                Ok(contribution) => {
                    if let Some(view) = contribution
                        .surfaces
                        .iter()
                        .find(|v| v.kind == SurfaceKind::Telemetry)
                    {
                        telemetry = Some(telemetry::Binding::new(path, state, &id, &view.id));
                    }
                    if let Some(view) = contribution
                        .surfaces
                        .iter()
                        .find(|v| v.kind == SurfaceKind::Workflow)
                    {
                        workflow = Some(workflow::Binding::new(path, state, &id, &view.id));
                    }
                    if let Some(view) = contribution
                        .surfaces
                        .iter()
                        .find(|v| v.kind == SurfaceKind::Publisher)
                    {
                        publisher = Some(publisher::Binding::new(path, state, &id, &view.id));
                    }
                    if let Some(view) = contribution
                        .surfaces
                        .iter()
                        .find(|v| v.kind == SurfaceKind::Instagram)
                    {
                        instagram = Some(instagram::Binding::new(path, state, &id, &view.id));
                    }
                    registration.views.extend(contribution.views);
                    registration.layouts.extend(contribution.layouts);
                    registration.surfaces.extend(contribution.surfaces);
                    registration.actions.extend(contribution.actions);
                    registration.activities.extend(contribution.activities);
                }
                Err(error) if recover => {
                    unavailable.insert(id, format!("{error:#}"));
                }
                Err(error) => return Err(error),
            }
        }
        if !unavailable.is_empty() && unavailable.len() == state.active.len() {
            bail!(
                "{}",
                unavailable
                    .iter()
                    .map(|(id, reason)| format!("{id} · {reason}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
        let ui_binding = action_owner
            .map(|owner| -> Result<UiBinding> {
                let owner = state
                    .active
                    .get(&owner)
                    .context("manuscript action owner is no longer active")?;
                Ok(UiBinding {
                    selection: path.to_owned(),
                    owner: owner.clone(),
                    generation: state.generation,
                    actions: registration
                        .actions
                        .iter()
                        .map(|action| action.kind)
                        .collect(),
                })
            })
            .transpose()?;
        Ok(Workbench {
            registration,
            pins: state
                .active
                .iter()
                .filter(|(id, _)| !unavailable.contains_key(*id))
                .map(|(_, pin)| pin.clone())
                .collect(),
            unavailable,
            previous: state
                .previous
                .as_ref()
                .map(|pins| pins.values().cloned().collect()),
            generation: state.generation,
            safe_mode: false,
            ui_binding,
            telemetry,
            workflow,
            publisher,
            instagram,
        })
    }

    pub fn list(&self) -> Result<Vec<(String, bool)>> {
        let enabled = self.enabled()?;
        let root = self.root.join("packages");
        if !root.exists() {
            return Ok(vec![]);
        }
        let mut rows = Vec::new();
        for file in fs::read_dir(root)? {
            let name = file?.file_name().to_string_lossy().into_owned();
            if decode(&name).is_ok() {
                let active = enabled.contains(&name);
                rows.push((name, active));
            }
        }
        rows.sort();
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_docks_are_project_local_and_independently_revocable() -> Result<()> {
        let root = tempfile::tempdir()?;
        let manager = Manager::new(&AgentHome::new(root.path().join("home")));
        let project = root.path().join("lab");
        let other = root.path().join("other");
        fs::create_dir(&project)?;
        fs::create_dir(&other)?;
        for name in ["development", "robotics", "research", "automation"] {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/workbenches")
                .join(name);
            let bytes = pack::pack(&source)?;
            let hash = digest(&bytes);
            manager.install_pinned(&bytes, &hash)?;
            manager.enable(&hash, true)?;
            let grants = Package::inspect(&bytes)?
                .permissions
                .request
                .into_iter()
                .collect();
            manager.activate(&project, &hash, grants)?;
        }
        let active = manager.load(&project)?.registration;
        assert_eq!(active.views.len(), 1);
        assert_eq!(active.surfaces.len(), 3);
        assert!(active.actions.is_empty());
        assert!(manager.load(&other)?.registration.surfaces.is_empty());
        manager.revoke(&project, "example.research.workbench")?;
        let next = manager.load(&project)?.registration;
        assert_eq!(next.views.len(), 1);
        assert_eq!(next.surfaces.len(), 2);
        assert!(
            next.surfaces
                .iter()
                .all(|s| s.kind != SurfaceKind::Reference)
        );
        Ok(())
    }

    #[test]
    fn independent_project_grants_failed_upgrade_and_rollback() {
        let root = tempfile::tempdir().unwrap();
        let home = AgentHome::new(root.path().join("home"));
        let manager = Manager::new(&home);
        let north = root.path().join("north");
        let south = root.path().join("south");
        fs::create_dir(&north).unwrap();
        fs::create_dir(&south).unwrap();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches");
        let mut pins = Vec::new();
        for name in ["novelist", "development"] {
            let source = examples.join(name);
            let bytes = pack::pack(&source).unwrap();
            assert_eq!(pack::pack(&source).unwrap(), bytes);
            let hash = digest(&bytes);
            manager.install_pinned(&bytes, &hash).unwrap();
            let scopes = Package::inspect(&bytes)
                .unwrap()
                .permissions
                .request
                .into_iter()
                .collect::<BTreeSet<_>>();
            assert!(manager.activate(&north, &hash, scopes.clone()).is_err());
            manager.enable(&hash, true).unwrap();
            assert!(manager.activate(&north, &hash, BTreeSet::new()).is_err());
            manager.activate(&north, &hash, scopes.clone()).unwrap();
            pins.push((hash, scopes));
        }
        let active = manager.load(&north).unwrap();
        assert_eq!(active.registration.views.len(), 2);
        assert_eq!(active.registration.layouts.len(), 2);
        assert_eq!(active.registration.surfaces.len(), 6);
        assert!(
            active
                .registration
                .surfaces
                .iter()
                .any(|s| s.kind == SurfaceKind::StoryMemory
                    && s.id == "example.novelist.workbench.story_memory")
        );
        assert_eq!(
            active
                .registration
                .actions
                .iter()
                .map(|a| a.kind)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                ActionKind::NewScene,
                ActionKind::LinkScene,
                ActionKind::Chapters,
                ActionKind::Versions,
                ActionKind::Research,
                ActionKind::Publish,
                ActionKind::StoryBible,
                ActionKind::WriterStyle,
                ActionKind::StoryContext,
                ActionKind::Outline,
                ActionKind::DraftPreview,
                ActionKind::Editions,
                ActionKind::Branches,
                ActionKind::Preview,
                ActionKind::Publishing,
            ])
        );
        assert!(manager.load(&south).unwrap().pins.is_empty());
        let selection = manager.selection(&north).unwrap();
        let before = fs::read(&selection).unwrap();
        manager.enable(&pins[0].0, false).unwrap();
        let partial = manager.load(&north).unwrap();
        assert_eq!(partial.generation, active.generation);
        assert_eq!(partial.registration.views.len(), 1);
        assert_eq!(partial.registration.layouts.len(), 1);
        assert_eq!(partial.pins.len(), 1);
        assert_eq!(partial.pins[0].digest, pins[1].0);
        assert!(partial.unavailable["example.novelist.workbench"].contains("disabled"));
        assert_eq!(fs::read(&selection).unwrap(), before);
        manager.enable(&pins[0].0, true).unwrap();
        assert_eq!(manager.load(&north).unwrap().pins, active.pins);
        let broken = root.path().join("broken");
        fs::create_dir(&broken).unwrap();
        fs::copy(
            examples.join("novelist/plugin.toml"),
            broken.join("plugin.toml"),
        )
        .unwrap();
        fs::write(broken.join("init.rhai"), "fn activate(){ loop {} }").unwrap();
        let bytes = pack::pack(&broken).unwrap();
        let hash = manager.install_pinned(&bytes, &digest(&bytes)).unwrap();
        manager.enable(&hash, true).unwrap();
        assert!(manager.activate(&north, &hash, pins[0].1.clone()).is_err());
        assert_eq!(manager.load(&north).unwrap().pins, active.pins);
        {
            let _project = manager
                .project_lease(&manager.selection(&north).unwrap(), true)
                .unwrap();
            let _package = manager.lease(&pins[0].0, true).unwrap();
            assert!(manager.revoke(&north, &active.pins[0].id).is_err());
            assert!(manager.rollback(&north).is_err());
            assert!(manager.enable(&pins[0].0, false).is_err());
            manager
                .activate(&south, &pins[0].0, pins[0].1.clone())
                .unwrap();
            let _second_reader = manager.lease(&pins[0].0, true).unwrap();
        }
        let prior = manager.rollback(&north).unwrap();
        assert_eq!(prior.pins.len(), 1);
        assert_eq!(active.previous.unwrap(), prior.pins);
        assert!(
            manager
                .rollback_generation(&north, Some(active.generation))
                .is_err()
        );
        assert_eq!(manager.load(&north).unwrap().pins, prior.pins);
        assert_eq!(prior.pins[0].digest, pins[0].0);
        manager.revoke(&north, &prior.pins[0].id).unwrap();
        assert!(manager.load(&north).unwrap().pins.is_empty());
        assert!(manager.rollback(&north).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn duplicated_descriptor_does_not_extend_the_lease() {
        let root = tempfile::tempdir().unwrap();
        let manager = Manager::new(&AgentHome::new(root.path().join("home")));
        let writer = manager.lease("example", false).unwrap();
        let inherited = writer.0.try_clone().unwrap();
        assert!(manager.lease("example", true).is_err());
        drop(writer);
        let _reader = manager.lease("example", true).unwrap();
        drop(inherited);
        assert!(manager.lease("example", false).is_err());
    }

    #[test]
    fn ui_lease_holds_the_exact_action_owner_until_release() {
        let root = tempfile::tempdir().unwrap();
        let home = AgentHome::new(root.path().join("home"));
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let manager = Manager::new(&home);
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/novelist");
        let preview_only = root.path().join("preview-only");
        fs::create_dir(&preview_only).unwrap();
        fs::copy(source.join("views.rhai"), preview_only.join("views.rhai")).unwrap();
        for file in ["plugin.toml", "init.rhai"] {
            let contents = fs::read_to_string(source.join(file)).unwrap();
            let contents = contents
                .lines()
                .filter(|line| !line.contains(".workbench.branches"))
                .collect::<Vec<_>>()
                .join("\n");
            fs::write(preview_only.join(file), contents).unwrap();
        }
        let preview_bytes = pack::pack(&preview_only).unwrap();
        let preview_hash = manager
            .install_pinned(&preview_bytes, &digest(&preview_bytes))
            .unwrap();
        manager.enable(&preview_hash, true).unwrap();
        let bytes = pack::pack(&source).unwrap();
        let hash = manager.install_pinned(&bytes, &digest(&bytes)).unwrap();
        manager.enable(&hash, true).unwrap();
        let grants = BTreeSet::from([
            "graph.story.read".to_owned(),
            "layout.compose".to_owned(),
            "manuscript.ui".to_owned(),
        ]);
        let workbench = manager
            .activate(&project, &preview_hash, grants.clone())
            .unwrap();
        let binding = workbench.ui_binding().unwrap();
        assert!(binding.has_action(ActionKind::Preview));
        assert!(!binding.has_action(ActionKind::Branches));
        assert!(
            manager
                .lease_ui(&project, &binding, ActionKind::Branches)
                .is_err()
        );
        let preview = manager
            .lease_ui(&project, &binding, ActionKind::Preview)
            .unwrap();
        assert!(preview.require(ActionKind::Branches).is_err());
        drop(preview);

        let workbench = manager.activate(&project, &hash, grants).unwrap();
        let binding = workbench.ui_binding().unwrap();
        assert!(binding.has_action(ActionKind::Preview));
        assert!(binding.has_action(ActionKind::Branches));
        drop(
            manager
                .lease_ui(&project, &binding, ActionKind::Preview)
                .unwrap(),
        );
        drop(
            manager
                .lease_ui(&project, &binding, ActionKind::Branches)
                .unwrap(),
        );
        let other = Manager::new(&home);
        let lease = manager
            .lease_ui(&project, &binding, ActionKind::NewScene)
            .unwrap();
        assert!(other.enable(&hash, false).is_err());
        assert!(
            other
                .revoke(&project, "example.novelist.workbench")
                .is_err()
        );
        drop(lease);
        other
            .revoke(&project, "example.novelist.workbench")
            .unwrap();
        assert!(
            manager
                .lease_ui(&project, &binding, ActionKind::NewScene)
                .is_err()
        );
    }

    #[test]
    fn verified_imports_reject_traversal_and_cycles_without_activation() {
        let root = tempfile::tempdir().unwrap();
        let home = AgentHome::new(root.path().join("home"));
        let manager = Manager::new(&home);
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/workbenches/novelist/plugin.toml");
        let grants = BTreeSet::from(["graph.story.read".into(), "layout.compose".into()]);
        for (name, entry, files) in [
            (
                "traversal",
                r#"import "../outside.rhai" as outside; fn activate() { outside::view() }"#,
                Vec::<(&str, &str)>::new(),
            ),
            (
                "cycle",
                r#"import "a.rhai" as a; fn activate() { a::view() }"#,
                vec![
                    ("a.rhai", r#"import "b.rhai" as b; fn view() { b::view() }"#),
                    ("b.rhai", r#"import "a.rhai" as a; fn view() { a::view() }"#),
                ],
            ),
        ] {
            let package = root.path().join(name);
            fs::create_dir(&package).unwrap();
            fs::copy(&manifest, package.join("plugin.toml")).unwrap();
            fs::write(package.join("init.rhai"), entry).unwrap();
            for (path, source) in files {
                fs::write(package.join(path), source).unwrap();
            }
            let bytes = pack::pack(&package).unwrap();
            let hash = manager.install_pinned(&bytes, &digest(&bytes)).unwrap();
            manager.enable(&hash, true).unwrap();
            assert!(manager.activate(&project, &hash, grants.clone()).is_err());
            assert!(manager.load(&project).unwrap().pins.is_empty());
        }
    }
}
