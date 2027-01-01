//! Explicit, revision-bound import of a project Markdown script.
use super::{
    Beat, Binding, Book, Context, Manager, Result, Script, digest, local_media, read, write,
};
use anyhow::ensure;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
};

const LIMIT: usize = 256 * 1024;

/// An immutable preview. Saving rechecks the source and the complete episode
/// record, including annotations that do not increment the script version.
#[derive(Clone, Debug)]
pub struct ScriptImport {
    root: PathBuf,
    episode_file: PathBuf,
    version: u64,
    book_hash: String,
    source: String,
    hash: String,
    script: Script,
}

impl ScriptImport {
    /// Use the incoming order but retain local wording unless explicitly selected.
    /// Only fields from the same immutable saved plan may be substituted.
    pub fn reconcile(
        mut self,
        saved: &Book,
        replace_brief: bool,
        replace_lines: &BTreeSet<String>,
    ) -> Result<Self> {
        ensure!(
            self.book_hash == book_hash(saved)?,
            "Episode changed. Preview the import again."
        );
        if !saved.script.beats.is_empty() {
            if !replace_brief {
                self.script.brief.clone_from(&saved.script.brief);
            }
            for beat in &mut self.script.beats {
                let original = saved
                    .script
                    .beats
                    .iter()
                    .find(|b| b.id == beat.id)
                    .context("Beat changed. Preview the import again.")?;
                if !replace_lines.contains(&beat.id) {
                    beat.line.clone_from(&original.line);
                }
            }
        }
        Ok(self)
    }

    pub fn script(&self) -> &Script {
        &self.script
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn hash(&self) -> &str {
        &self.hash
    }
}

fn source_bytes(root: &Path, source: &str) -> Result<Vec<u8>> {
    let path = Path::new(source);
    ensure!(
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("md") || s.eq_ignore_ascii_case("markdown")),
        "Choose a project Markdown file"
    );
    let mut bytes = Vec::new();
    local_media::open_source(root, source)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT, "Markdown script exceeds 256 KiB");
    Ok(bytes)
}

fn parse(text: &str) -> Result<(String, Vec<(String, String)>)> {
    ensure!(
        text.len() <= LIMIT
            && !text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
        "Invalid Markdown script"
    );
    let mut lines = text.lines();
    let promise = lines
        .next()
        .and_then(|s| s.strip_prefix("# "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("Start with # Audience promise")?;
    ensure!(
        !closing_hash(promise),
        "Use a plain audience promise heading"
    );
    let mut beats = Vec::new();
    let mut title: Option<String> = None;
    let mut body = Vec::new();
    let mut titles = BTreeSet::new();
    let mut finish = |title: String, body: &mut Vec<&str>| -> Result<()> {
        let line = body.join("\n").trim().to_owned();
        ensure!(!line.is_empty(), "Beat {title} has no script text");
        ensure!(
            titles.insert(title.clone()),
            "Duplicate beat title: {title}"
        );
        ensure!(beats.len() < 100, "Use at most 100 beats");
        beats.push((title, line));
        body.clear();
        Ok(())
    };
    for line in lines {
        let trimmed = line.trim();
        ensure!(
            !trimmed.starts_with("```") && !trimmed.starts_with("~~~"),
            "Fenced code is unsupported in imported scripts"
        );
        if trimmed.starts_with('#') {
            let name = line
                .strip_prefix("## ")
                .map(str::trim)
                .filter(|s| !s.is_empty() && !closing_hash(s))
                .context("Use only ## Beat title headings after the promise")?;
            if let Some(previous) = title.take() {
                finish(previous, &mut body)?;
            } else {
                ensure!(
                    body.iter().all(|s: &&str| s.trim().is_empty()),
                    "Text before the first beat is ambiguous"
                );
                body.clear();
            }
            title = Some(name.to_owned());
        } else {
            // Setext headings and rules make the section structure ambiguous.
            ensure!(
                trimmed.is_empty()
                    || !(trimmed.bytes().all(|b| b == b'=') || trimmed.bytes().all(|b| b == b'-')),
                "Setext headings and rules are unsupported"
            );
            body.push(line);
        }
    }
    if let Some(title) = title {
        finish(title, &mut body)?;
    }
    ensure!(!beats.is_empty(), "Add at least one ## Beat title");
    Ok((promise.to_owned(), beats))
}

fn closing_hash(s: &str) -> bool {
    let prefix = s.trim_end_matches('#');
    prefix.len() != s.len() && prefix.ends_with(char::is_whitespace)
}

fn propose(existing: &Script, source: &str, text: &str) -> Result<Script> {
    let (brief, sections) = parse(text)?;
    let mut old = BTreeMap::new();
    for beat in &existing.beats {
        ensure!(
            beat.source == source && old.insert(beat.title.as_str(), beat).is_none(),
            "Reimport requires unique beat titles from the same source"
        );
    }
    ensure!(
        old.is_empty()
            || (old.len() == sections.len()
                && sections
                    .iter()
                    .all(|(title, _)| old.contains_key(title.as_str()))),
        "Reimport cannot add, remove, or rename beats. Edit the script manually first."
    );
    let beats = sections
        .into_iter()
        .enumerate()
        .map(|(index, (title, line))| {
            let mut beat = old
                .get(title.as_str())
                .map_or_else(|| Beat::new(index), |b| (*b).clone());
            beat.title = title;
            beat.line = line;
            beat.source = source.to_owned();
            beat
        })
        .collect();
    Ok(Script { brief, beats })
}

fn book_hash(book: &Book) -> Result<String> {
    Ok(digest(&serde_json::to_vec(book)?))
}

impl Binding {
    pub fn preview_script_import(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        path: &str,
    ) -> Result<ScriptImport> {
        let _locks = self.lease(m, root, true)?;
        let episode_file = self.file(m)?.with_extension("authoring.json");
        let book: Book = read(&episode_file)?;
        ensure!(book.version == version, "Reload the changed script");
        let bytes = source_bytes(root, path)?;
        let hash = digest(&bytes);
        let text = std::str::from_utf8(&bytes).context("Script must be UTF-8 Markdown")?;
        let script = propose(&book.script, path, text)?;
        let sources = script.sources(root)?;
        ensure!(
            sources.get(path) == Some(&hash),
            "Script source changed. Preview again."
        );
        Ok(ScriptImport {
            root: root.canonicalize()?,
            episode_file,
            version,
            book_hash: book_hash(&book)?,
            source: path.into(),
            hash,
            script,
        })
    }

    pub fn save_script_import(
        &self,
        m: &Manager,
        root: &Path,
        preview: &ScriptImport,
    ) -> Result<Book> {
        self.save_script_import_if_current(m, root, preview, || true)
    }

    /// The host can invalidate an in-flight save if an open source buffer
    /// changes while the worker waits for the lease or checks disk contents.
    pub fn save_script_import_if_current(
        &self,
        m: &Manager,
        root: &Path,
        preview: &ScriptImport,
        current: impl FnOnce() -> bool,
    ) -> Result<Book> {
        let _locks = self.lease(m, root, false)?;
        let file = self.file(m)?.with_extension("authoring.json");
        ensure!(
            root.canonicalize()? == preview.root && file == preview.episode_file,
            "Import belongs to another episode"
        );
        let mut book: Book = read(&file)?;
        ensure!(
            book.version == preview.version && book_hash(&book)? == preview.book_hash,
            "Episode changed. Preview the import again."
        );
        let bytes = source_bytes(root, &preview.source)?;
        ensure!(
            digest(&bytes) == preview.hash,
            "Script source changed. Preview again."
        );
        let sources = preview.script.sources(root)?;
        ensure!(
            sources.get(&preview.source) == Some(&preview.hash),
            "Script source changed. Preview again."
        );
        let preceding = book.clone();
        book.script = preview.script.clone();
        book.sources = sources;
        book.version = book.version.checked_add(1).context("Version exhausted")?;
        super::history::remember(&file, &preceding, &mut book)?;
        ensure!(
            serde_json::to_vec_pretty(&book)?.len() < 900_000,
            "Episode planning record too large"
        );
        ensure!(current(), "Open script changed. Preview again.");
        write(&file, &book)?;
        Ok(book)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_preserves_identity_and_shots_on_reorder() -> Result<()> {
        let first = propose(
            &Script::default(),
            "script.md",
            "# Three tips\n\n## Grid\nDraw the grid.\n\n## Type\nSet type.\nSecond line.\n",
        )?;
        let mut first = first;
        first.beats[0].shots[0].status = super::super::Status::Pickup;
        first.beats[0].cue = 7;
        let changed = propose(
            &first,
            "script.md",
            "# Three tips revised\r\n## Type\r\nSet type.\r\n## Grid\r\nDraw a grid.\r\n",
        )?;
        assert_eq!(changed.beats[0].id, first.beats[1].id);
        assert_eq!(changed.beats[1].id, first.beats[0].id);
        assert_eq!(changed.beats[1].shots, first.beats[0].shots);
        assert_eq!(changed.beats[1].cue, 7);
        assert!(propose(&first, "other.md", "# Promise\n## Grid\nA\n## Type\nB").is_err());
        assert!(propose(&first, "script.md", "# Promise\n## Grid\nA").is_err());
        Ok(())
    }

    #[test]
    fn reconciliation_uses_checked_ids_and_refuses_a_different_saved_script() -> Result<()> {
        let mut saved = Book {
            script: propose(
                &Script::default(),
                "script.md",
                "# Original\n## One\nA\n## Two\nB",
            )?,
            ..Default::default()
        };
        let proposal = ScriptImport {
            root: PathBuf::new(),
            episode_file: PathBuf::new(),
            version: 0,
            source: "script.md".into(),
            hash: String::new(),
            book_hash: book_hash(&saved)?,
            script: propose(
                &saved.script,
                "script.md",
                "# Revised\n## Two\nNew B\n## One\nNew A",
            )?,
        };
        let ids = BTreeSet::from([saved.script.beats[1].id.clone()]);
        let merged = proposal.clone().reconcile(&saved, false, &ids)?;
        assert_eq!(merged.script.brief, "Original");
        assert_eq!(merged.script.beats[0].line, "New B");
        assert_eq!(merged.script.beats[1], saved.script.beats[0]);
        let brief = proposal.clone().reconcile(&saved, true, &BTreeSet::new())?;
        assert_eq!(brief.script.brief, "Revised");
        assert_eq!(brief.script.beats[0], saved.script.beats[1]);
        saved.script.beats[0].line = "Unsaved".into();
        assert!(proposal.reconcile(&saved, false, &ids).is_err());
        Ok(())
    }

    #[test]
    fn rejects_ambiguous_or_unsupported_sections() {
        for input in [
            "",
            "Promise\n## Grid\nText",
            "# Promise\nText\n## Grid\nText",
            "# Promise\n## Grid\n",
            "# Promise\n## Grid\nA\n## Grid\nB",
            "# Promise\n### Grid\nA",
            "# Promise\n ## Grid\nA",
            "# Promise\n## Grid ##\nA",
            "# Promise\n## Grid\nA\n---\nB",
            "# Promise\n## Grid\n```\n## Type\n```",
            "# Promise\n## Grid\n~~~text\n## Type\n~~~",
        ] {
            assert!(parse(input).is_err(), "accepted {input:?}");
        }
        let mut many = "# Promise\n".to_owned();
        for n in 0..101 {
            many.push_str(&format!("## Beat {n}\nText\n"));
        }
        assert!(parse(&many).is_err());
    }
}
