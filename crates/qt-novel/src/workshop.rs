use crate::Book;
use anyhow::{Result, ensure};
use similar::{ChangeTag, TextDiff};
use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};

pub const MODES: &[(&str, &str)] = &[
    (
        "brainstorm",
        "Explore three genuinely different possibilities and their consequences. Keep alternatives separate from canon.",
    ),
    (
        "outline-scene",
        "Outline scene beats, motivations, turning point and consequences. Distinguish plans from established events.",
    ),
    (
        "draft",
        "Draft the requested prose in the author's voice. Read style.md via manuscript first. Return only proposed prose.",
    ),
    (
        "collaborate",
        "Explore the selected passage with me. Ask about intent and suggest alternatives without rewriting the whole scene.",
    ),
    (
        "critique",
        "Give a developmental edit. Cite passages and examine motivation, stakes, pacing and narrative tension. Do not rewrite.",
    ),
    (
        "line-edit",
        "Line edit the supplied passage for rhythm and clarity while preserving voice. Consult the style view. Return only the replacement text, without commentary, quotes or code fences.",
    ),
    (
        "proofread",
        "Correct only clear spelling, punctuation and grammatical errors. Preserve dialect and intentional fragments. Return only the replacement text without commentary or fences.",
    ),
    (
        "continuity",
        "Check the passage against saved canon, timeline and character knowledge. Cite both sides of each possible contradiction and note uncertainty.",
    ),
    (
        "beta-read",
        "React as a first-time reader. Record expectations, confusion and emotional impact in reading order. Avoid hindsight and spoilers.",
    ),
    (
        "recap",
        "Summarize the scene and propose sourced story bible entries. Keep inferences separate and await author approval.",
    ),
    (
        "character",
        "Trace this character's arc, knowledge, voice and relationships with scene citations.",
    ),
    (
        "pacing",
        "Assess scene lengths, tension, repetition and opportunities to slow down or accelerate.",
    ),
    (
        "plot-holes",
        "Investigate unresolved threads, causal gaps and unearned revelations with scene references.",
    ),
];

/// Ranges refer to the original UTF-8 text. Apply accepted edits from the end
/// or recalculate the remaining offsets after each acceptance.
#[derive(Debug, Clone)]
pub struct Suggestion {
    pub range: Range<usize>,
    pub replacement: String,
}

pub fn suggestions(before: &str, after: &str) -> Vec<Suggestion> {
    let mut edits = Vec::new();
    let mut offset = 0;
    let mut pending: Option<Suggestion> = None;
    let diff = TextDiff::configure()
        .timeout(std::time::Duration::from_millis(300))
        .diff_words(before, after);
    for change in diff.iter_all_changes() {
        let text = change.value();
        if change.tag() == ChangeTag::Equal {
            if let Some(edit) = pending.take() {
                edits.push(edit);
            }
            offset += text.len();
            continue;
        }
        let edit = pending.get_or_insert_with(|| Suggestion {
            range: offset..offset,
            replacement: String::new(),
        });
        if change.tag() == ChangeTag::Delete {
            offset += text.len();
            edit.range.end = offset;
        } else {
            edit.replacement.push_str(text);
        }
    }
    edits.extend(pending);
    edits
}

pub fn words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count()
}

pub struct Progress {
    pub counts: HashMap<PathBuf, usize>,
    pub baseline: Option<usize>,
}

impl Progress {
    pub fn load(root: &Path, book: &Book) -> Result<Self> {
        let mut counts = HashMap::new();
        for scene in &book.scenes {
            counts.insert(scene.path(), words(&scene.read(root)?));
        }
        let total = counts.values().sum();
        Ok(Self {
            counts,
            baseline: daily_baseline(root, total).ok(),
        })
    }
}

fn daily_baseline(root: &Path, total: usize) -> Result<usize> {
    use std::io::Write;
    let dir = root.join(".qt");
    if !dir.exists() {
        std::fs::create_dir(&dir)?;
    }
    ensure!(dir.symlink_metadata()?.is_dir(), "Invalid progress folder");
    let path = dir.join(format!("words-{}.txt", chrono::Local::now().date_naive()));
    if path.try_exists()? {
        ensure!(path.symlink_metadata()?.is_file(), "Invalid progress file");
        return Ok(std::fs::read_to_string(path)?.trim().parse()?);
    }
    write!(std::fs::File::create_new(path)?, "{total}")?;
    Ok(total)
}

/// Compare the saved draft with a snapshot, including the exact changed lines.
pub fn comparison_report(root: &Path, id: &str) -> Result<String> {
    use std::fmt::Write;
    let book = Book::load(root)?;
    let changes = book.compare_snapshot(root, id)?;
    let folder = root.join(".qt/snapshots").join(id);
    let old = Book::load(&folder)?;
    let mut output = format!(
        "Snapshot {id}\nBook settings or order changed: {}\nAdded: {}\nRemoved: {}\n",
        changes.metadata_changed || changes.order_changed,
        changes.added_scenes.join(", "),
        changes.removed_scenes.join(", ")
    );
    for id in changes.changed_scenes {
        let (Some(a), Some(b)) = (
            old.scenes.iter().find(|s| s.id == id),
            book.scenes.iter().find(|s| s.id == id),
        ) else {
            continue;
        };
        writeln!(output, "\n{} · {}", id, b.title)?;
        if a != b {
            writeln!(
                output,
                "{}\n→ {}",
                serde_json::to_string(a)?,
                serde_json::to_string(b)?
            )?;
        }
        let before = a.read(&folder)?;
        let after = b.read(root)?;
        writeln!(
            output,
            "{}",
            TextDiff::from_lines(&before, &after)
                .unified_diff()
                .header("snapshot", "current")
        )?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_word_edits_preserve_unicode_and_spacing() {
        let original = "A naïve fox.\n\n雪 fell.";
        let revised = "The quiet fox.\n\n雪 fell slowly.";
        let edits = suggestions(original, revised);
        assert!(edits.len() >= 2);
        let mut text = original.to_owned();
        for edit in edits.into_iter().rev() {
            text.replace_range(edit.range, &edit.replacement);
        }
        assert_eq!(text, revised);
    }
}
