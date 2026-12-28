//! Inert import of Twine 2 HTML and Twee 3 source.
//!
//! This deliberately reads only the published story data and plain passage text.  It never
//! evaluates story JavaScript, CSS, or macros.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use html5ever::tokenizer::states::{Rawtext, ScriptData};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    },
};
use regex::Regex;
use tempfile::Builder;

use crate::{Book, Scene, StoryStructure, book::ensure_no_symlink_components};

const REPORT: &str = "research/import-report.md";

/// Imports one Twine 2 published HTML file or one Twee 3 source file into a new book project.
///
/// `destination` is deliberately constrained to an absolute, non-symlinked, empty directory
/// (or a path that does not yet exist).  The complete book is built beside it first, so malformed
/// input cannot leave a partially-created project.
pub fn import_twine(source: &Path, destination: &Path) -> Result<(Book, Vec<String>)> {
    ensure!(
        source.is_file(),
        "Twine source is not a regular file: {}",
        source.display()
    );
    ensure!(
        destination.is_absolute(),
        "Twine destination must be an absolute path"
    );
    ensure_no_symlink_components(source)?;
    ensure_no_symlink_components(destination)?;
    let source = fs::canonicalize(source).context("canonicalizing Twine source")?;
    ensure!(
        source != destination,
        "Twine destination must not be the source file"
    );
    prepare_destination(destination)?;

    let input =
        fs::read_to_string(&source).with_context(|| format!("reading {}", source.display()))?;
    let parsed = parse_source(&input)?;
    ensure!(!parsed.passages.is_empty(), "Twine story has no passages");

    let parent = destination
        .parent()
        .context("Twine destination has no parent")?;
    let stage = Builder::new()
        .prefix(".qt-twine-import-")
        .tempdir_in(parent)
        .with_context(|| {
            format!(
                "creating staging directory beside {}",
                destination.display()
            )
        })?;
    let (book, warnings) = write_project(stage.path(), parsed)?;
    crate::book::sync_directory(stage.path())?;
    publish_stage(stage, destination)?;
    crate::book::sync_directory(parent)?;
    Ok((book, warnings))
}

struct ParsedStory {
    title: String,
    start: Option<String>,
    passages: Vec<Passage>,
    warnings: Vec<String>,
}

struct Passage {
    name: String,
    text: String,
}

fn prepare_destination(destination: &Path) -> Result<()> {
    match fs::symlink_metadata(destination) {
        Ok(metadata) => {
            ensure!(
                !metadata.file_type().is_symlink(),
                "refusing symlinked destination {}",
                destination.display()
            );
            ensure!(
                metadata.is_dir(),
                "Twine destination must be a directory: {}",
                destination.display()
            );
            ensure!(
                fs::read_dir(destination)?.next().is_none(),
                "Twine destination is not empty: {}",
                destination.display()
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = destination
                .parent()
                .context("Twine destination has no parent")?;
            ensure!(
                parent.is_dir(),
                "Twine destination parent does not exist: {}",
                parent.display()
            );
        }
        Err(error) => {
            return Err(error).with_context(|| format!("inspecting {}", destination.display()));
        }
    }
    Ok(())
}

fn publish_stage(stage: tempfile::TempDir, destination: &Path) -> Result<()> {
    prepare_destination(destination)?;
    // Windows cannot rename a directory over an existing empty one.
    #[cfg(windows)]
    let existed = destination.is_dir();
    #[cfg(windows)]
    if existed {
        fs::remove_dir(destination)?;
    }
    if let Err(error) = fs::rename(stage.path(), destination) {
        #[cfg(windows)]
        if existed {
            let _ = fs::create_dir(destination);
        }
        return Err(error)
            .with_context(|| format!("publishing Twine import to {}", destination.display()));
    }
    Ok(())
}

fn write_project(root: &Path, story: ParsedStory) -> Result<(Book, Vec<String>)> {
    let mut names = BTreeMap::new();
    let mut scenes = Vec::with_capacity(story.passages.len());
    for (number, passage) in story.passages.iter().enumerate() {
        let id = format!("scene-{:03}", number + 1);
        ensure!(!passage.name.is_empty(), "Missing passage name");
        ensure!(
            names.insert(passage.name.clone(), id.clone()).is_none(),
            "Duplicate passage name: {}",
            passage.name
        );
        scenes.push(Scene {
            id,
            title: passage.name.clone(),
            status: "Draft".into(),
            ..Scene::default()
        });
    }
    let book = Book {
        title: story.title,
        scenes,
        ..Book::default()
    };
    // Book::create supplies the portable ancillary layout.  Replace its one starter scene while
    // staging, rather than calling add_scene once for every imported passage.
    Book::create(root, &book.title)?;
    book.save(root)?;
    let mut warnings = story.warnings;
    let mut graph = StoryStructure::default();
    if let Some(start) = story.start {
        graph.entry = names.get(&start).cloned();
        if graph.entry.is_none() {
            warnings.push(format!("Start passage `{start}` does not exist."));
        }
    }
    let links = Regex::new(r"\[\[([^\]\r\n]+)\]\]")?;
    let macros = Regex::new(r"(?i)<<|\([a-z][\w-]*\s*:|<script\b|\[\[.*?\]\[")?;
    for (passage, scene) in story.passages.iter().zip(&book.scenes) {
        if macros.is_match(&passage.text) {
            warnings.push(format!("Passage `{}` contains possible macros or scripting. Only static links are available and conditions are not evaluated.",passage.name));
        }
        let mut used_labels = BTreeSet::new();
        let mut prose = String::new();
        let mut offset = 0;
        for capture in links.captures_iter(&passage.text) {
            let Some((label, target)) = parse_link(capture[1].trim()) else {
                continue;
            };
            let Some(full) = capture.get(0) else { continue };
            prose.push_str(&passage.text[offset..full.start()]);
            // Keep inline labels readable. Standalone choices are already drawn as buttons.
            let prefix = passage.text[..full.start()]
                .rsplit('\n')
                .next()
                .unwrap_or_default();
            let suffix = passage.text[full.end()..]
                .split('\n')
                .next()
                .unwrap_or_default();
            if let Some(to) = names.get(&target) {
                if !prefix.trim().is_empty() || !suffix.trim().is_empty() {
                    prose.push_str(&label);
                }
                graph.add_choice(&scene.id, unique_label(label, &mut used_labels), to.clone())?;
            } else {
                prose.push_str(full.as_str());
                warnings.push(format!(
                    "Passage `{}` links to missing passage `{target}`.",
                    passage.name
                ));
            }
            offset = full.end();
        }
        prose.push_str(&passage.text[offset..]);
        crate::book::atomic_write(
            &root.join(scene.path()),
            format!("{}\n", prose.trim_end()).as_bytes(),
        )
        .with_context(|| format!("writing passage {}", passage.name))?;
        if !graph.choices.contains_key(&scene.id)
            && !passage.text.contains("[[")
            && !macros.is_match(&passage.text)
        {
            graph.endings.insert(scene.id.clone());
        }
    }
    if graph.entry.is_none() {
        graph.entry = book.scenes.first().map(|scene| scene.id.clone());
        warnings
            .push("No usable Twine start passage; the first imported passage is the entry.".into());
    }
    graph.save(root)?;
    write_report(root, &warnings)?;
    Ok((book, warnings))
}

fn unique_label(mut label: String, used: &mut BTreeSet<String>) -> String {
    if used.insert(label.clone()) {
        return label;
    }
    let base = label.clone();
    for number in 2.. {
        label = format!("{base} ({number})");
        if used.insert(label.clone()) {
            return label;
        }
    }
    unreachable!()
}

fn write_report(root: &Path, warnings: &[String]) -> Result<()> {
    let mut report = String::from("# Twine import report\n\n");
    if warnings.is_empty() {
        report.push_str("No import warnings.\n");
    } else {
        for warning in warnings {
            report.push_str("- ");
            report.push_str(warning);
            report.push('\n');
        }
    }
    crate::book::atomic_write(&root.join(REPORT), report.as_bytes())
        .context("writing Twine import report")
}

fn parse_source(input: &str) -> Result<ParsedStory> {
    let input = input.trim_start_matches('\u{feff}');
    if input.trim_start().starts_with("::") || !input.to_ascii_lowercase().contains("<tw-storydata")
    {
        parse_twee(input)
    } else {
        parse_html(input)
    }
}

fn parse_twee(input: &str) -> Result<ParsedStory> {
    // A header occupies one physical line, with optional tags and position metadata.
    let header =
        Regex::new(r"^::[ \t]*((?:\\.|[^\[\{])+?)[ \t]*(?:\[([^\]]*)\])?[ \t]*(?:\{.*\})?[ \t]*$")?;
    let escapes = Regex::new(r"\\([\[\]{}\\])")?;
    let mut title = None;
    let mut start = None;
    let mut warnings = Vec::new();
    let mut passages = Vec::new();
    let lines = input.replace("\r\n", "\n");
    let mut sections = lines.split_inclusive('\n').peekable();
    while let Some(line) = sections.next() {
        if !line.starts_with("::") {
            continue;
        }
        let parts = header
            .captures(line.trim_end())
            .context("Invalid Twee passage header")?;
        let name = escapes.replace_all(parts[1].trim(), "$1").into_owned();
        let tags = parts.get(2).map_or("", |v| v.as_str());
        let mut body = String::new();
        while sections.peek().is_some_and(|l| !l.starts_with("::")) {
            if let Some(line) = sections.next() {
                body.push_str(line);
            }
        }
        let body = body.trim_matches('\n').to_owned();
        if tags.split_whitespace().any(|t| {
            matches!(
                t,
                "script" | "stylesheet" | "Twine.private" | "Twine.system"
            )
        }) {
            warnings.push(format!("Skipped special passage `{name}` [{tags}]."));
            continue;
        }
        match name.as_str() {
            "StoryTitle" => title = Some(body.trim().to_owned()),
            "StoryData" => match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(value) => {
                    start = value
                        .get("start")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned)
                }
                Err(_) => warnings.push("Invalid StoryData. Check the entry scene.".into()),
            },
            _ => passages.push(Passage { name, text: body }),
        }
    }
    if start.is_none() && passages.iter().any(|p| p.name == "Start") {
        start = Some("Start".into());
    }
    Ok(ParsedStory {
        title: nonblank(title, "Imported Twine story"),
        start,
        passages,
        warnings,
    })
}

fn parse_html(input: &str) -> Result<ParsedStory> {
    let mut queue = BufferQueue::default();
    queue.push_back(StrTendril::from_slice(input));
    let mut tokenizer = Tokenizer::new(HtmlSink::default(), TokenizerOpts::default());
    let _ = tokenizer.feed(&mut queue);
    tokenizer.end();
    let mut sink = tokenizer.sink;
    ensure!(
        sink.stories == 1,
        "Expected one Twine story. Publish a single story instead of an archive."
    );
    ensure!(
        !sink.inside && sink.current.is_none() && !sink.skipped_passage && !sink.invalid,
        "Malformed Twine story or duplicate passage ID"
    );
    let start = sink.start.and_then(|pid| {
        if let Some(name) = sink.names.remove(&pid) {
            Some(name)
        } else {
            sink.warnings
                .push(format!("Unknown start passage ID `{pid}`."));
            None
        }
    });
    Ok(ParsedStory {
        title: nonblank(sink.title, "Imported Twine story"),
        start,
        passages: sink.passages,
        warnings: sink.warnings,
    })
}

#[derive(Default)]
struct HtmlSink {
    stories: usize,
    inside: bool,
    invalid: bool,
    ignored: bool,
    title: Option<String>,
    start: Option<String>,
    names: BTreeMap<String, String>,
    pids: BTreeSet<String>,
    passages: Vec<Passage>,
    current: Option<Passage>,
    skipped_passage: bool,
    warnings: Vec<String>,
}

impl TokenSink for HtmlSink {
    type Handle = ();
    fn process_token(&mut self, token: Token, _: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) => {
                let name = tag.name.as_ref();
                let open = tag.kind == TagKind::StartTag;
                match (name, open) {
                    ("script" | "style", true) => {
                        self.ignored = true;
                        if self.inside {
                            self.warnings
                                .push(format!("Ignored imported {name}. No code was executed."));
                        }
                        return TokenSinkResult::RawData(if name == "script" {
                            ScriptData
                        } else {
                            Rawtext
                        });
                    }
                    ("script" | "style", false) => self.ignored = false,
                    ("tw-storydata", true) => {
                        self.stories += 1;
                        self.inside = true;
                        self.title = attr(&tag, "name");
                        self.start = attr(&tag, "startnode");
                    }
                    ("tw-storydata", false) => self.inside = false,
                    ("tw-passagedata", true) if self.inside => {
                        let title = attr(&tag, "name").unwrap_or_default();
                        let pid = attr(&tag, "pid").unwrap_or_default();
                        let tags = attr(&tag, "tags").unwrap_or_default();
                        self.invalid |= self.current.is_some()
                            || self.skipped_passage
                            || pid.is_empty()
                            || !self.pids.insert(pid.clone());
                        let special = tags.split_whitespace().any(|tag| {
                            matches!(
                                tag,
                                "script" | "stylesheet" | "Twine.private" | "Twine.system"
                            )
                        });
                        if special {
                            self.skipped_passage = true;
                            self.warnings.push(format!(
                                "Skipped special passage `{title}` [{tags}]. No code was executed."
                            ));
                        } else {
                            self.names.insert(pid, title.clone());
                            self.current = Some(Passage {
                                name: title,
                                text: String::new(),
                            });
                        }
                    }
                    ("tw-passagedata", false) if self.inside => {
                        if self.skipped_passage {
                            self.skipped_passage = false;
                        } else if let Some(p) = self.current.take() {
                            self.passages.push(p)
                        } else {
                            self.invalid = true;
                        }
                    }
                    ("p" | "div" | "br" | "li", _) => {
                        if let Some(p) = &mut self.current {
                            p.text.push('\n');
                        }
                    }
                    _ => {}
                }
            }
            Token::CharacterTokens(text) if !self.ignored => {
                if let Some(p) = &mut self.current {
                    p.text.push_str(&text)
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn attr(tag: &html5ever::tokenizer::Tag, wanted: &str) -> Option<String> {
    tag.attrs
        .iter()
        .find(|attribute| attribute.name.local.as_ref() == wanted)
        .map(|attribute| attribute.value.to_string())
}

fn nonblank(value: Option<String>, default: &str) -> String {
    value
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| default.into())
}

fn parse_link(inner: &str) -> Option<(String, String)> {
    let (label, target) = if let Some((label, target)) = inner.split_once("->") {
        (label, target)
    } else if let Some((target, label)) = inner.split_once("<-") {
        (label, target)
    } else if let Some((label, target)) = inner.split_once('|') {
        (label, target)
    } else {
        (inner, inner)
    };
    let label = label.trim();
    let target = target.trim();
    (!label.is_empty() && !target.is_empty()).then(|| (label.into(), target.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_html_routes_entities_and_warns_without_executing_code() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("story.html");
        fs::write(
            &source,
            r#"<tw-storydata name="A &amp; B" startnode="2"><script>boom()</script><tw-passagedata pid="1" name="Start">Hello &amp; welcome. [[Go -&gt; End]]</tw-passagedata><tw-passagedata pid="2" name="End">Done.</tw-passagedata></tw-storydata>"#,
        )?;
        let destination = temp.path().join("book");
        let (book, warnings) = import_twine(&source, &destination)?;
        assert_eq!(book.title, "A & B");
        assert_eq!(
            StoryStructure::load(&destination)?
                .unwrap()
                .entry
                .as_deref(),
            Some("scene-002")
        );
        assert_eq!(book.scenes.len(), 2);
        assert!(
            book.scenes[0]
                .read(&destination)?
                .contains("Hello & welcome")
        );
        assert!(
            StoryStructure::load(&destination)?.unwrap().choices["scene-001"][0].to == "scene-002"
        );
        assert!(warnings.iter().any(|warning| warning.contains("script")));
        assert!(fs::read_to_string(destination.join(REPORT))?.contains("Ignored imported script"));
        Ok(())
    }

    #[test]
    fn skips_tagged_html_code_passages_and_reports_them() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("story.html");
        fs::write(
            &source,
            r#"<tw-storydata name="Inert" startnode="1"><tw-passagedata pid="1" name="Start">Safe.</tw-passagedata><tw-passagedata pid="2" name="StoryInit" tags="script">window.alert('never')</tw-passagedata><tw-passagedata pid="3" name="Theme" tags="stylesheet">body { display:none }</tw-passagedata></tw-storydata>"#,
        )?;
        let destination = temp.path().join("book");

        let (book, warnings) = import_twine(&source, &destination)?;

        assert_eq!(book.scenes.len(), 1);
        assert_eq!(book.scenes[0].title, "Start");
        assert!(warnings.iter().any(|warning| warning.contains("StoryInit")));
        assert!(warnings.iter().any(|warning| warning.contains("Theme")));
        let report = fs::read_to_string(destination.join(REPORT))?;
        assert!(report.contains("No code was executed"));
        assert!(!report.contains("window.alert"));
        Ok(())
    }

    #[test]
    fn imports_twee_and_reports_broken_links() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("story.twee");
        fs::write(
            &source,
            ":: StoryTitle\nRoutes\n\n:: StoryData\n{\"start\":\"One\"}\n\n:: One\n[[Two|Missing]]\n\n:: Two\nThe end.",
        )?;
        let destination = temp.path().join("book");
        let (book, warnings) = import_twine(&source, &destination)?;
        assert_eq!(book.title, "Routes");
        assert_eq!(
            StoryStructure::load(&destination)?
                .unwrap()
                .entry
                .as_deref(),
            Some("scene-001")
        );
        assert!(warnings.iter().any(|warning| warning.contains("Missing")));
        Ok(())
    }

    #[test]
    fn imported_reader_uses_declared_start_and_ignores_script_passages() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("route.tw");
        let story = r#":: StoryTitle
The boat
:: StoryData
{"start":"Dock"}
:: Cabin
Safe.
:: Helpers [script]
window.alert('never'); [[Fake link]]
:: Dock [evening] {"position":"100,200"}
Choose [[Return|Cabin]] or [[Cabin<-Wait here]].
[[Dock]]
(if: $wind)[Stay]
"#;
        fs::write(&source, story)?;
        let dest = temp.path().join("out");
        fs::create_dir(&dest)?;
        let (book, warnings) = import_twine(&source, &dest)?;
        assert_eq!(book.scenes.len(), 2);
        assert_eq!(fs::read_to_string(&source)?, story);
        assert!(warnings.iter().any(|w| w.contains("macros")));
        assert!(warnings.iter().any(|w| w.contains("Helpers")));
        let reader = crate::Reader::load(&dest)?;
        let crate::ReaderPage::Scene {
            title,
            markdown,
            choices,
            ..
        } = reader.start()
        else {
            panic!("expected a scene")
        };
        assert_eq!(title, "Dock");
        assert!(markdown.contains("Choose Return or Wait here."));
        assert_eq!(
            choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["Return", "Wait here", "Dock"]
        );
        assert_eq!(reader.page(&choices[2].to), reader.start());
        Ok(())
    }

    #[test]
    fn malformed_or_ambiguous_imports_leave_destination_untouched() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("story");
        let out = temp.path().join("out");
        for body in [
            ":: A\nOne\n:: A\nTwo",
            "<tw-storydata><tw-passagedata name='A' pid='1'>unfinished",
            "<tw-storydata></tw-storydata><tw-storydata></tw-storydata>",
        ] {
            fs::write(&source, body)?;
            assert!(import_twine(&source, &out).is_err());
            assert!(!out.exists());
        }
        Ok(())
    }

    #[test]
    fn refuses_nonempty_relative_or_source_destination() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("story.twee");
        fs::write(&source, ":: One\nText")?;
        assert!(import_twine(&source, Path::new("relative")).is_err());
        let occupied = temp.path().join("occupied");
        fs::create_dir(&occupied)?;
        fs::write(occupied.join("keep"), "keep")?;
        assert!(import_twine(&source, &occupied).is_err());
        assert_eq!(fs::read_to_string(occupied.join("keep"))?, "keep");
        assert!(import_twine(&source, &source).is_err());
        Ok(())
    }
}
