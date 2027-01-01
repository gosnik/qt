//! Only a user navigation action may reopen another workspace. Startup
//! restores inert destinations and leaves the requested conversation active.
use super::*;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::{Component, Path},
};

const LIMIT: usize = 64;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(super) struct Saved {
    version: u32,
    owner: String,
    back: Vec<Stop>,
    current: Option<Stop>,
    forward: Vec<Stop>,
}
#[derive(Serialize, Deserialize)]
enum Stop {
    Portfolio,
    Project {
        identity: String,
        session: Option<String>,
        // This path is only for the writer to distinguish an unsaved new
        // thread from a saved one. Never restore a session by path.
        #[serde(skip)]
        check_file: Option<PathBuf>,
        detail: Option<Detail>,
    },
}

pub(super) struct Trail {
    file: PathBuf,
    _lease: File,
    owner: String,
    roots: HashMap<PathBuf, String>,
}

pub(super) fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))
}

impl Stop {
    fn resolve(self, roots: &HashMap<String, PathBuf>, first: &Workspace) -> Option<Page> {
        let Self::Project {
            identity,
            session,
            detail,
            ..
        } = self
        else {
            return Some(Page::Portfolio);
        };
        let root = roots.get(&identity)?.clone();
        if let Some(Detail::Artifact(path) | Detail::Focus(path)) = &detail
            && !relative(path)
        {
            return None;
        }
        let session = match session {
            Some(id) if id.is_empty() || id.len() > 512 => return None,
            Some(id) => id,
            None if root == first.root => first.threads[first.selected].id.clone(),
            None => String::new(),
        };
        Some(match detail {
            Some(d) => Page::Detail(root, session, d),
            None => Page::Thread(root, session),
        })
    }
}

impl Trail {
    pub fn open(
        first: &Workspace,
        projects: &Catalog,
        history: &mut History<Page>,
    ) -> Result<Option<Self>> {
        if first.runtime.options().no_session {
            return Ok(None);
        }
        let Some(owner) = first.identity.clone() else {
            return Ok(None);
        };
        ensure!(
            owner
                .strip_prefix("project-")
                .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())),
            "invalid project identity"
        );
        let home = first.runtime.agent_home();
        let dir = home.root().join("navigation");
        fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{owner}.json"));
        let lease = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(file.with_extension("lock"))?;
        match lease.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
        let mut roots: HashMap<_, _> = projects
            .identities
            .iter()
            .map(|(path, id)| (id.clone(), path.clone()))
            .collect();
        roots.insert(owner.clone(), first.root.clone());
        if file.try_exists()? {
            let mut bytes = Vec::new();
            File::open(&file)?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= MAX_BYTES, "navigation data too large");
            let saved: Saved = serde_json::from_slice(&bytes)?;
            ensure!(
                saved.version == 1
                    && saved.owner == owner
                    && saved.back.len() <= LIMIT
                    && saved.forward.len() <= LIMIT,
                "invalid navigation history"
            );
            let current = history.current().clone();
            let restore = |items: Vec<Stop>| {
                items
                    .into_iter()
                    .filter_map(|s| s.resolve(&roots, first))
                    .collect::<Vec<_>>()
            };
            let mut back = restore(saved.back);
            if let Some(previous) = saved.current.and_then(|s| s.resolve(&roots, first))
                && previous != current
                && back.last() != Some(&previous)
            {
                back.push(previous);
            }
            while back.last() == Some(&current) {
                back.pop();
            }
            *history = History::restore(current, back, restore(saved.forward));
        }
        Ok(Some(Self {
            file,
            _lease: lease,
            owner,
            roots: roots.into_iter().map(|(k, v)| (v, k)).collect(),
        }))
    }

    // Pages are path-based in memory. Discard stops bound to a previous
    // incarnation *before* a newly opened workspace can claim the same path.
    pub fn prune_replaced(&self, projects: &Catalog, history: &mut History<Page>) {
        let (back, forward) = history.stacks();
        let stale: Vec<_> = back
            .iter()
            .chain(forward)
            .filter(|page| {
                let root = match page {
                    Page::Portfolio => return false,
                    Page::Detail(root, ..) | Page::Thread(root, _) => root,
                };
                self.roots
                    .get(root)
                    .is_some_and(|old| !projects.matches_workspace(root, Some(old)))
            })
            .cloned()
            .collect();
        for page in stale {
            history.remove(&page);
        }
    }

    pub fn refresh(&mut self, projects: &Catalog) {
        self.roots.extend(projects.identities.clone());
    }

    pub fn expected(&self, path: &Path) -> Option<String> {
        self.roots.get(path).cloned()
    }

    pub fn save(&self, history: &History<Page>, work: &[Workspace], writer: &mpsc::Sender<Write>) {
        let stop = |page: &Page| -> Option<Stop> {
            let (root, id, detail) = match page {
                Page::Portfolio => return Some(Stop::Portfolio),
                Page::Thread(root, id) => (root, id, None),
                Page::Detail(root, id, d) => (root, id, Some(d.clone())),
            };
            let workspace = work.iter().find(|w| w.root == *root);
            let identity = match workspace {
                Some(w) => w.identity.clone()?,
                None => self.expected(root)?,
            };
            let check_file = workspace
                .filter(|w| !w.saved.iter().any(|row| row.id == *id))
                .and_then(|w| w.threads.iter().find(|t| t.id == *id))
                .map(|t| t.session_path.clone());
            Some(Stop::Project {
                identity,
                session: (!id.is_empty()).then(|| id.clone()),
                check_file,
                detail,
            })
        };
        let stack = |pages: &[Page]| {
            pages[pages.len().saturating_sub(LIMIT)..]
                .iter()
                .filter_map(stop)
                .collect()
        };
        let (back, forward) = history.stacks();
        let saved = Saved {
            version: 1,
            owner: self.owner.clone(),
            current: stop(history.current()),
            back: stack(back),
            forward: stack(forward),
        };
        let _ = writer.send(Write::Trail(self.file.clone(), saved));
    }
}

impl Saved {
    pub(super) fn write(mut self, path: &Path) -> Result<()> {
        for stop in self
            .back
            .iter_mut()
            .chain(&mut self.forward)
            .chain(&mut self.current)
        {
            if let Stop::Project {
                check_file: Some(file),
                session,
                ..
            } = stop
                && matches!(file.try_exists(), Ok(false))
            {
                *session = None;
            }
        }
        let value = serde_json::to_value(self)?;
        ensure!(
            serde_json::to_vec_pretty(&value)?.len() < MAX_BYTES as usize,
            "navigation data too large"
        );
        qt_core::config::write_json_atomic(path, &value, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_reuse_invalidates_both_stacks_even_without_a_session() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("project");
        let file = tmp.path().join("trail");
        let old = "former".to_owned();
        let mut trail = Trail {
            _lease: File::create(&file)?,
            file,
            owner: "owner".into(),
            roots: HashMap::from([(path.clone(), old.clone())]),
        };
        let mut history = History::restore(
            Page::Portfolio,
            vec![Page::Thread(path.clone(), String::new())],
            vec![Page::Detail(
                path.clone(),
                "shared-session".into(),
                Detail::Activity,
            )],
        );
        let mut catalog = Catalog {
            rows: vec![],
            identities: HashMap::new(),
        };
        trail.prune_replaced(&catalog, &mut history);
        catalog.rows.push(Project::new(path.clone()));
        catalog.identities.insert(path.clone(), old.clone());
        trail.prune_replaced(&catalog, &mut history);
        assert!(history.can_back() && history.can_forward());
        assert!(catalog.matches_workspace(&path, Some(&old)));
        assert!(!catalog.matches_workspace(&path, None));
        catalog
            .identities
            .insert(path.clone(), "replacement".into());
        assert!(!catalog.matches_workspace(&path, Some(&old)));
        trail.prune_replaced(&catalog, &mut history);
        trail.refresh(&catalog);
        assert!(history.back(|_| true).is_none());
        assert!(history.forward(|_| true).is_none());
        assert_eq!(trail.expected(&path).as_deref(), Some("replacement"));
        Ok(())
    }
}
