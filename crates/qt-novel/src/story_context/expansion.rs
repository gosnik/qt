//! A link identifies evidence already admitted into this preview. Rebuild the
//! authorized projection before following it, including at completion time.
use super::*;

const LIMIT: usize = 700;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Evidence {
    Thread { id: u64 },
    Relationship { visit: usize, index: usize },
    State,
    Knowledge,
    Summary,
    Example,
    Passage,
    Visit { number: usize, complete: bool },
    Transition { from: usize, to: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expansion {
    request: Arc<Request>,
    root: PathBuf,
    section: usize,
    target: Target,
    kind: Evidence,
    key: String,
    pin: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Passage { index: usize, source: Source },
    Incoming,
    Planning,
}

impl Expansion {
    pub(super) fn step(&self) -> super::saved::Step {
        use super::saved::Step;
        match &self.target {
            Target::Passage { index, .. } => Step::Passage(self.section, *index),
            Target::Incoming => Step::Incoming(self.section),
            Target::Planning => Step::Planning(self.section),
        }
    }

    pub fn kind(&self) -> Evidence {
        self.kind
    }
}

impl Preview {
    pub fn expansion(&self, section: usize, index: usize) -> Option<Expansion> {
        let part = self.sections.get(section)?;
        let kind = part.evidence?;
        if matches!(kind, Evidence::Transition { .. }) {
            return None;
        }
        let source = part.sources.get(index)?;
        if self.request.options.has_route()
            && self.sections.iter().any(|section| {
                matches!(
                    section.evidence,
                    Some(Evidence::Visit { complete: true, .. })
                ) && section
                    .sources
                    .iter()
                    .any(|s| s.path == source.path && s.revision == source.revision)
            })
        {
            return None;
        }
        // A private World plan can quote only the approved state citation.
        // A character knowing a fact never grants access to the surrounding scene.
        let options = &self.request.options;
        let world_citation = options.audience == Audience::World
            && options.task == Task::Plan
            && options.facts
            && !options.has_route()
            && kind == Evidence::State
            && matches!(source.span, Some([a,b]) if a < b && b - a <= LIMIT);
        if !(options.audience == Audience::Reader || world_citation)
            || self.request.path == source.path
            || self.review.is_some()
            || self
                .ranking
                .as_ref()
                .is_some_and(|r| r.awaiting_selection())
            || self.additions.iter().any(|a| {
                a.kind == kind && matches!(&a.target,Target::Passage{source:s,..} if s==source)
            })
            || self.sections.len() >= 48
        {
            return None;
        }
        Some(Expansion {
            request: self.request.clone(),
            root: self.root.clone(),
            section,
            target: Target::Passage {
                index,
                source: source.clone(),
            },
            kind,
            key: part.key(),
            pin: self.pin.clone(),
        })
    }

    /// An incoming choice is tied to a visit, not to a scene ID. Loops
    /// can show different renderings of the same scene on separate visits.
    pub fn incoming_event(&self, section: usize) -> Option<Expansion> {
        if self.request.options.audience != Audience::Reader {
            return None;
        }
        let part = self.sections.get(section)?;
        let Evidence::Visit { number, .. } = part.evidence? else {
            return None;
        };
        let event = self.incoming.get(&number)?;
        let kind = event.evidence?;
        let Evidence::Transition { from, .. } = kind else {
            return None;
        };
        let excluded_visit = format!("visit-{from}-");
        if self.sections.len() >= 48
            || self.sections.iter().any(|s| {
                matches!(s.evidence,
                Some(Evidence::Visit{number:n,..}|Evidence::Transition{from:n,..}) if n==from)
            })
            || self
                .request
                .options
                .excluded
                .iter()
                .any(|key| key.starts_with(&excluded_visit))
            || self.request.options.excluded.contains(&digest(&event.text))
        {
            return None;
        }
        Some(Expansion {
            request: self.request.clone(),
            root: self.root.clone(),
            section,
            target: Target::Incoming,
            kind,
            key: part.key(),
            pin: self.pin.clone(),
        })
    }

    /// Private choices are only held locally until explicitly appended.
    pub fn planning_sources(&self) -> &[Section] {
        &self.planning
    }

    pub fn planning_expansion(&self, index: usize) -> Option<Expansion> {
        if self.request.options.task != Task::Plan
            || !matches!(
                self.request.options.audience,
                Audience::Author | Audience::World
            )
        {
            return None;
        }
        let item = self.planning.get(index)?;
        if self.sections.len() >= 48
            || self.request.options.excluded.contains(&item.key())
            || self.sections.iter().any(|s| s.evidence == item.evidence)
        {
            return None;
        }
        Some(Expansion {
            request: self.request.clone(),
            root: self.root.clone(),
            section: index,
            target: Target::Planning,
            kind: item.evidence?,
            key: item.key(),
            pin: self.pin.clone(),
        })
    }

    pub fn is_expanded(&self, index: usize) -> bool {
        index < self.sections.len()
            && index >= self.sections.len().saturating_sub(self.additions.len())
    }

    pub(super) fn append(&mut self, link: &Expansion) -> Result<()> {
        let part = match &link.target {
            Target::Planning => {
                ensure!(
                    self.planning_expansion(link.section).as_ref() == Some(link),
                    "Private evidence changed. Prepare a fresh preview."
                );
                self.planning[link.section].clone()
            }
            Target::Incoming => {
                ensure!(
                    self.incoming_event(link.section).as_ref() == Some(link),
                    "This visit changed or is unavailable. Prepare a fresh preview."
                );
                let Evidence::Transition { to, .. } = link.kind else {
                    anyhow::bail!("Missing incoming visit")
                };
                self.incoming
                    .get(&to)
                    .context("Missing incoming visit")?
                    .clone()
            }
            Target::Passage { index, source } => {
                ensure!(
                    self.expansion(link.section, *index).as_ref() == Some(link),
                    "This source changed or is unavailable. Prepare a fresh preview."
                );
                self.passage(link, source)?
            }
        };
        self.sections.push(part);
        self.refresh_prompt()?;
        self.additions.push(link.clone());
        Ok(())
    }

    fn refresh_prompt(&mut self) -> Result<()> {
        self.prompt = self.request.serialize(&self.scope, &self.sections)?;
        self.estimated_input = self.prompt.len() + SYSTEM.len() + FRAMING;
        ensure!(
            self.estimated_input <= self.input_limit,
            "The addition exceeds the remaining input budget. Exclude a section first."
        );
        Ok(())
    }

    fn passage(&self, link: &Expansion, source: &Source) -> Result<Section> {
        let text = read(&self.root, &source.path)?.context("Missing source")?;
        ensure!(digest(&text) == source.revision, "Source changed.");
        // For quoted prose add neighboring text only. For state show the
        // cited selection, and for a whole-scene reference show its opening.
        let length = text.chars().count();
        let [start, end] = source.span.unwrap_or([0, length]);
        ensure!(start <= end && end <= length, "Invalid evidence range.");
        let (start, end) = match link.kind {
            Evidence::Example | Evidence::Passage | Evidence::Visit { .. } => {
                if text
                    .chars()
                    .skip(end)
                    .take(LIMIT)
                    .any(|c| !c.is_whitespace())
                {
                    (end, (end + LIMIT).min(length))
                } else {
                    (start.saturating_sub(LIMIT), start)
                }
            }
            _ => (start, end.min(start + LIMIT)),
        };
        let excerpt: String = text.chars().skip(start).take(end - start).collect();
        ensure!(
            !excerpt.trim().is_empty()
                && !self
                    .sections
                    .iter()
                    .any(|s| s.text.trim() == excerpt.trim())
                && !self.request.options.excluded.contains(&digest(&excerpt)),
            "No additional passage is available here."
        );
        Ok(Section {
            evidence: None,
            decisions: vec![],
            kind: format!(
                "Source for section {} · characters {}–{}",
                link.section + 1,
                start + 1,
                end
            ),
            text: excerpt,
            sources: vec![Source {
                span: Some([start, end]),
                ..source.clone()
            }],
        })
    }
}

impl Request {
    pub(super) fn replay(&self, root: &Path, shown: &Preview) -> Result<Preview> {
        self.replay_from(self.build(root)?, shown)
    }

    pub(super) fn replay_from(&self, mut fresh: Preview, shown: &Preview) -> Result<Preview> {
        for link in &shown.additions {
            fresh.append(link)?;
        }
        ensure!(
            fresh == *shown,
            "Story context changed. Prepare a fresh preview."
        );
        Ok(fresh)
    }

    /// A private planning link refers to the picker or to an original
    /// state section. Removing one cannot retarget subsequent links.
    pub fn remove_planning_source(
        &self,
        root: &Path,
        shown: &Preview,
        section: usize,
    ) -> Result<Preview> {
        Reader::with_snapshot_lock(root, || {
            let mut fresh = self.replay(root, shown)?;
            ensure!(
                fresh.is_expanded(section),
                "Choose an added planning source."
            );
            let index = section - (fresh.sections.len() - fresh.additions.len());
            ensure!(
                matches!(fresh.additions[index].target, Target::Planning)
                    || (self.options.task == Task::Plan
                        && self.options.audience == Audience::World
                        && fresh.additions[index].kind == Evidence::State),
                "Choose a private planning source."
            );
            fresh.additions.remove(index);
            fresh.sections.remove(section);
            fresh.refresh_prompt()?;
            Ok(fresh)
        })
    }

    pub fn expand(&self, root: &Path, shown: &Preview, link: &Expansion) -> Result<Preview> {
        Reader::with_snapshot_lock(root, || {
            let mut fresh = self.replay(root, shown)?;
            fresh.append(link)?;
            Ok(fresh)
        })
    }
}
