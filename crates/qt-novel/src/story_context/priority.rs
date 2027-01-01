//! Rank only evidence already admitted by the caller's disclosure checks.
//! Reasons are derived locally and do not take space in the provider request.
use super::*;
use std::{cmp::Reverse, collections::BTreeMap};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    Text,
    Topic,
    Other,
}

impl Section {
    fn relevance(&self, query: &str) -> Match {
        if query.is_empty() {
            return Match::Other;
        }
        if self.text.to_lowercase().contains(query) {
            return Match::Text;
        }
        if matches!(self.evidence, Some(Evidence::Example | Evidence::Summary))
            && self
                .kind
                .split_once(" · ")
                .is_some_and(|(_, label)| label.to_lowercase().contains(query))
        {
            return Match::Topic;
        }
        Match::Other
    }

    fn priority(&self, task: Task) -> u8 {
        match (task, self.evidence) {
            (Task::Style | Task::LineEdit, Some(Evidence::Example))
            | (Task::Pacing, Some(Evidence::Summary)) => 0,
            (_, Some(Evidence::State | Evidence::Knowledge)) => 1,
            (_, Some(Evidence::Passage)) => 2,
            (_, Some(Evidence::Summary)) => 3,
            _ => 4,
        }
    }
}

pub(super) fn rank(parts: &mut [Section], options: &Options, prefix: &[PathBuf]) {
    // The route already filters visits by query and orders them by arrival.
    if options.has_route() || parts.len() < 2 {
        return;
    }
    let query = options.query.trim().to_lowercase();
    let order: BTreeMap<_, _> = prefix
        .iter()
        .enumerate()
        .map(|(i, path)| (path, i))
        .collect();
    parts.sort_by_cached_key(|s| {
        // Exact passages already arrive newest first.
        let newest = if s.evidence == Some(Evidence::Passage) {
            None
        } else {
            s.sources
                .iter()
                .filter_map(|link| order.get(&link.path).copied())
                .max()
        };
        (
            s.relevance(&query),
            s.priority(options.task),
            Reverse(newest),
        )
    });
}

impl Preview {
    pub fn selection_reason(&self, index: usize) -> Option<&'static str> {
        let part = self.sections.get(index)?;
        if self.is_expanded(index) {
            return Some("Added when you expanded this source");
        }
        if index < self.required {
            return Some(match part.kind.as_str() {
                "Author rules" => "Applies to the whole manuscript",
                "Approved Writer Style" => "Your approved writing guidance",
                _ => "Selected for this request",
            });
        }
        let options = &self.request.options;
        Some(match part.relevance(&options.query.trim().to_lowercase()) {
            Match::Text => "Matches your search",
            Match::Topic => "Your search matches the approved label",
            Match::Other => match part.evidence? {
                Evidence::Example if matches!(options.task, Task::Style | Task::LineEdit) => {
                    "Approved example for voice and phrasing"
                }
                Evidence::Example => "Approved example available here",
                Evidence::Summary if options.task == Task::Pacing => {
                    "Approved summary for pacing review"
                }
                Evidence::Summary => "Approved summary available here",
                Evidence::Knowledge => "Known at this point in the story",
                Evidence::State => "Approved state for this viewpoint",
                Evidence::Passage if options.semantic => "Related passage you selected",
                Evidence::Passage => "From an earlier matching passage",
                Evidence::Visit { .. } => "Already seen on the selected path",
                Evidence::Transition { .. } => "Choice leading to this visit",
                Evidence::Thread { .. } | Evidence::Relationship { .. } => {
                    "Evidence for private planning"
                }
            },
        })
    }
}
