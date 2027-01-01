//! Durable workflow documents keyed by the stable local project identity.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::{AgentHome, write_json_atomic};
use crate::projects::ProjectStore;

use super::{BindingIssue, Prompt, TextBinding, Workflow, graph::visit_template};

#[derive(Debug, Clone)]
pub struct WorkflowStore {
    pub(super) directory: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRevision([u8; 32]);

#[derive(Debug, Clone)]
pub struct SavedWorkflow {
    pub document: Workflow,
    pub revision: WorkflowRevision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPromptTemplate {
    pub id: String,
    pub revision: String,
    pub body: String,
}

impl SavedPromptTemplate {
    pub fn placeholders(&self) -> Result<BTreeSet<&str>, BindingIssue> {
        let mut names = BTreeSet::new();
        visit_template(&self.body, |_, name| {
            if let Some(name) = name {
                names.insert(name);
            }
            Ok(())
        })?;
        Ok(names)
    }

    pub fn bind(&self, previous: &BTreeMap<String, TextBinding>) -> Result<Prompt, BindingIssue> {
        let tokens = self
            .placeholders()?
            .into_iter()
            .filter_map(|name| previous.get_key_value(name))
            .map(|(name, binding)| (name.clone(), binding.clone()))
            .collect();
        Ok(Prompt::Template {
            template: self.id.clone(),
            revision: self.revision.clone(),
            body: self.body.clone(),
            tokens,
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("workflow {id} changed on disk; reload before saving")]
pub struct WorkflowConflict {
    pub id: String,
}

impl WorkflowStore {
    /// The first open can assign the project identity. Call from a blocking
    /// task when used by a desktop or async runtime.
    pub fn open(home: &AgentHome, project_root: &Path) -> Result<Self> {
        let project_id = ProjectStore::new(home).identity(project_root)?;
        ensure!(valid_id(&project_id), "Invalid workflow project identity");
        Ok(Self {
            directory: home.root().join("workflows").join(project_id),
        })
    }

    pub fn list(&self) -> Result<Vec<String>> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && let Some(name) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.strip_suffix(".json"))
                && valid_id(name)
            {
                ids.push(name.into());
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    pub fn load(&self, id: &str) -> Result<Option<SavedWorkflow>> {
        let path = self.path(id)?;
        read_bytes(&path)?
            .map(|bytes| {
                Ok(SavedWorkflow {
                    document: Workflow::from_json(&bytes)
                        .with_context(|| format!("opening workflow {id}"))?,
                    revision: revision(&bytes),
                })
            })
            .transpose()
    }

    /// No expected revision means create only. An existing document is
    /// replaced only while holding the project lock and after checking the
    /// revision the caller actually read.
    pub fn save(
        &self,
        id: &str,
        expected: Option<&WorkflowRevision>,
        document: &Workflow,
    ) -> Result<WorkflowRevision> {
        let path = self.path(id)?;
        let value = document.to_json()?;
        let _lock = self.lock()?;
        let current = read_bytes(&path)?.map(|bytes| revision(&bytes));
        if current.as_ref() != expected {
            return Err(WorkflowConflict { id: id.into() }.into());
        }
        write_json_atomic(&path, &value, true)?;
        Ok(revision(&fs::read(&path)?))
    }

    pub fn prompt_templates(&self) -> Result<Vec<SavedPromptTemplate>> {
        let path = self.directory.join("templates/library.json");
        read_bytes(&path)?
            .map(|bytes| {
                serde_json::from_slice(&bytes)
                    .context("Opening the project prompt template library")
            })
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub fn save_prompt_template(
        &self,
        template: SavedPromptTemplate,
    ) -> Result<Vec<SavedPromptTemplate>> {
        ensure!(
            valid_id(&template.id),
            "Use a template ID with letters, numbers, hyphens or underscores"
        );
        ensure!(
            template.revision.len() <= 128 && template.revision.split('.').all(valid_id),
            "Use a revision with letters, numbers, periods, hyphens or underscores"
        );
        ensure!(
            !template.body.trim().is_empty() && template.body.len() <= 64 * 1024,
            "Enter a template body of at most 64 KiB"
        );
        template.placeholders()?;
        let _lock = self.lock()?;
        let mut templates = self.prompt_templates()?;
        if let Some(existing) = templates
            .iter()
            .find(|saved| saved.id == template.id && saved.revision == template.revision)
        {
            ensure!(
                existing == &template,
                "This template revision already has a saved body. Enter a new revision."
            );
            return Ok(templates);
        }
        templates.push(template);
        templates.sort_by(|a, b| (&a.id, &a.revision).cmp(&(&b.id, &b.revision)));
        let path = self.directory.join("templates/library.json");
        fs::create_dir_all(self.directory.join("templates"))?;
        write_json_atomic(&path, &serde_json::to_value(&templates)?, true)?;
        Ok(templates)
    }

    fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.directory)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.directory.join(".lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(valid_id(id), "Invalid workflow ID");
        Ok(self.directory.join(format!("{id}.json")))
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn revision(bytes: &[u8]) -> WorkflowRevision {
    WorkflowRevision(Sha256::digest(bytes).into())
}
