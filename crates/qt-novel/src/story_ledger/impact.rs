//! Author audit. Historical transitions come only from the event stream.
//! Evidence is checked against today's saved files, never inferred retroactively.
use super::*;
use crate::memory_library::{self, Kind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drift {
    Source,
    Reveal,
    Notebook,
    Predecessor {
        expected: Option<usize>,
        current: Option<usize>,
    },
}

#[derive(Debug)]
pub struct Transition {
    pub revision: usize,
    pub proposal: usize,
    pub before: Option<Status>,
    pub after: Status,
    pub time: String,
}

pub struct LibraryImpact {
    pub kind: Kind,
    pub label: String,
    pub scenes: Vec<String>,
    pub invalid: Vec<usize>,
    pub invalid_sources: Vec<String>,
}

pub struct RevisionImpact {
    pub from: usize,
    pub to: usize,
    pub events: Vec<Transition>,
    pub library_revision: u64,
    pub affected: Vec<LibraryImpact>,
    pub threads: Option<Vec<crate::reader::ThreadImpact>>,
}

impl Review {
    /// The returned review and downstream report belong to the same read.
    /// A stale window must reload before comparing a different event history.
    pub fn compare_revisions(
        &self,
        root: &Path,
        book: &Book,
        from: usize,
        to: usize,
    ) -> Result<(Self, RevisionImpact)> {
        self.compare_in_scope(root, book, from, to, false)
    }

    pub fn compare_in_scope(
        &self,
        root: &Path,
        book: &Book,
        from: usize,
        to: usize,
        include_threads: bool,
    ) -> Result<(Self, RevisionImpact)> {
        ensure!(
            from < to && to <= self.revision(),
            "Choose an earlier and a later ledger revision."
        );
        crate::Reader::with_snapshot_lock(root, || {
            ensure!(root == self.root, "Review belongs to another manuscript");
            check_book(root, book)?;
            let ledger = read(root)?;
            ensure!(
                ledger == self.ledger,
                "Memory revision changed. Reload before comparing."
            );
            let current = review(root, book, ledger)?;
            let decisions = Decisions::from_items(&current.ledger, book, &current.items)?;
            let library = memory_library::load(root)?;
            let source_drift = memory_library::source_drift(&library, root, book);
            let mut affected = Vec::new();
            for (entry, invalid_sources) in library.entries.into_iter().zip(source_drift) {
                let invalid: Vec<_> = entry
                    .decisions
                    .iter()
                    .filter(|r| decisions.resolve(r).is_none())
                    .map(|r| r.id)
                    .collect();
                if !invalid.is_empty() || !invalid_sources.is_empty() {
                    affected.push(LibraryImpact {
                        kind: entry.kind,
                        label: entry.label,
                        scenes: entry.sources.into_iter().map(|s| s.scene).collect(),
                        invalid,
                        invalid_sources,
                    });
                }
            }
            let mut statuses = BTreeMap::new();
            let mut events = Vec::with_capacity(to - from);
            for (index, event) in current.ledger.events[..to].iter().enumerate() {
                let revision = index + 1;
                let (proposal, after) = match &event.action {
                    Action::Stage(_) => (revision, Status::Pending),
                    Action::Decide { id, status } => (*id, *status),
                };
                let before = statuses.insert(proposal, after);
                if revision > from {
                    events.push(Transition {
                        revision,
                        proposal,
                        before,
                        after,
                        time: event.time.clone(),
                    });
                }
            }
            Ok((
                current,
                RevisionImpact {
                    from,
                    to,
                    events,
                    library_revision: library.revision,
                    threads: include_threads
                        .then(|| crate::reader::threads::affected_threads(root, &decisions))
                        .transpose()?,
                    affected,
                },
            ))
        })
    }
}
