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

/// Count the same text that the author sees on the formatted page.
pub fn prose_words(markdown: &str) -> usize {
    crate::page::Page::parse(markdown).map_or_else(|_| words(markdown), |page| page.word_count())
}

pub struct Progress {
    pub counts: HashMap<PathBuf, usize>,
    // An existing day's credited delta can exceed the visible manuscript.
    pub baseline: Option<i64>,
}

impl Progress {
    pub fn load(root: &Path, book: &Book) -> Result<Self> {
        Self::load_for_day(root, book, chrono::Local::now().date_naive())
    }

    /// Bind the baseline to the same local date as the requesting workspace.
    pub fn load_for_day(root: &Path, book: &Book, day: chrono::NaiveDate) -> Result<Self> {
        let mut counts = HashMap::new();
        let mut source_total = 0i128;
        for scene in &book.scenes {
            let source = scene.read(root)?;
            source_total += words(&source) as i128;
            counts.insert(scene.path(), prose_words(&source));
        }
        let total = counts.values().map(|&n| n as i128).sum();
        Ok(Self {
            counts,
            baseline: daily_baseline(root, day, total, source_total).ok(),
        })
    }
}

fn baseline_value(path: &Path) -> Result<Option<String>> {
    crate::book::ensure_no_symlink_components(path)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file() && meta.len() <= 64, "Invalid progress file");
    Ok(Some(std::fs::read_to_string(path)?))
}

fn daily_baseline(root: &Path, day: chrono::NaiveDate, visible: i128, source: i128) -> Result<i64> {
    use std::io::Write;
    let dir = root.join(".qt");
    crate::book::ensure_no_symlink_components(&dir)?;
    if !dir.exists() {
        std::fs::create_dir(&dir)?;
    }
    let path = dir.join(format!("prose-words-{day}.txt"));
    if let Some(value) = baseline_value(&path)? {
        return Ok(value.trim().parse()?);
    }

    // Carry the old day's delta once. Older builds keep their original
    // baseline, and changing hidden metadata after migration earns no words.
    let legacy = dir.join(format!("words-{day}.txt"));
    let earned = match baseline_value(&legacy)? {
        Some(value) => source - value.trim().parse::<usize>()? as i128,
        None => 0,
    };
    let baseline = i64::try_from(visible - earned)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    write!(file, "{baseline}")?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(baseline)
}

/// Compare the saved draft with a snapshot, including the exact changed lines.
pub fn comparison_report(root: &Path, id: &str) -> Result<String> {
    use std::fmt::Write;
    let book = Book::load(root)?;
    let changes = book.compare_snapshot(root, id)?;
    let folder = root.join(".qt/snapshots").join(id);
    let old = Book::load(&folder)?;
    let mut output = format!(
        "Snapshot {id}\nBook settings changed: {}\nScene order changed: {}\nAdded: {}\nRemoved: {}\nChanged: {}\n",
        changes.metadata_changed,
        changes.order_changed,
        changes.added_scenes.join(", "),
        changes.removed_scenes.join(", "),
        changes.changed_scenes.join(", ")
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
    fn comparison_keeps_order_summary_and_exact_lines_without_restoring() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut book = Book::create(root, "Tides")?;
        book.add_scene(root, "Return")?;
        let path = root.join(book.scenes[0].path());
        std::fs::write(&path, "The tide fell.\n")?;
        let version = book.create_snapshot(root, "Before")?;
        std::fs::write(&path, "The tide rose.\n")?;
        let report = comparison_report(root, &version.id)?;
        assert!(report.contains("Scene order changed: false"));
        assert!(report.contains("Changed: scene-001"));
        assert!(report.contains("-The tide fell.\n+The tide rose."));
        assert_eq!(std::fs::read_to_string(&path)?, "The tide rose.\n");
        Ok(())
    }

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
