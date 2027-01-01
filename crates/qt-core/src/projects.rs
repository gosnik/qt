//! Project folders for the desktop sidebar (qt addition, modelled on the
//! ChatGPT/Codex desktop apps): working directories the user keeps in the
//! sidebar, each listing its own threads (the sessions recorded for that
//! directory), with per-project instructions and reference files that are
//! added to the system prompt of every thread in that folder.
//!
//! Everything lives in `<agent home>/projects.json`:
//!
//! ```json
//! {"projects": [{"path": "/abs/dir", "instructions": "...", "files": ["docs/spec.md"]}],
//!  "threads": {"<session id>": {"pinned": true, "archived": false}}}
//! ```
//!
//! Projects keep the order they were added in. Removing a project only takes
//! it out of the list; its sessions stay on disk. Thread flags are keyed by
//! session id, so they follow a thread that is moved to another project.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::config::AgentHome;
use crate::prompt::ContextFile;
use crate::session::{self, Session, SessionSummary};
use crate::settings_layers::LayeredSettings;
use crate::ssh::{SshConfig, SshProject};

/// Largest project file added to the prompt; longer files are cut.
pub const PROJECT_FILE_MAX_BYTES: usize = 100 * 1024;

/// A named subagent and the model it runs with, configured in project
/// settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSubagent {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub model: String,
}

/// One project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Canonical local directory, or a local state directory for an SSH project.
    pub path: PathBuf,
    /// Remote workspace to use for this project's threads.
    pub ssh: Option<SshProject>,
    /// Display name: the name set in the project settings, else the
    /// directory's last component.
    pub name: String,
    /// Instructions added to the system prompt of the project's threads.
    pub instructions: String,
    /// Reference files added to the system prompt, absolute or relative to
    /// the project folder.
    pub files: Vec<PathBuf>,
    /// Subagents configured for this project (name and model).
    pub subagents: Vec<ProjectSubagent>,
}

impl Project {
    pub fn new(path: PathBuf) -> Self {
        let name = project_name(&path);
        Self {
            path,
            ssh: None,
            name,
            instructions: String::new(),
            files: Vec::new(),
            subagents: Vec::new(),
        }
    }

    /// `file` resolved against the project folder.
    pub fn resolve(&self, file: &Path) -> PathBuf {
        if file.is_absolute() {
            file.to_path_buf()
        } else {
            self.path.join(file)
        }
    }
}

/// The directory's last component, or the whole path for `/`.
pub fn project_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Sidebar state of one thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadFlags {
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProjectsFile {
    #[serde(default)]
    projects: Vec<ProjectRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    threads: BTreeMap<String, ThreadFlags>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    project_threads: BTreeMap<String, BTreeMap<String, ThreadFlags>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    identities: Vec<ProjectIdentity>,
}

/// A user-local association between a directory and an opaque project id.
/// `marker` is present only when this platform can prove that a renamed
/// directory is the same object.  It is deliberately not stored in a repo.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectIdentity {
    path: PathBuf,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    marker: Option<String>,
}

enum LocalWrite<'a> {
    Configure,
    Create,
    Edit(&'a Project, &'a str),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectRecord {
    path: PathBuf,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    identity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ssh: Option<SshProject>,
    #[serde(default, skip_serializing_if = "is_false")]
    hidden: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    instructions: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subagents: Vec<ProjectSubagent>,
}

/// Visible sidebar rows and their verified local identities from one read.
/// No history file or navigation lease is needed to identify map regions.
pub struct ProjectCatalog {
    pub rows: Vec<Project>,
    pub identities: std::collections::HashMap<PathBuf, String>,
}

impl ProjectCatalog {
    /// Hidden open workspaces keep their drafts. A visible registration must
    /// still refer to the same directory before desktop state can be reused.
    pub fn matches_workspace(&self, path: &Path, expected: Option<&str>) -> bool {
        let Some(expected) = expected else {
            return !self.identities.contains_key(path);
        };
        match self.identities.get(path) {
            Some(current) => current == expected,
            None => {
                !self.rows.iter().any(|p| p.path == path)
                    && !self.identities.values().any(|id| id == expected)
            }
        }
    }
}

impl ProjectIdentity {
    fn current(&self) -> bool {
        self.marker.is_none() || self.marker == directory_marker(&self.path)
    }
}

impl ProjectsFile {
    fn visible(self) -> Vec<Project> {
        self.projects
            .into_iter()
            .filter(|record| !record.hidden)
            .map(to_project)
            .collect()
    }
}

/// `projects.json` in the agent home.
#[derive(Debug, Clone)]
pub struct ProjectStore {
    file: PathBuf,
}

impl ProjectStore {
    pub fn new(home: &AgentHome) -> Self {
        Self {
            file: home.root().join("projects.json"),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    fn ssh_state_root(&self) -> PathBuf {
        self.file.with_file_name("ssh-projects")
    }

    /// SSH threads keep their local state here. A missing project record
    /// must never make a remote thread open on the desktop filesystem.
    pub fn is_ssh_state_path(&self, path: &Path) -> bool {
        let root = self.ssh_state_root();
        let root = root.canonicalize().unwrap_or(root);
        path.starts_with(root)
    }

    /// Hold this lock across the entire read-modify-write operation.
    fn lock(&self) -> Result<fs::File> {
        let path = self.file.with_extension("json.lock");
        let parent = path.parent().context("projects path has no parent")?;
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let file = options
            .open(&path)
            .with_context(|| format!("opening project lock {}", path.display()))?;
        file.lock()
            .with_context(|| format!("locking projects {}", self.file.display()))?;
        Ok(file)
    }

    fn read(&self) -> ProjectsFile {
        let mut parsed: ProjectsFile = std::fs::read_to_string(&self.file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let mut seen = std::collections::HashSet::new();
        parsed
            .projects
            .retain(|record| record.path.is_absolute() && seen.insert(record.path.clone()));
        parsed
            .threads
            .retain(|_, flags| *flags != ThreadFlags::default());
        parsed
    }

    fn write(&self, file: &ProjectsFile) -> Result<()> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(file)? + "\n";
        let tmp = self.file.with_extension("json.tmp");
        std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &self.file)
            .with_context(|| format!("writing {}", self.file.display()))?;
        Ok(())
    }

    /// The saved projects. A missing or malformed file is an empty list;
    /// duplicate and relative entries are dropped.
    pub fn load(&self) -> Vec<Project> {
        self.read().visible()
    }

    /// Resolve only visible local registrations, never every historical
    /// directory. Keep a missing or replaced folder removable by path without
    /// exposing its predecessor's settings to the workspace.
    pub fn catalog(&self) -> ProjectCatalog {
        let file = self.read();
        let known: std::collections::HashMap<_, _> = file
            .identities
            .iter()
            .map(|saved| (saved.id.as_str(), saved))
            .collect();
        let mut identities = std::collections::HashMap::new();
        let rows = file
            .projects
            .into_iter()
            .filter(|r| !r.hidden)
            .map(|record| {
                if record.ssh.is_none() && !record.identity.is_empty() {
                    let Some(saved) = known
                        .get(record.identity.as_str())
                        .filter(|saved| saved.path == record.path && saved.current())
                    else {
                        return Project::new(record.path);
                    };
                    identities.insert(record.path.clone(), saved.id.clone());
                }
                to_project(record)
            })
            .collect();
        ProjectCatalog { rows, identities }
    }

    /// A stable, opaque id for a local project directory.  The association is
    /// kept in the agent home, never in the project itself.  On platforms
    /// with a durable directory object identity, a project is recovered after
    /// a verified rename only when its old path no longer exists; otherwise a
    /// new association is made rather than guessing.
    pub fn identity(&self, dir: &Path) -> Result<String> {
        let _lock = self.lock()?;
        let dir = canonical(dir)?;
        let mut file = self.read();
        if let Some(saved) = file
            .identities
            .iter()
            .find(|s| s.path == dir && s.marker == directory_marker(&dir))
        {
            return Ok(saved.id.clone());
        }
        // Automatic journal updates must not replace damaged user settings.
        if self.file.exists() {
            serde_json::from_slice::<ProjectsFile>(&std::fs::read(&self.file)?)?;
        }
        let identity = ensure_identity(&mut file, &dir);
        self.write(&file)?;
        Ok(identity)
    }

    /// Resolve a visible local registration, assigning an identity only to a
    /// legacy record. An existing identity is never rebound here.
    pub fn registered_project_identity(&self, dir: &Path) -> Result<Option<String>> {
        let _lock = self.lock()?;
        let dir = canonical(dir)?;
        let mut file: ProjectsFile = serde_json::from_slice(&std::fs::read(&self.file)?)?;
        let Some(record) = file
            .projects
            .iter()
            .find(|record| record.path == dir && !record.hidden && record.ssh.is_none())
        else {
            return Ok(None);
        };
        if !record.identity.is_empty() {
            return Ok(file
                .identities
                .iter()
                .find(|saved| saved.id == record.identity && saved.path == dir && saved.current())
                .map(|saved| saved.id.clone()));
        }
        let identity = ensure_identity(&mut file, &dir);
        self.write(&file)?;
        Ok(Some(identity))
    }

    /// Resolve an id previously returned by [`Self::identity`] to its current
    /// path.  This is used by durable local state such as activity records.
    pub fn identity_paths(&self) -> std::collections::HashMap<String, PathBuf> {
        self.read()
            .identities
            .into_iter()
            .filter(|saved| saved.current())
            .map(|saved| (saved.id, saved.path))
            .collect()
    }

    /// The project at `dir` (exact canonical match).
    pub fn project(&self, dir: &Path) -> Option<Project> {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let file = self.read();
        let record = file
            .projects
            .into_iter()
            .find(|r| !r.hidden && r.path == dir)?;
        if record.ssh.is_none()
            && !record.identity.is_empty()
            && !file
                .identities
                .iter()
                .any(|saved| saved.id == record.identity && saved.path == dir && saved.current())
        {
            return None;
        }
        Some(to_project(record))
    }

    /// Add `dir` (canonicalized) at the end of the list unless it is
    /// already there. Returns the new list.
    pub fn add(&self, dir: &Path) -> Result<Vec<Project>> {
        let _lock = self.lock()?;
        let dir = canonical(dir)?;
        let mut file = self.read();
        let identity = ensure_identity(&mut file, &dir);
        if !file.projects.iter().any(|p| p.path == dir && !p.hidden) {
            anyhow::ensure!(
                !self.is_ssh_state_path(&dir),
                "Select the SSH project from the sidebar"
            );
            if let Some(record) = file.projects.iter_mut().find(|p| p.path == dir) {
                record.hidden = false;
            } else {
                file.projects.push(ProjectRecord {
                    path: dir,
                    identity,
                    ssh: None,
                    hidden: false,
                    name: String::new(),
                    instructions: String::new(),
                    files: Vec::new(),
                    subagents: Vec::new(),
                });
            }
        }
        // `ensure_identity` may have reconciled a verified move even when
        // the project was already visible, so this write must not be skipped.
        self.write(&file)?;
        Ok(file.visible())
    }

    /// Take `dir` out of the list (its sessions are kept). Returns the new
    /// list.
    pub fn remove(&self, dir: &Path) -> Result<Vec<Project>> {
        let _lock = self.lock()?;
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let mut file = self.read();
        if let Some(index) = file
            .projects
            .iter()
            .position(|p| p.path == dir && !p.hidden)
        {
            if file.projects[index].ssh.is_some() {
                file.projects[index].hidden = true;
            } else {
                file.projects.remove(index);
            }
            self.write(&file)?;
        }
        Ok(file.visible())
    }

    /// Hide only the reviewed SSH registration, never a newly retargeted workspace.
    pub fn remove_registered_ssh(&self, dir: &Path, expected: &SshProject) -> Result<bool> {
        let _lock = self.lock()?;
        let mut file: ProjectsFile = serde_json::from_slice(&std::fs::read(&self.file)?)?;
        let Some(row) = file
            .projects
            .iter_mut()
            .find(|p| !p.hidden && p.path == dir && p.ssh.as_ref() == Some(expected))
        else {
            return Ok(false);
        };
        row.hidden = true;
        self.write(&file)?;
        Ok(true)
    }

    /// Remove a visible local registration only while its identity still matches.
    pub fn remove_registered_project(&self, dir: &Path, expected: &str) -> Result<bool> {
        let _lock = self.lock()?;
        let dir = canonical(dir)?;
        let mut file: ProjectsFile = serde_json::from_slice(&std::fs::read(&self.file)?)?;
        let Some(index) = file
            .projects
            .iter()
            .position(|p| p.path == dir && !p.hidden && p.ssh.is_none() && p.identity == expected)
        else {
            return Ok(false);
        };
        if !file
            .identities
            .iter()
            .any(|saved| saved.id == expected && saved.path == dir && saved.current())
        {
            return Ok(false);
        }
        file.projects[index].hidden = true;
        self.write(&file)?;
        Ok(true)
    }

    /// Set the name, instructions and reference files of project `dir`
    /// (added to the list when missing). A blank name or the folder's own
    /// name means the folder name; blank file entries are dropped. Returns
    /// the new list.
    pub fn configure(
        &self,
        dir: &Path,
        name: &str,
        instructions: &str,
        files: Vec<PathBuf>,
        subagents: Vec<ProjectSubagent>,
    ) -> Result<Vec<Project>> {
        self.configure_local(
            dir,
            name,
            instructions,
            files,
            subagents,
            LocalWrite::Configure,
        )
    }

    /// Register a new local project without overwriting another window's configuration.
    pub fn create_local(&self, project: Project) -> Result<Vec<Project>> {
        anyhow::ensure!(
            project.ssh.is_none(),
            "Use SSH settings for remote projects"
        );
        self.configure_local(
            &project.path,
            &project.name,
            &project.instructions,
            project.files,
            project.subagents,
            LocalWrite::Create,
        )
    }

    /// An open settings form cannot recreate a removed project, retarget a reused
    /// path or overwrite a newer edit made in a different window.
    pub fn edit_local(
        &self,
        expected: &Project,
        identity: &str,
        project: Project,
    ) -> Result<Vec<Project>> {
        anyhow::ensure!(
            project.ssh.is_none() && expected.ssh.is_none() && project.path == expected.path,
            "Project folder changed"
        );
        self.configure_local(
            &project.path,
            &project.name,
            &project.instructions,
            project.files,
            project.subagents,
            LocalWrite::Edit(expected, identity),
        )
    }

    fn configure_local(
        &self,
        dir: &Path,
        name: &str,
        instructions: &str,
        files: Vec<PathBuf>,
        subagents: Vec<ProjectSubagent>,
        write: LocalWrite<'_>,
    ) -> Result<Vec<Project>> {
        let _lock = self.lock()?;
        let dir = canonical(dir)?;
        anyhow::ensure!(
            !self.is_ssh_state_path(&dir),
            "Configure this folder from its SSH project settings"
        );
        let mut file: ProjectsFile = match std::fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ProjectsFile::default(),
            Err(e) => return Err(e.into()),
        };
        if matches!(write, LocalWrite::Create)
            && let Some(saved) = file.projects.iter().find(|p| p.path == dir)
        {
            anyhow::bail!(if saved.hidden {
                "Use Open folder to restore this project's saved settings."
            } else {
                "This folder is already a project. Open its settings to make changes."
            });
        }

        if let LocalWrite::Edit(expected, identity) = write {
            let record = file
                .projects
                .iter()
                .find(|p| !p.hidden && p.path == dir)
                .context("Project was removed. Reopen project settings.")?;
            anyhow::ensure!(
                to_project(record.clone()) == *expected
                    && !identity.is_empty()
                    && record.identity == identity
                    && file
                        .identities
                        .iter()
                        .any(|saved| saved.id == identity && saved.path == dir && saved.current()),
                "Project changed. Reopen project settings."
            );
        }
        let identity = ensure_identity(&mut file, &dir);
        let files: Vec<PathBuf> = files
            .into_iter()
            .filter(|f| !f.as_os_str().is_empty())
            .fold(Vec::new(), |mut out, f| {
                if !out.contains(&f) {
                    out.push(f);
                }
                out
            });
        let instructions = instructions.trim().to_string();
        let subagents = normalize_subagents(subagents);
        let name = name.trim();
        let name = if name == project_name(&dir) {
            String::new()
        } else {
            name.to_string()
        };
        match file.projects.iter_mut().find(|p| p.path == dir) {
            Some(record) => {
                if record.identity.is_empty() {
                    record.identity = identity;
                }
                record.name = name;
                record.instructions = instructions;
                record.files = files;
                record.subagents = subagents;
            }
            None => file.projects.push(ProjectRecord {
                path: dir,
                identity,
                ssh: None,
                hidden: false,
                name,
                instructions,
                files,
                subagents,
            }),
        }
        self.write(&file)?;
        Ok(file.visible())
    }

    /// Add an SSH project or restore it after removal. The local directory
    /// holds state and identifies its threads.
    pub fn configure_ssh(
        &self,
        config: SshConfig,
        folder: String,
        name: &str,
        instructions: &str,
        subagents: Vec<ProjectSubagent>,
    ) -> Result<Vec<Project>> {
        let remote = SshProject { config, folder };
        remote.validate()?;
        let subagents = normalize_subagents(subagents);
        let _lock = self.lock()?;
        let mut file = self.read();
        if let Some(record) = file
            .projects
            .iter_mut()
            .find(|p| same_ssh_target(p, &remote))
        {
            anyhow::ensure!(record.hidden, "This SSH folder is already a project");
            record.hidden = false;
            set_ssh_record(record, remote, name, instructions, subagents);
        } else {
            let key = serde_json::to_vec(&(
                remote.config.host.to_ascii_lowercase(),
                remote.config.port,
                &remote.config.user,
                &remote.folder,
            ))?;
            let root = self.ssh_state_root();
            let base = format!("{:x}", Sha256::digest(key));
            let mut path = root.join(&base);
            // A project's connection can change without moving its recorded threads.
            // If that project still holds this directory, allocate a different one.
            let mut suffix = 1;
            while file.projects.iter().any(|record| {
                record.path == path || path.canonicalize().is_ok_and(|p| p == record.path)
            }) {
                path = root.join(format!("{base}-{suffix}"));
                suffix += 1;
            }
            fs::create_dir_all(&path)?;
            let mut record = ProjectRecord {
                path: canonical(&path)?,
                identity: String::new(),
                ssh: None,
                hidden: false,
                name: String::new(),
                instructions: String::new(),
                files: Vec::new(),
                subagents: Vec::new(),
            };
            set_ssh_record(&mut record, remote, name, instructions, subagents);
            file.projects.push(record);
        }
        self.write(&file)?;
        Ok(file.visible())
    }

    pub fn update_ssh(
        &self,
        path: &Path,
        config: SshConfig,
        folder: String,
        name: &str,
        instructions: &str,
        subagents: Vec<ProjectSubagent>,
    ) -> Result<Vec<Project>> {
        let remote = SshProject { config, folder };
        remote.validate()?;
        let subagents = normalize_subagents(subagents);
        let _lock = self.lock()?;
        let mut file = self.read();
        anyhow::ensure!(
            !file
                .projects
                .iter()
                .any(|p| p.path != path && same_ssh_target(p, &remote)),
            "This SSH folder is already a project"
        );
        let record = file
            .projects
            .iter_mut()
            .find(|record| record.path == path && record.ssh.is_some() && !record.hidden)
            .context("SSH project could not be found")?;
        set_ssh_record(record, remote, name, instructions, subagents);
        self.write(&file)?;
        Ok(file.visible())
    }

    /// Pinned/archived flags by session id (threads without flags are
    /// absent).
    pub fn thread_flags(&self) -> BTreeMap<String, ThreadFlags> {
        self.read().threads
    }

    /// Claim legacy flags only for sessions known to belong to this project.
    /// Once claimed, identical IDs in other projects have independent state.
    pub fn project_thread_flags(
        &self,
        project: &str,
        ids: &[String],
    ) -> Result<BTreeMap<String, ThreadFlags>> {
        let _lock = self.lock()?;
        let mut file = self.read();
        let mut changed = false;
        for id in ids {
            if let Some(flags) = file.threads.remove(id) {
                file.project_threads
                    .entry(project.into())
                    .or_default()
                    .entry(id.clone())
                    .or_insert(flags);
                changed = true;
            }
        }
        if changed {
            self.write(&file)?;
        }
        Ok(file.project_threads.remove(project).unwrap_or_default())
    }

    pub fn update_project_thread(
        &self,
        project: &str,
        id: &str,
        change: impl FnOnce(&mut ThreadFlags),
    ) -> Result<()> {
        let _lock = self.lock()?;
        let mut file = self.read();
        let legacy = file.threads.remove(id).unwrap_or_default();
        let threads = file.project_threads.entry(project.into()).or_default();
        let mut flags = threads.get(id).copied().unwrap_or(legacy);
        change(&mut flags);
        if flags == ThreadFlags::default() {
            threads.remove(id);
        } else {
            threads.insert(id.into(), flags);
        }
        self.write(&file)
    }

    pub fn move_project_thread_flags(&self, from: &str, to: &str, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut file = self.read();
        let flags = file
            .project_threads
            .get_mut(from)
            .and_then(|m| m.remove(id))
            .or_else(|| file.threads.remove(id))
            .unwrap_or_default();
        if let Some(target) = file.project_threads.get_mut(to) {
            target.remove(id);
        }
        if flags != ThreadFlags::default() {
            file.project_threads
                .entry(to.into())
                .or_default()
                .insert(id.into(), flags);
        }
        self.write(&file)
    }

    /// Change the flags of thread `id` (default flags remove the entry).
    pub fn update_thread(&self, id: &str, change: impl FnOnce(&mut ThreadFlags)) -> Result<()> {
        let _lock = self.lock()?;
        let mut file = self.read();
        let mut flags = file.threads.get(id).copied().unwrap_or_default();
        change(&mut flags);
        if flags == ThreadFlags::default() {
            file.threads.remove(id);
        } else {
            file.threads.insert(id.to_string(), flags);
        }
        self.write(&file)
    }
}

fn ensure_identity(file: &mut ProjectsFile, path: &Path) -> String {
    let marker = directory_marker(path);

    if let Some(index) = file
        .projects
        .iter()
        .position(|record| record.ssh.is_none() && record.path == path)
    {
        let old_identity = file.projects[index].identity.clone();
        let replaced = !old_identity.is_empty()
            && marker.is_some()
            && file
                .identities
                .iter()
                .find(|saved| saved.id == old_identity)
                .and_then(|saved| saved.marker.as_ref())
                .is_some_and(|old_marker| Some(old_marker) != marker.as_ref());
        if replaced {
            // The path has been reused by another directory. Keeping its
            // sidebar record would leak the former project's configuration.
            file.projects.remove(index);
        } else {
            let record = &mut file.projects[index];
            if record.identity.is_empty() {
                record.identity = new_project_identity();
            }
            let id = record.identity.clone();
            upsert_identity(file, path, &id, marker);
            return id;
        }
    }
    if let Some(saved) = file
        .identities
        .iter()
        .find(|saved| saved.path == path && saved.marker == marker)
    {
        return saved.id.clone();
    }

    // Never use a name, contents, or an approximate timestamp as move proof.
    // A marker combines object identity and birth time; without one the
    // portable fallback is a new local association.
    if let Some(marker) = marker.as_deref() {
        let matches: Vec<usize> = file
            .identities
            .iter()
            .enumerate()
            .filter_map(|(index, saved)| (saved.marker.as_deref() == Some(marker)).then_some(index))
            .collect();
        if matches.len() == 1 {
            let index = matches[0];
            let old_path = file.identities[index].path.clone();
            if matches!(old_path.try_exists(), Ok(false)) {
                let id = file.identities[index].id.clone();
                // Do not move a configured project if it is still live, and
                // do not merge with a project which already owns the new path.
                let records: Vec<usize> = file
                    .projects
                    .iter()
                    .enumerate()
                    .filter_map(|(i, record)| {
                        (record.ssh.is_none() && record.identity == id).then_some(i)
                    })
                    .collect();
                if records.len() <= 1
                    && !file.projects.iter().any(|record| {
                        record.ssh.is_none() && record.path == path && record.identity != id
                    })
                    && records.iter().all(|&i| file.projects[i].path == old_path)
                {
                    file.identities[index].path = path.to_path_buf();
                    if let Some(&record) = records.first() {
                        file.projects[record].path = path.to_path_buf();
                    }
                    return id;
                }
            }
        }
    }

    let id = new_project_identity();
    file.identities.push(ProjectIdentity {
        path: path.to_path_buf(),
        id: id.clone(),
        marker,
    });
    id
}

fn upsert_identity(file: &mut ProjectsFile, path: &Path, id: &str, marker: Option<String>) {
    if let Some(saved) = file.identities.iter_mut().find(|saved| saved.id == id) {
        saved.path = path.to_path_buf();
        saved.marker = marker;
    } else {
        file.identities.push(ProjectIdentity {
            path: path.to_path_buf(),
            id: id.to_owned(),
            marker,
        });
    }
}

fn new_project_identity() -> String {
    format!("project-{:032x}", rand::random::<u128>())
}

/// Bind an open filesystem operation to this canonical folder and its
/// current incarnation. Durable project identities can separately follow moves.
pub(crate) fn incarnation_key(cwd: &Path) -> String {
    let mut hash = Sha256::new();
    hash.update(cwd.as_os_str().as_encoded_bytes());
    hash.update([0]);
    if let Some(marker) = directory_marker(cwd) {
        hash.update(marker);
    }
    format!("{:x}", hash.finalize())
}

#[cfg(unix)]
pub(crate) fn directory_marker(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_dir() {
        return None;
    }
    let birth = metadata
        .created()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "unix:{:x}:{:x}:{}:{:09}",
        metadata.dev(),
        metadata.ino(),
        birth.as_secs(),
        birth.subsec_nanos()
    ))
}

#[cfg(not(unix))]
pub(crate) fn directory_marker(_path: &Path) -> Option<String> {
    // `std` has no cross-platform directory object id here.  Refusing to
    // recover a move is safer than confusing two unrelated directories.
    None
}

fn to_project(record: ProjectRecord) -> Project {
    Project {
        name: if record.name.is_empty() {
            record.ssh.as_ref().map_or_else(
                || project_name(&record.path),
                |remote| ssh_project_name(&remote.folder),
            )
        } else {
            record.name
        },
        path: record.path,
        ssh: record.ssh,
        instructions: record.instructions,
        files: record.files,
        subagents: record.subagents,
    }
}

fn ssh_project_name(folder: &str) -> String {
    let name = folder
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        "/".into()
    } else {
        name.into()
    }
}

fn same_ssh_target(record: &ProjectRecord, remote: &SshProject) -> bool {
    record.ssh.as_ref().is_some_and(|saved| {
        saved.config.host.eq_ignore_ascii_case(&remote.config.host)
            && saved.config.port == remote.config.port
            && saved.config.user == remote.config.user
            && saved.folder == remote.folder
    })
}

fn set_ssh_record(
    record: &mut ProjectRecord,
    remote: SshProject,
    name: &str,
    instructions: &str,
    subagents: Vec<ProjectSubagent>,
) {
    record.name = name.trim().to_string();
    record.instructions = instructions.trim().to_string();
    record.files.clear();
    record.subagents = normalize_subagents(subagents);
    record.ssh = Some(remote);
}

/// Drop blank pairs, trim fields, and keep one entry per name (later wins).
pub fn normalize_subagents(subagents: Vec<ProjectSubagent>) -> Vec<ProjectSubagent> {
    let mut out: Vec<ProjectSubagent> = Vec::new();
    for item in subagents {
        let name = item.name.trim();
        let model = item.model.trim();
        if name.is_empty() || model.is_empty() {
            continue;
        }
        if let Some(existing) = out.iter_mut().find(|saved| saved.name == name) {
            existing.model = model.to_string();
        } else {
            out.push(ProjectSubagent {
                name: name.to_string(),
                model: model.to_string(),
            });
        }
    }
    out
}

fn canonical(dir: &Path) -> Result<PathBuf> {
    let path = dir
        .canonicalize()
        .with_context(|| format!("{} not found", dir.display()))?;
    anyhow::ensure!(path.is_dir(), "{} is not a directory", path.display());
    Ok(path)
}

/// What a project adds to the system prompt of its threads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectContext {
    /// The project's instructions (none when blank).
    pub instructions: Option<String>,
    /// Readable reference files, cut to [`PROJECT_FILE_MAX_BYTES`].
    pub files: Vec<ContextFile>,
    /// Files that could not be added, with the reason.
    pub problems: Vec<String>,
}

impl ProjectContext {
    /// The `# Project Instructions` section appended to the system prompt.
    pub fn instructions_section(&self) -> Option<String> {
        self.instructions
            .as_ref()
            .map(|text| format!("# Project Instructions\n\n{text}"))
    }
}

/// Subagent name/model pairs configured for the project at `cwd`.
pub fn project_subagents(home: &AgentHome, cwd: &Path) -> Vec<ProjectSubagent> {
    ProjectStore::new(home)
        .project(cwd)
        .map(|project| project.subagents)
        .unwrap_or_default()
}

/// Instructions and files of the project at `cwd` (empty when `cwd` is not
/// a project).
pub fn project_context(home: &AgentHome, cwd: &Path) -> ProjectContext {
    let Some(project) = ProjectStore::new(home).project(cwd) else {
        return ProjectContext::default();
    };
    let mut out = ProjectContext {
        instructions: Some(project.instructions.clone()).filter(|t| !t.trim().is_empty()),
        ..Default::default()
    };
    if project.ssh.is_some() {
        return out;
    }
    for file in &project.files {
        let path = project.resolve(file);
        match read_project_file(&path) {
            Ok(content) => out.files.push(ContextFile { path, content }),
            Err(reason) => out.problems.push(format!("{}: {reason}", path.display())),
        }
    }
    out
}

fn read_project_file(path: &Path) -> std::result::Result<String, String> {
    if !path.is_file() {
        return Err("not found".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let total = bytes.len();
    let mut text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => return Err("not a text file".into()),
    };
    if total > PROJECT_FILE_MAX_BYTES {
        let cut = crate::util::floor_char_boundary(&text, PROJECT_FILE_MAX_BYTES);
        text.truncate(cut);
        text.push_str(&format!(
            "\n\n[File truncated: showing {cut} of {total} bytes.]"
        ));
    }
    Ok(text)
}

/// Set the name of the session at `path` without opening a conversation
/// (empty clears it).
pub fn rename_session_file(path: &Path, name: &str) -> Result<()> {
    let mut session = Session::open(path)?;
    session.append_session_info(name)?;
    Ok(())
}

/// The session directory `cwd`'s settings select (`session_dir_override` is
/// `--session-dir`).
pub fn project_session_dir(
    home: &AgentHome,
    cwd: &Path,
    session_dir_override: Option<&Path>,
) -> PathBuf {
    if ProjectStore::new(home).is_ssh_state_path(cwd) {
        return cwd.join("sessions");
    }
    let settings = LayeredSettings::load(home, cwd).effective();
    session::resolve_session_dir(session_dir_override, &settings, home, cwd)
}

/// Move the session file at `path` to project `target_cwd`: its header's
/// `cwd` is rewritten and the file goes to that folder's session directory
/// under the same name (the same file when both folders share one session
/// directory, the default). Returns the new path.
pub fn move_session(
    home: &AgentHome,
    path: &Path,
    target_cwd: &Path,
    session_dir_override: Option<&Path>,
) -> Result<PathBuf> {
    let target_cwd = canonical(target_cwd)?;
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let (first, rest) = text.split_once('\n').unwrap_or((text.as_str(), ""));
    let mut header: Value =
        serde_json::from_str(first).with_context(|| format!("{}: bad header", path.display()))?;
    if header.get("type").and_then(Value::as_str) != Some("session") {
        bail!("{} is not a session file", path.display());
    }
    if header.get("cwd").and_then(Value::as_str) == Some(&*target_cwd.to_string_lossy()) {
        return Ok(path.to_path_buf());
    }
    let store = ProjectStore::new(home);
    anyhow::ensure!(
        !store.is_ssh_state_path(&target_cwd)
            && !header["cwd"]
                .as_str()
                .is_some_and(|cwd| store.is_ssh_state_path(Path::new(cwd))),
        "SSH threads stay in their original project"
    );
    header["cwd"] = Value::String(target_cwd.to_string_lossy().into_owned());
    let dir = project_session_dir(home, &target_cwd, session_dir_override);
    let name = path
        .file_name()
        .with_context(|| format!("{} has no file name", path.display()))?;
    let target = dir.join(name);
    if target.exists() && target != path {
        bail!("{} already exists", target.display());
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let moved = format!("{}\n{rest}", serde_json::to_string(&header)?);
    let tmp = target.with_extension("jsonl.tmp");
    std::fs::write(&tmp, moved).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &target).with_context(|| format!("writing {}", target.display()))?;
    if target != path {
        std::fs::remove_file(path).with_context(|| format!("removing {}", path.display()))?;
    }
    Ok(target)
}

/// Threads of a project folder that has no engine yet: the sessions
/// recorded for `cwd`, most recent first, from the session directory that
/// folder's settings select (`session_dir_override` is `--session-dir`).
pub fn project_sessions(
    home: &AgentHome,
    cwd: &Path,
    session_dir_override: Option<&Path>,
) -> Vec<SessionSummary> {
    let dir = project_session_dir(home, cwd, session_dir_override);
    session::list_sessions(&dir, Some(cwd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarded_project_removal_preserves_sessions_and_rejects_stale_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let store = ProjectStore::new(&home);
        let project = tmp.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        store.add(&project).unwrap();
        store
            .configure(&project, "Named", "Keep instructions", vec![], vec![])
            .unwrap();
        let identity = store
            .registered_project_identity(&project)
            .unwrap()
            .unwrap();
        let session = tmp.path().join("session.jsonl");
        std::fs::write(&session, "preserve").unwrap();
        assert!(!store.remove_registered_project(&project, "stale").unwrap());
        assert_eq!(
            store.registered_project_identity(&project).unwrap(),
            Some(identity.clone())
        );
        assert!(
            store
                .remove_registered_project(&project, &identity)
                .unwrap()
        );
        assert!(store.catalog().rows.is_empty());
        assert_eq!(std::fs::read_to_string(session).unwrap(), "preserve");
        store.add(&project).unwrap();
        let restored = store.project(&project).unwrap();
        assert_eq!(restored.name, "Named");
        assert_eq!(restored.instructions, "Keep instructions");
        assert_eq!(
            store.registered_project_identity(&project).unwrap(),
            Some(identity)
        );
    }

    #[test]
    fn registered_legacy_identity_does_not_rebind_invalid_records() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path());
        let store = ProjectStore::new(&home);
        let legacy = tmp.path().join("legacy");
        let invalid = tmp.path().join("invalid");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&invalid).unwrap();
        std::fs::write(
            store.file(),
            serde_json::json!({"projects": [
            {"path": legacy}, {"path": invalid, "identity": "missing"}
        ], "threads": {"old": {"archived": true}}})
            .to_string(),
        )
        .unwrap();
        let identity = store.registered_project_identity(&legacy).unwrap().unwrap();
        assert_eq!(
            store.registered_project_identity(&legacy).unwrap(),
            Some(identity.clone())
        );
        assert!(
            store
                .project_thread_flags(&identity, &["old".into()])
                .unwrap()["old"]
                .archived
        );
        assert_eq!(store.registered_project_identity(&invalid).unwrap(), None);
        assert!(!store.catalog().identities.contains_key(&invalid));
    }

    #[test]
    fn project_thread_flags_are_independent_and_follow_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path());
        let store = ProjectStore::new(&home);
        store.update_thread("legacy", |f| f.pinned = true).unwrap();
        let ids = vec!["legacy".to_string()];
        assert!(store.project_thread_flags("a", &ids).unwrap()["legacy"].pinned);
        assert!(
            !store
                .project_thread_flags("b", &ids)
                .unwrap()
                .contains_key("legacy")
        );
        store
            .update_project_thread("b", "legacy", |f| f.archived = true)
            .unwrap();
        assert!(store.project_thread_flags("a", &[]).unwrap()["legacy"].pinned);
        assert!(store.project_thread_flags("b", &[]).unwrap()["legacy"].archived);
        store.move_project_thread_flags("a", "c", "legacy").unwrap();
        assert!(
            !store
                .project_thread_flags("a", &[])
                .unwrap()
                .contains_key("legacy")
        );
        assert!(store.project_thread_flags("c", &[]).unwrap()["legacy"].pinned);
        assert!(store.project_thread_flags("b", &[]).unwrap()["legacy"].archived);
    }

    #[test]
    fn project_creation_preserves_existing_and_hidden_instructions() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let store = ProjectStore::new(&home);
        let dir = tmp.path().join("drafts");
        std::fs::create_dir(&dir).unwrap();
        let mut first = Project::new(dir.clone());
        first.instructions = "Keep my chapter headings.".into();
        store.create_local(first).unwrap();
        let original = store.project(&dir).unwrap();
        let mut changed = original.clone();
        changed.name = "Reading room".into();
        let identity = store.registered_project_identity(&dir).unwrap().unwrap();
        assert!(
            store
                .edit_local(&original, "replaced", changed.clone())
                .is_err()
        );
        store
            .edit_local(&original, &identity, changed.clone())
            .unwrap();
        assert!(
            store
                .edit_local(&original, &identity, original.clone())
                .is_err()
        );
        let alias = dir.join("..").join("drafts");
        assert!(store.create_local(Project::new(alias.clone())).is_err());
        let id = store.identity(&dir).unwrap();
        assert!(store.remove_registered_project(&dir, &id).unwrap());
        assert!(
            store
                .edit_local(&changed, &identity, changed.clone())
                .is_err()
        );
        assert!(store.create_local(Project::new(alias)).is_err());
        assert_eq!(
            store.add(&dir).unwrap()[0].instructions,
            "Keep my chapter headings."
        );
    }

    #[test]
    fn add_remove_and_reload() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let a = tmp.path().join("alpha");
        let b = tmp.path().join("beta");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let store = ProjectStore::new(&home);
        assert!(store.load().is_empty());

        store.add(&a).unwrap();
        store.add(&b).unwrap();
        // Re-adding (also through a non-canonical path) keeps one entry.
        let list = store.add(&a.join("..").join("alpha")).unwrap();
        let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["alpha", "beta"]);
        assert_eq!(store.load(), list);

        let list = store.remove(&a).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, b.canonicalize().unwrap());
        assert!(store.add(&tmp.path().join("missing")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn verified_directory_move_keeps_identity_and_project_options() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let old = tmp.path().join("old");
        let new = tmp.path().join("new");
        std::fs::create_dir(&old).unwrap();
        // Some Unix filesystems do not expose a directory birth time. Those
        // deliberately use the safe, non-recovering fallback.
        if directory_marker(&old).is_none() {
            return;
        }
        let store = ProjectStore::new(&home);
        store
            .configure(&old, "Renamed", "Keep this", vec![], vec![])
            .unwrap();
        let identity = store.identity(&old).unwrap();

        std::fs::rename(&old, &new).unwrap();
        assert_eq!(store.identity(&new).unwrap(), identity);
        let project = store.project(&new).unwrap();
        assert_eq!(project.name, "Renamed");
        assert_eq!(project.instructions, "Keep this");
        assert!(store.project(&tmp.path().join("old")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn replacement_at_the_same_path_gets_a_new_identity_and_no_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let path = tmp.path().join("project");
        std::fs::create_dir(&path).unwrap();
        if directory_marker(&path).is_none() {
            return;
        }
        let store = ProjectStore::new(&home);
        store
            .configure(&path, "Former project", "Do not transfer", vec![], vec![])
            .unwrap();
        let former = store.identity(&path).unwrap();

        std::fs::remove_dir(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        // No call to identity() or add() has repaired the registration yet.
        assert!(project_context(&home, &path).instructions.is_none());
        let catalog = store.catalog();
        assert!(catalog.identities.is_empty());
        assert_eq!(catalog.rows[0].name, "project");
        assert!(catalog.rows[0].instructions.is_empty());
        let replacement = store.identity(&path).unwrap();
        assert_ne!(replacement, former);
        assert!(store.project(&path).is_none());
    }

    #[test]
    fn malformed_file_is_empty_and_drops_bad_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path());
        let store = ProjectStore::new(&home);
        std::fs::write(store.file(), "not json").unwrap();
        assert!(store.load().is_empty());
        std::fs::write(
            store.file(),
            r#"{"projects":[{"path":"/x"},{"path":"rel"},{"path":"/x"}]}"#,
        )
        .unwrap();
        let list = store.load();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "x");
    }

    #[test]
    fn lists_sessions_of_another_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let cwd = tmp.path().join("proj");
        std::fs::create_dir_all(&cwd).unwrap();
        let cwd = cwd.canonicalize().unwrap();
        let settings = LayeredSettings::load(&home, &cwd).effective();
        let dir = session::resolve_session_dir(None, &settings, &home, &cwd);
        let mut s = session::Session::create(&dir, &cwd);
        use crate::message::{AgentMessage, AssistantMessage, ContentBlock, Message};
        s.append_message(&AgentMessage::Llm(Message::user_text("hello")))
            .unwrap();
        s.append_message(&AgentMessage::Llm(Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::text("hi")],
            ..Default::default()
        })))
        .unwrap();
        let listed = project_sessions(&home, &cwd, None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].first_message, "hello");
        assert!(project_sessions(&home, &tmp.path().join("other"), None).is_empty());
    }

    fn saved_session(home: &AgentHome, cwd: &Path, text: &str) -> PathBuf {
        use crate::message::{AgentMessage, AssistantMessage, ContentBlock, Message};
        let dir = project_session_dir(home, cwd, None);
        let mut s = Session::create(&dir, cwd);
        s.append_message(&AgentMessage::Llm(Message::user_text(text)))
            .unwrap();
        s.append_message(&AgentMessage::Llm(Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::text("ok")],
            ..Default::default()
        })))
        .unwrap();
        s.path().to_path_buf()
    }

    #[test]
    fn ssh_projects_keep_threads_bound_to_the_saved_host_and_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let store = ProjectStore::new(&home);
        let config = SshConfig {
            host: "builder1.example".into(),
            port: 22,
            user: "developer".into(),
            identity_file: None,
        };
        let folder = "/srv/work/src".to_string();
        let first = store
            .configure_ssh(config.clone(), folder.clone(), "", "Build here", Vec::new())
            .unwrap()
            .remove(0);
        let mut other_host = config.clone();
        other_host.host = "builder2.example".into();
        let second = store
            .configure_ssh(other_host, folder.clone(), "", "", Vec::new())
            .unwrap()
            .remove(1);
        assert_eq!(first.name, "src");
        assert_ne!(first.path, second.path);

        let thread = saved_session(&home, &first.path, "remote work");
        assert_eq!(project_sessions(&home, &first.path, None)[0].path, thread);
        assert!(project_sessions(&home, &second.path, None).is_empty());
        assert!(move_session(&home, &thread, &second.path, None).is_err());

        store.remove(&first.path).unwrap();
        assert!(store.project(&first.path).is_none());
        assert!(store.add(&first.path).is_err());
        store
            .configure_ssh(config, folder, "", "", Vec::new())
            .unwrap();
        assert!(store.project(&first.path).unwrap().ssh.is_some());
        assert_eq!(project_sessions(&home, &first.path, None)[0].path, thread);
    }

    #[test]
    fn context_flags_and_list_edits_keep_each_other() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let a = tmp.path().join("alpha");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(a.join("spec.md"), "the spec").unwrap();
        std::fs::write(a.join("big.txt"), "x".repeat(PROJECT_FILE_MAX_BYTES + 10)).unwrap();
        std::fs::write(a.join("bin.dat"), [0xff, 0xfe, 0x00]).unwrap();
        let store = ProjectStore::new(&home);
        store
            .configure(
                &a,
                "  Alpha app ",
                "  Use British spelling.  ",
                vec![
                    "spec.md".into(),
                    "spec.md".into(),
                    "".into(),
                    "big.txt".into(),
                    "bin.dat".into(),
                    "gone.md".into(),
                ],
                vec![
                    ProjectSubagent {
                        name: " reviewer ".into(),
                        model: " openai/gpt-5 ".into(),
                    },
                    ProjectSubagent {
                        name: "reviewer".into(),
                        model: "anthropic/claude-opus-4-6".into(),
                    },
                    ProjectSubagent {
                        name: "".into(),
                        model: "openai/gpt-5".into(),
                    },
                ],
            )
            .unwrap();
        store.update_thread("t1", |f| f.pinned = true).unwrap();
        store.update_thread("t2", |f| f.archived = true).unwrap();
        // Adding another project keeps context and flags.
        let b = tmp.path().join("beta");
        std::fs::create_dir_all(&b).unwrap();
        store.add(&b).unwrap();
        let project = store.project(&a).unwrap();
        assert_eq!(project.name, "Alpha app");
        assert_eq!(project.instructions, "Use British spelling.");
        assert_eq!(project.files.len(), 4);
        assert_eq!(project.subagents.len(), 1);
        assert_eq!(project.subagents[0].name, "reviewer");
        assert_eq!(project.subagents[0].model, "anthropic/claude-opus-4-6");
        assert_eq!(store.project(&b).unwrap().name, "beta");
        // The folder's own name (or a blank one) clears the custom name.
        store
            .configure(&b, "beta", "", Vec::new(), Vec::new())
            .unwrap();
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(store.file()).unwrap()).unwrap();
        let projects = saved["projects"].as_array().unwrap();
        let alpha_json = projects
            .iter()
            .find(|p| p["path"] == a.canonicalize().unwrap().to_string_lossy().as_ref())
            .unwrap();
        assert_eq!(alpha_json["subagents"][0]["name"], "reviewer");
        assert_eq!(
            alpha_json["subagents"][0]["model"],
            "anthropic/claude-opus-4-6"
        );
        let beta_json = projects
            .iter()
            .find(|p| p["path"] == b.canonicalize().unwrap().to_string_lossy().as_ref())
            .unwrap();
        assert!(beta_json.get("name").is_none());
        assert_eq!(project_subagents(&home, &a), project.subagents);
        let flags = store.thread_flags();
        assert!(flags["t1"].pinned && !flags["t1"].archived);
        assert!(flags["t2"].archived);
        store.update_thread("t1", |f| f.pinned = false).unwrap();
        assert!(!store.thread_flags().contains_key("t1"));

        let ctx = project_context(&home, &a);
        assert_eq!(
            ctx.instructions_section().as_deref(),
            Some("# Project Instructions\n\nUse British spelling.")
        );
        assert_eq!(ctx.files.len(), 2);
        assert_eq!(ctx.files[0].content, "the spec");
        assert!(ctx.files[1].content.ends_with(&format!(
            "[File truncated: showing {PROJECT_FILE_MAX_BYTES} of {} bytes.]",
            PROJECT_FILE_MAX_BYTES + 10
        )));
        assert_eq!(ctx.problems.len(), 2);
        assert!(ctx.problems[0].ends_with("bin.dat: not a text file"));
        assert!(ctx.problems[1].ends_with("gone.md: not found"));
        assert_eq!(project_context(&home, &b), ProjectContext::default());
    }

    #[test]
    fn rename_and_move_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let a = tmp.path().join("alpha");
        let b = tmp.path().join("beta");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let (a, b) = (a.canonicalize().unwrap(), b.canonicalize().unwrap());
        let path = saved_session(&home, &a, "hello");

        rename_session_file(&path, "Renamed").unwrap();
        let listed = project_sessions(&home, &a, None);
        assert_eq!(listed[0].name.as_deref(), Some("Renamed"));

        let moved = move_session(&home, &path, &b, None).unwrap();
        // One shared session directory by default: the file stays put.
        assert_eq!(moved, path);
        assert!(project_sessions(&home, &a, None).is_empty());
        let listed = project_sessions(&home, &b, None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name.as_deref(), Some("Renamed"));
        assert_eq!(listed[0].cwd, b);
        let reopened = Session::open(&moved).unwrap();
        assert_eq!(reopened.cwd(), b.as_path());
        // Moving to where it already is changes nothing.
        assert_eq!(move_session(&home, &moved, &b, None).unwrap(), moved);
        let not_session = tmp.path().join("x.jsonl");
        std::fs::write(&not_session, "{\"type\":\"message\"}\n").unwrap();
        assert!(move_session(&home, &not_session, &a, None).is_err());
    }

    #[test]
    fn concurrent_updates_preserve_both_flags() {
        use std::sync::mpsc;
        use std::thread;
        use std::time::Duration;

        let tmp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(tmp.path().join("home"));
        let first = ProjectStore::new(&home);
        let second = first.clone();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let writer = thread::spawn(move || {
            first
                .update_thread("first", |flags| {
                    flags.pinned = true;
                    entered_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                })
                .unwrap();
        });
        entered_rx.recv().unwrap();
        let other = thread::spawn(move || {
            second
                .update_thread("second", |flags| flags.archived = true)
                .unwrap();
            done_tx.send(()).unwrap();
        });
        // The second read-modify-write must wait for the first lock holder.
        assert!(done_rx.recv_timeout(Duration::from_millis(50)).is_err());
        release_tx.send(()).unwrap();
        writer.join().unwrap();
        other.join().unwrap();
        let flags = ProjectStore::new(&home).thread_flags();
        assert!(flags["first"].pinned);
        assert!(flags["second"].archived);
    }
}
