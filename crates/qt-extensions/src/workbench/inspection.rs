//! Inspect saved selections and recover abandoned jobs. Never stage registrations, instantiate a
//! provider, change project ownership, or acknowledge a job during inspection.
use super::{
    journal::{Journal, Outcome},
    *,
};

#[derive(Default)]
pub struct Inspection {
    pub generation: u64,
    pub packages: Vec<PackageStatus>,
    pub warnings: Vec<String>,
}

pub struct PackageStatus {
    pub pin: Pin,
    pub enabled: bool,
    pub projects: Vec<PathBuf>,
    pub interrupted: Vec<String>,
    pub unresolved: bool,
    pub metadata: Result<Metadata, String>,
}

pub struct Metadata {
    pub publisher: Option<String>,
    pub requested: BTreeSet<String>,
    pub scripts: Vec<(String, String)>,
    pub name: String,
}

fn metadata(manager: &Manager, pin: &Pin) -> Result<Metadata> {
    let package = manager.open(&pin.digest)?;
    let manifest = package.manifest();
    ensure!(
        manifest.plugin.id == pin.id && manifest.plugin.version.to_string() == pin.version,
        "Package identity differs from lock"
    );
    let mut scripts = Vec::new();
    if let Some(entry) = &manifest.plugin.entry {
        let (source, modules) = verified_scripts(&package, entry)?;
        scripts.push((entry.clone(), source));
        scripts.extend(modules);
    }
    Ok(Metadata {
        publisher: manifest.plugin.publisher.clone(),
        requested: manifest.permissions.request.iter().cloned().collect(),
        scripts,
        name: manifest.plugin.name.clone(),
    })
}

// The digest authenticates every source, asset and requested grant. Include
// the prior active set so a reviewed permission diff cannot be transplanted.
pub(super) fn review_key(path: &Path, state: &Selection, hash: &str) -> Result<String> {
    let project = path.file_stem().context("missing project identity")?;
    Ok(digest(&serde_json::to_vec(&(
        "review-v1",
        project.to_string_lossy(),
        state.generation,
        &state.active,
        hash,
    ))?))
}

impl Manager {
    /// Return a reviewable source snapshot. Import discovery compiles without
    /// evaluation. Never invoke activate(), a migration or a provider here.
    pub fn review_candidate(&self, project: &Path, hash: &str) -> Result<serde_json::Value> {
        let path = self.selection(project)?;
        let state: Selection = read(&path)?;
        let package = self.open(hash)?;
        let manifest = package.manifest();
        let plugin = &manifest.plugin;
        let entry = plugin.entry.as_deref().context("missing script entry")?;
        let (source, modules) = verified_scripts(&package, entry)?;
        let previous = state.active.get(&plugin.id);
        let requested: BTreeSet<_> = manifest.permissions.request.iter().cloned().collect();
        let current = previous.map(|p| p.grants.clone()).unwrap_or_default();
        let scripts: BTreeMap<_, _> = std::iter::once((entry.to_owned(), source))
            .chain(modules)
            .map(|(path, text)| (path, text.lines().map(str::to_owned).collect::<Vec<_>>()))
            .collect();
        Ok(serde_json::json!({
            "project": project, "generation": state.generation, "id": plugin.id,
            "version":plugin.version.to_string(), "declared_publisher":plugin.publisher,
            "generated":plugin.generated, "digest":hash, "previous":previous,
            "requested":requested, "added":requested.difference(&current).collect::<Vec<_>>(),
            "removed":current.difference(&requested).collect::<Vec<_>>(),
            "commands":manifest.exports.commands, "state_schema":plugin.state_schema,
            "assets":package.assets()?, "entry":entry, "scripts":scripts,
            "review_key":review_key(&path, &state, hash)?,
        }))
    }

    pub fn inspect_project(&self, project: &Path) -> Result<Inspection> {
        let root = project.canonicalize()?;
        let store = ProjectStore::new(&self.home);
        let visible: BTreeSet<_> = store
            .load()
            .into_iter()
            .filter(|p| p.ssh.is_none())
            .map(|p| p.path)
            .collect();
        let mut paths: BTreeMap<_, _> = store
            .identity_paths()
            .into_iter()
            .filter(|(id, p)| {
                (p == &root || visible.contains(p))
                    && id
                        .strip_prefix("project-")
                        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            .map(|(id, path)| (path, format!("{id}.json")))
            .collect();
        let Some(key) = paths.remove(&root) else {
            return Ok(Inspection::default());
        };
        let selection: Selection = read(&self.root.join("projects").join(&key))?;
        ensure!(selection.active.len() <= 32, "Too many project packages");
        let mut report = Inspection {
            generation: selection.generation,
            ..Default::default()
        };
        if selection.active.is_empty() {
            return Ok(report);
        }
        let enabled = self.enabled()?;
        let jobs = Journal::inspect(self.root.join("jobs").join(&key)).unwrap_or_else(|e| {
            report
                .warnings
                .push(format!("Provider history unavailable · {e:#}"));
            Vec::new()
        });
        let mut usage = BTreeMap::<String, Vec<PathBuf>>::new();
        for (path, key) in paths {
            match read::<Selection>(&self.root.join("projects").join(key)) {
                Ok(state) => {
                    for pin in state.active.into_values() {
                        usage.entry(pin.digest).or_default().push(path.clone());
                    }
                }
                Err(e) => report.warnings.push(format!(
                    "Cannot read selection for {} · {e:#}",
                    path.display()
                )),
            }
        }
        for pin in selection.active.into_values() {
            let mut projects = vec![root.clone()];
            projects.extend(usage.remove(&pin.digest).unwrap_or_default());
            let mut interrupted = Vec::new();
            let mut unresolved = false;
            if let Some(binding) = &pin.provider {
                for record in jobs.iter().filter(|j| j.provider_digest == binding.sha256) {
                    match record.outcome {
                        Outcome::Interrupted => interrupted.push(record.request_id.clone()),
                        Outcome::Running => unresolved = true,
                        _ => {}
                    }
                }
            }
            report.packages.push(PackageStatus {
                enabled: enabled.contains(&pin.digest),
                projects,
                interrupted,
                unresolved,
                metadata: metadata(self, &pin).map_err(|e| format!("{e:#}")),
                pin,
            });
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspection_survives_disable_and_missing_package_without_reactivation() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = AgentHome::new(tmp.path().join("home"));
        let manager = Manager::new(&home);
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/novelist");
        let bytes = pack::pack(&source)?;
        let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
        let grants = Package::inspect(&bytes)?
            .permissions
            .request
            .into_iter()
            .collect::<BTreeSet<_>>();
        manager.enable(&hash, true)?;
        for name in ["north", "south"] {
            let path = tmp.path().join(name);
            fs::create_dir(&path)?;
            ProjectStore::new(&home).add(&path)?;
            manager.activate(&path, &hash, grants.clone())?;
        }
        let north = tmp.path().join("north");
        manager.enable(&hash, false)?;
        let report = manager.inspect_project(&north)?;
        let row = &report.packages[0];
        assert!(!row.enabled);
        assert_eq!(row.projects.len(), 2);
        let meta = row.metadata.as_ref().unwrap();
        assert_eq!(meta.requested, grants);
        assert!(meta.scripts.iter().any(|(path, _)| path == "views.rhai"));
        assert!(manager.load(&north).is_err());
        fs::rename(
            manager.path(&hash)?,
            manager.path(&hash)?.with_file_name("missing"),
        )?;
        let after = manager.inspect_project(&north)?;
        assert_eq!(after.generation, report.generation);
        assert!(after.packages[0].metadata.is_err());
        assert_eq!(after.packages[0].pin.digest, hash);
        Ok(())
    }
}
