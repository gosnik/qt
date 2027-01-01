//! Twine library HTML. Index only top-level story boundaries and metadata.
//! The single-story parser sees one member, never its neighbours.
use super::{attr, source::TwineSource};
use anyhow::{Context, Result, ensure};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
        TokenizerResult,
        states::{Rawtext, ScriptData},
    },
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, ops::Range, path::Path};

#[derive(Debug)]
pub struct ArchiveEntry {
    pub title: String,
    pub ifid: String,
    pub format: String,
    range: Range<usize>,
}

#[derive(Debug, Default)]
pub struct TwineArchive {
    entries: Vec<ArchiveEntry>,
    revision: [u8; 32],
    inside: bool,
    invalid: bool,
}

impl TokenSink for TwineArchive {
    type Handle = ();
    fn process_token(&mut self, token: Token, _: u64) -> TokenSinkResult<()> {
        if let Token::TagToken(tag) = token {
            let open = tag.kind == TagKind::StartTag;
            match (tag.name.as_ref(), open) {
                ("script", true) => return TokenSinkResult::RawData(ScriptData),
                ("style", true) => return TokenSinkResult::RawData(Rawtext),
                ("tw-storydata", true) => {
                    if self.inside || tag.self_closing || self.entries.len() >= 1024 {
                        self.invalid = true;
                        return TokenSinkResult::Continue;
                    }
                    self.inside = true;
                    let field = |key| attr(&tag, key).unwrap_or_default();
                    self.entries.push(ArchiveEntry {
                        title: field("name"),
                        ifid: field("ifid"),
                        format: format!("{} {}", field("format"), field("format-version")),
                        range: 0..0,
                    });
                }
                ("tw-storydata", false) => {
                    self.invalid |= !self.inside || !tag.attrs.is_empty() || tag.self_closing;
                    self.inside = false;
                    return TokenSinkResult::Script(());
                }
                _ => {}
            }
        }
        TokenSinkResult::Continue
    }
}

impl TwineArchive {
    pub fn open(path: &Path) -> Result<Self> {
        Self::index(&TwineSource::read_input(path)?)
    }

    fn index(text: &str) -> Result<Self> {
        let mut queue = BufferQueue::default();
        queue.push_back(StrTendril::from_slice(text));
        let mut tokenizer = Tokenizer::new(
            Self::default(),
            TokenizerOpts {
                discard_bom: false,
                ..Default::default()
            },
        );
        let mut start = 0;
        while let TokenizerResult::Script(()) = tokenizer.feed(&mut queue) {
            ensure!(
                !tokenizer.sink.invalid,
                "Malformed or oversized Twine archive"
            );
            let tail = queue.pop_front().unwrap_or_default();
            ensure!(queue.is_empty(), "Ambiguous archive boundary");
            let end = text
                .len()
                .checked_sub(tail.len())
                .context("Invalid archive boundary")?;
            queue.push_front(tail);
            let entry = tokenizer
                .sink
                .entries
                .last_mut()
                .context("Missing story header")?;
            entry.range = start..end;
            start = end;
        }
        tokenizer.end();
        let mut archive = tokenizer.sink;
        ensure!(
            !archive.inside && !archive.invalid && !archive.entries.is_empty(),
            "Expected complete Twine archive stories"
        );
        let mut ids = BTreeSet::new();
        for entry in &archive.entries {
            ensure!(
                !entry.range.is_empty()
                    && !entry.title.trim().is_empty()
                    && !entry.ifid.trim().is_empty()
                    && ids.insert(entry.ifid.trim().to_ascii_uppercase()),
                "Each archive story needs a name and a unique IFID"
            );
        }
        archive.revision = Sha256::digest(text.as_bytes()).into();
        Ok(archive)
    }

    pub fn entries(&self) -> &[ArchiveEntry] {
        &self.entries
    }

    pub fn select(&self, path: &Path, ifid: &str) -> Result<TwineSource> {
        let text = TwineSource::read_input(path)?;
        ensure!(
            Sha256::digest(text.as_bytes())[..] == self.revision,
            "Archive changed. Browse it again."
        );
        self.member(&text, ifid)
    }

    fn member(&self, text: &str, ifid: &str) -> Result<TwineSource> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.ifid == ifid)
            .context("Story IFID absent from archive")?;
        let mut source = TwineSource::parse(
            text.get(entry.range.clone())
                .context("Invalid archive range")?,
        )?;
        ensure!(
            source.metadata()["ifid"] == ifid,
            "Unexpected archive story identity"
        );
        source.disk_revision = self.revision;
        Ok(source)
    }
}

impl TwineSource {
    pub fn same_disk_revision(&self, other: &Self) -> bool {
        self.disk_revision == other.disk_revision
    }

    /// Compare the complete on-disk source set with the opened version.
    /// In-memory passage edits are checked separately at launch or export.
    pub fn matches_disk(&self, path: &Path) -> Result<bool> {
        if let Some(first) = self.parts.first() {
            return Ok(first == path && self.parts_match()?);
        }
        Ok(Sha256::digest(Self::read_input(path)?.as_bytes())[..] == self.disk_revision)
    }

    /// A reimport already has an explicitly chosen identity. Never use the
    /// previous ordinal or title, even if a library was reordered.
    pub fn open_revision(&self, path: &Path) -> Result<Self> {
        if let Some(first) = self.parts.first() {
            ensure!(first == path, "Reopen the story to change its source list");
            return Self::open_parts(&self.parts);
        }
        let text = Self::read_input(path)?;
        if text
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with("::")
        {
            return Self::parse(&text);
        }
        let archive = TwineArchive::index(&text)?;
        if archive.entries.len() == 1 {
            return Self::parse(&text);
        }
        archive.member(
            &text,
            self.metadata()["ifid"]
                .as_str()
                .context("Missing draft IFID")?,
        )
    }
}
