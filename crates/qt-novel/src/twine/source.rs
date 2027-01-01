//! Lossless, inert source alongside the deliberately lossy static conversion.
use super::{attr, tokenize_html};
use anyhow::{Context, Result, ensure};
use html5ever::tokenizer::{Tag, TagKind};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::PathBuf,
};

/// Parsing is format-neutral. Structured operations opt into a precise dialect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TwineFormat {
    SugarCube2373,
    Harlowe339,
    Other,
}

#[derive(Debug)]
pub struct TwineSource {
    pub(super) parts: Vec<PathBuf>,
    /// Confirmed names in the imported revision, before local map operations.
    pub(super) external_ids: std::collections::BTreeMap<String, String>,
    pub(super) steps: Vec<super::arrange::Step>,
    pub(crate) disk_revision: [u8; 32],
    pub(super) story_range: Option<Range<usize>>,
    original: String,
    title: String,
    metadata: Value,
    pub(super) passages: Vec<TwinePassage>,
    /// Published story-level assets only. Never include the outer player code.
    scripts: Vec<String>,
    styles: Vec<String>,
}

#[derive(Debug)]
pub struct TwinePassage {
    pub(super) part: Option<usize>,
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub metadata: Value,
    pub body: String,
    /// Byte range of editable text in the original Twee. HTML entities are
    /// decoded by the tokenizer and do not map byte-for-byte to the source.
    pub body_range: Option<Range<usize>>,
    html_body: Option<Range<usize>>,
    pub(super) header_range: Option<Range<usize>>,
}

impl TwinePassage {
    /// Original UTF-8 bytes for source inspection only. For published HTML
    /// this includes the encoded entities and original line endings. Use
    /// decoded body spans for editor selections. Synthetic sheets have none.
    pub fn source_range(&self) -> Option<Range<usize>> {
        self.html_body.clone().or_else(|| self.body_range.clone())
    }
}

impl TwineSource {
    pub fn format(&self) -> TwineFormat {
        match (
            self.metadata["format"].as_str(),
            self.metadata["format-version"].as_str(),
        ) {
            (Some("SugarCube"), Some("2.37.3")) => TwineFormat::SugarCube2373,
            (Some("Harlowe"), Some("3.3.9")) => TwineFormat::Harlowe339,
            _ => TwineFormat::Other,
        }
    }
    pub fn format_label(&self) -> String {
        format!(
            "{} {}",
            self.metadata["format"].as_str().unwrap_or_default(),
            self.metadata["format-version"].as_str().unwrap_or_default()
        )
    }
    pub fn create_harlowe(path: &std::path::Path, title: &str) -> Result<Self> {
        Self::create_story(path, title, "Harlowe", "3.3.9")
    }

    /// Create a new native SugarCube 2.37.3 Twee story without overwriting files.
    pub fn create_sugarcube(path: &std::path::Path, title: &str) -> Result<Self> {
        Self::create_story(path, title, "SugarCube", "2.37.3")
    }

    fn create_story(
        path: &std::path::Path,
        title: &str,
        format: &str,
        version: &str,
    ) -> Result<Self> {
        let title = title.trim();
        ensure!(
            !title.is_empty() && !title.starts_with("::") && !title.chars().any(char::is_control),
            "Enter a one-line story title"
        );
        let id = rand::random::<u128>();
        let id = (id & !(0xf000u128 << 64 | 3u128 << 62)) | 0x4000u128 << 64 | 2u128 << 62;
        let hex = format!("{id:032X}");
        let ifid = format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        );
        let data = json!({"ifid":ifid,"format":format,"format-version":version,"start":"Start"});
        let source = format!(
            ":: StoryTitle\n{title}\n\n:: StoryData\n{data}\n\n:: Start {{\"position\":\"100,100\",\"size\":\"100,100\"}}\n"
        );
        let result = Self::parse(&source)?;
        crate::package::new_edition(path, "twee", source.as_bytes())?;
        Ok(result)
    }

    pub fn original(&self) -> &str {
        &self.original
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn metadata(&self) -> &Value {
        &self.metadata
    }
    pub fn passages(&self) -> &[TwinePassage] {
        &self.passages
    }
    pub fn scripts(&self) -> &[String] {
        &self.scripts
    }
    pub fn styles(&self) -> &[String] {
        &self.styles
    }

    pub fn parse(input: &str) -> Result<Self> {
        ensure!(
            input.len() <= 16 * 1024 * 1024 && !input.contains('\0'),
            "Invalid or oversized Twine source"
        );
        let clean = input.trim_start_matches('\u{feff}');
        let story = if clean.trim_start().starts_with("::") {
            Self::twee(input, clean, &[], &[])?
        } else {
            Self::html(input)?
        };
        Self::validate(story)
    }

    pub(super) fn validate(mut story: Self) -> Result<Self> {
        let field = |key: &str| {
            story.metadata[key]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .with_context(|| format!("Missing StoryData {key}"))
        };
        let ifid = field("ifid")?;
        field("format")?;
        field("format-version")?;
        let start = story
            .metadata
            .get("start")
            .map(|_| field("start"))
            .transpose()?
            .unwrap_or("Start");
        ensure!(!story.title.trim().is_empty(), "Missing story title");
        let mut names = BTreeSet::new();
        let mut base = Sha256::new();
        base.update(ifid.as_bytes());
        base.update([0]);
        for p in &mut story.passages {
            ensure!(
                !p.name.trim().is_empty() && names.insert(p.name.as_str()),
                "Missing or duplicate passage name: {}",
                p.name
            );
            let digest = base.clone().chain_update(p.name.as_bytes()).finalize();
            p.id = format!("scene-{digest:x}");
        }
        ensure!(names.contains(start), "Missing start passage: {start}");
        Ok(story)
    }

    pub(super) fn twee(
        input: &str,
        clean: &str,
        paths: &[PathBuf],
        offsets: &[usize],
    ) -> Result<Self> {
        let header = Regex::new(
            r"^::[ \t]*((?:\\.|[^\[\{])+?)[ \t]*(?:\[([^\]]*)\])?[ \t]*(\{.*\})?[ \t]*$",
        )?;
        let escapes = Regex::new(r"\\([\[\]{}\\])")?;
        let mut origins = BTreeMap::new();
        let mut cursor = input.len() - clean.len();
        let mut lines = clean.split_inclusive('\n').peekable();
        let mut title = None;
        let mut metadata = None;
        let mut story_range = None;
        let mut passages = Vec::new();
        while let Some(line) = lines.next() {
            let offset = cursor;
            cursor += line.len();
            if line.trim().is_empty() {
                continue;
            }
            let parts = header
                .captures(line.trim_end())
                .with_context(|| format!("Invalid Twee header at byte {offset}"))?;
            let name = escapes.replace_all(parts[1].trim(), "$1").into_owned();
            let part = offsets.partition_point(|&at| at <= offset).checked_sub(1);
            if let Some(i) = part
                && let Some(previous) = origins.insert(name.clone(), i)
            {
                anyhow::bail!(
                    "Duplicate {name} in {} and {}",
                    paths[previous].display(),
                    paths[i].display()
                );
            }
            let start = cursor;
            while lines.peek().is_some_and(|l| !l.starts_with("::")) {
                if let Some(body_line) = lines.next() {
                    cursor += body_line.len();
                }
            }
            let body = input[start..cursor].trim_end_matches(['\r', '\n']);
            match name.as_str() {
                "StoryTitle" => ensure!(
                    title.replace(body.trim().to_owned()).is_none(),
                    "Duplicate StoryTitle"
                ),
                "StoryData" => {
                    story_range = Some(start..start + body.len());
                    ensure!(
                        metadata
                            .replace(serde_json::from_str(body).context("Invalid StoryData")?)
                            .is_none(),
                        "Duplicate StoryData"
                    )
                }
                _ => {
                    let tags = parts
                        .get(2)
                        .map_or("", |s| s.as_str())
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect();
                    let attrs = parts
                        .get(3)
                        .map(|m| serde_json::from_str(m.as_str()))
                        .transpose()?
                        .unwrap_or(json!({}));
                    passages.push(TwinePassage {
                        part,
                        id: String::new(),
                        name,
                        tags,
                        metadata: attrs,
                        body: body.into(),
                        header_range: Some(
                            offset..offset + line.trim_end_matches(['\r', '\n']).len(),
                        ),
                        body_range: Some(start..start + body.len()),
                        html_body: None,
                    });
                }
            }
        }
        Ok(Self {
            parts: vec![],
            original: input.into(),
            steps: vec![],
            external_ids: Default::default(),
            disk_revision: Sha256::digest(input.as_bytes()).into(),
            story_range,
            title: title.context("Missing StoryTitle")?,
            metadata: metadata.context("Missing StoryData")?,
            passages,
            scripts: vec![],
            styles: vec![],
        })
    }

    fn html(input: &str) -> Result<Self> {
        let sink = tokenize_html(input, true)?;
        let mut native = sink.native.context("Missing native metadata")?;
        ensure!(
            !native.invalid
                && native.headers.len() == sink.passages.len()
                && native.ranges.len() == sink.passages.len(),
            "Ambiguous published passage markup"
        );
        let start = sink
            .start
            .and_then(|pid| sink.names.get(&pid))
            .context("Unknown Twine startnode")?;
        native.metadata["start"] = json!(start);
        native.metadata["tag-colors"] = native.colors;
        if let Some(zoom) = native.metadata["zoom"].as_str() {
            native.metadata["zoom"] = json!(zoom.parse::<serde_json::Number>()?);
        }
        let mut passages: Vec<TwinePassage> = sink
            .passages
            .into_iter()
            .zip(native.headers)
            .zip(native.ranges)
            .map(|((p, metadata), range)| {
                let tags = metadata["tags"]
                    .as_str()
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                TwinePassage {
                    part: None,
                    id: String::new(),
                    name: p.name,
                    body: p.text,
                    metadata,
                    tags,
                    body_range: None,
                    html_body: Some(range),
                    header_range: None,
                }
            })
            .collect();
        // Twine stores stylesheet text separately from passage nodes. Expose
        // it in the same editor as Twee while keeping the raw slots intact.
        let harlowe =
            native.metadata["format"] == "Harlowe" && native.metadata["format-version"] == "3.3.9";
        // Only the story's own script slots, never the outer runtime.
        let assets = native
            .styles
            .iter()
            .enumerate()
            .map(|(i, s)| ("stylesheet", i, s))
            .chain(
                native
                    .scripts
                    .iter()
                    .enumerate()
                    .filter(|_| harlowe)
                    .map(|(i, s)| ("script", i, s)),
            );
        for (kind, index, body) in assets {
            if body.trim().is_empty() {
                continue;
            }
            let mut name = format!("Story {kind} {}", index + 1);
            while passages.iter().any(|p| p.name == name) {
                name.push('_');
            }
            passages.push(TwinePassage {
                part: None,
                id: String::new(),
                name,
                tags: vec![kind.into()],
                metadata: json!({}),
                body: body.trim_end_matches(['\r', '\n']).into(),
                body_range: None,
                html_body: None,
                header_range: None,
            });
        }
        Ok(Self {
            parts: vec![],
            original: input.into(),
            steps: vec![],
            external_ids: Default::default(),
            disk_revision: Sha256::digest(input.as_bytes()).into(),
            story_range: None,
            title: sink.title.context("Missing Twine title")?,
            metadata: native.metadata,
            passages,
            scripts: native.scripts,
            styles: native.styles,
        })
    }
}

#[derive(Default)]
pub(super) struct Html {
    pub(super) ranges: Vec<Range<usize>>,
    metadata: Value,
    colors: Value,
    headers: Vec<Value>,
    scripts: Vec<String>,
    styles: Vec<String>,
    script: bool,
    invalid: bool,
}

impl Html {
    pub(super) fn tag(&mut self, tag: &Tag, inside: bool, passage: bool) {
        let name = tag.name.as_ref();
        let open = tag.kind == TagKind::StartTag;
        if passage
            && (name != "tw-passagedata" || open || !tag.attrs.is_empty() || tag.self_closing)
        {
            self.invalid = true;
        }
        if !open {
            return;
        }
        let attrs = || {
            Value::Object(
                tag.attrs
                    .iter()
                    .map(|a| (a.name.local.to_string(), json!(a.value.as_ref())))
                    .collect(),
            )
        };
        match name {
            "tw-storydata" => {
                self.metadata = attrs();
                self.colors = json!({});
            }
            "tw-passagedata" if inside => self.headers.push(attrs()),
            "tw-tag" if inside => {
                if let (Some(key), Some(color)) = (attr(tag, "name"), attr(tag, "color")) {
                    self.colors[key] = json!(color);
                }
            }
            "script" | "style" if inside => {
                self.script = name == "script";
                if self.script {
                    self.scripts.push(String::new());
                } else {
                    self.styles.push(String::new());
                }
            }
            _ => {}
        }
    }

    pub(super) fn raw(&mut self, text: &str) {
        let items = if self.script {
            &mut self.scripts
        } else {
            &mut self.styles
        };
        if let Some(last) = items.last_mut() {
            last.push_str(text);
        }
    }
}
