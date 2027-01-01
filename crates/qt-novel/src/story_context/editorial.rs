//! Read-only feedback on the exact bounded projection sent by the author.
use super::*;
use serde::Deserialize;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorialNote {
    pub kind: Option<ProposalKind>,
    pub quote: String,
    pub advice: String,
    pub support: Option<String>,
    /// Absolute Unicode scalar offsets when the quote occurs exactly once.
    pub span: Option<[usize; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProposalKind {
    Speaker,
    Event,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Extraction {
    findings: Vec<Extracted>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Extracted {
    kind: ProposalKind,
    quote: String,
    proposal: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feedback {
    findings: Vec<Finding>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finding {
    quote: String,
    advice: String,
    support: Option<Citation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Citation {
    section: usize,
    quote: String,
}

impl Task {
    pub fn is_editorial(self) -> bool {
        matches!(self, Self::Style | Self::Pacing | Self::Extract)
    }
    pub fn requires_citations(self) -> bool {
        matches!(self, Self::Style | Self::Pacing | Self::Review)
    }
    pub fn allows_style(self) -> bool {
        !matches!(self, Self::Review | Self::Pacing | Self::Extract)
    }
}

impl Options {
    pub(super) fn validate_role(&self) -> Result<()> {
        if matches!(
            self.audience,
            Audience::Character(_) | Audience::Narrator(_)
        ) {
            ensure!(!self.style, "Viewpoint context excludes Writer Style.");
        }
        if self.task == Task::Extract {
            ensure!(
                self.audience == Audience::Reader
                    && !self.facts
                    && !self.style
                    && !self.summaries
                    && !self.examples
                    && !self.has_route()
                    && self.shared_with.is_none()
                    && self.query.is_empty()
                    && !self.semantic
                    && self.ranking.is_none()
                    && self.excluded.is_empty(),
                "Extraction accepts only the working passage for the reader."
            );
        }
        if self.task.is_editorial() {
            ensure!(
                self.audience == Audience::Reader && !self.facts,
                "Style and Pacing use reader passages without state or notebook facts."
            );
            ensure!(
                self.task != Task::Style || !self.summaries,
                "Style review excludes summaries."
            );
            ensure!(
                self.task != Task::Pacing || !(self.style || self.examples),
                "Pacing review excludes Writer Style and examples."
            );
        }
        Ok(())
    }
}

impl Request {
    pub fn accept(&self, root: &Path, shown: &Preview, reply: &str) -> Result<String> {
        self.accept_feedback(root, shown, reply)
            .map(|(report, _)| report)
    }

    pub fn accept_feedback(
        &self,
        root: &Path,
        shown: &Preview,
        reply: &str,
    ) -> Result<(String, Vec<EditorialNote>)> {
        self.verify(root, shown)?;
        if !self.options.task.requires_citations() && self.options.task != Task::Extract {
            return Ok((reply.to_owned(), Vec::new()));
        }
        if let Some([start, end]) = self.span {
            ensure!(
                end.checked_sub(start) == Some(self.prose.chars().count()),
                "The working selection no longer matches the passage."
            );
        }
        ensure!(reply.len() <= 65536, "Editorial response exceeds 64 KiB.");
        if self.options.task == Task::Extract {
            let data: Extraction =
                serde_json::from_str(reply).context("Expected extraction JSON.")?;
            ensure!(data.findings.len() <= 5, "Expected at most five findings.");
            let mut notes = Vec::new();
            let mut used = BTreeSet::new();
            for item in data.findings {
                ensure!(
                    !item.quote.trim().is_empty()
                        && item.quote.len() <= 1024
                        && !item.proposal.trim().is_empty()
                        && item.proposal.len() <= 4096,
                    "Expected bounded quote and proposal."
                );
                let mut hits = self
                    .prose
                    .char_indices()
                    .filter(|(byte, _)| self.prose[*byte..].starts_with(&item.quote));
                let (byte, _) = hits
                    .next()
                    .context("Quote does not match working passage.")?;
                ensure!(hits.next().is_none(), "Quote must occur exactly once.");
                let start = self.prose[..byte]
                    .chars()
                    .count()
                    .checked_add(self.span.map_or(0, |s| s[0]))
                    .context("Selection offset overflow")?;
                let end = start
                    .checked_add(item.quote.chars().count())
                    .context("Selection offset overflow")?;
                let span = [start, end];
                ensure!(used.insert(span), "Duplicate evidence span.");
                notes.push(EditorialNote {
                    kind: Some(item.kind),
                    quote: item.quote,
                    advice: item.proposal.trim().into(),
                    support: None,
                    span: Some(span),
                });
            }
            let report = notes
                .iter()
                .map(|n| format!("{:?} · “{}”\n{}", n.kind, n.quote, n.advice))
                .collect::<Vec<_>>()
                .join("\n\n");
            return Ok((
                if report.is_empty() {
                    "No findings.".into()
                } else {
                    report
                },
                notes,
            ));
        }
        let feedback: Feedback =
            serde_json::from_str(reply).context("Expected cited feedback in JSON.")?;
        ensure!(
            feedback.findings.len() <= 5,
            "Expected at most five findings."
        );
        if feedback.findings.is_empty() {
            return Ok(("No findings.".into(), Vec::new()));
        }
        let mut report = String::new();
        let mut notes = Vec::new();
        for item in feedback.findings {
            ensure!(
                !item.advice.trim().is_empty() && item.advice.len() <= 4096,
                "Expected concise editorial advice."
            );
            let cite = |out: &mut String, index: usize, quote: &str| -> Result<()> {
                let section = shown
                    .sections
                    .get(index)
                    .context("Citation is outside the reviewed context.")?;
                ensure!(
                    !quote.trim().is_empty() && quote.len() <= 1024 && section.text.contains(quote),
                    "Quote does not match section {}.",
                    index + 1
                );
                writeln!(out, "{} · {}\n“{}”", index + 1, section.kind, quote)?;
                Ok(())
            };
            cite(&mut report, 0, &item.quote)?;
            let mut support = None;
            if let Some(s) = item.support {
                ensure!(
                    s.section > 1,
                    "Supporting evidence must cite a different section."
                );
                let mut formatted = String::new();
                cite(&mut formatted, s.section - 1, &s.quote)?;
                report.push_str(&formatted);
                support = Some(formatted);
            }
            writeln!(report, "{}\n", item.advice.trim())?;
            let mut hits = self
                .prose
                .char_indices()
                .enumerate()
                .filter_map(|(i, (byte, _))| {
                    self.prose[byte..].starts_with(&item.quote).then_some(i)
                });
            let span = hits.next().filter(|_| hits.next().is_none()).map(|start| {
                let base = self.span.map_or(0, |s| s[0]);
                [base + start, base + start + item.quote.chars().count()]
            });
            notes.push(EditorialNote {
                kind: None,
                quote: item.quote,
                advice: item.advice.trim().to_owned(),
                support,
                span,
            });
        }
        Ok((report, notes))
    }
}
