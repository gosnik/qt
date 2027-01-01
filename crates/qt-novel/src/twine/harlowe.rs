//! Conservative source navigation. This is not a Harlowe interpreter.
//! A source candidate can be displayed without being safe to rewrite.
use super::source::{TwinePassage, TwineSource};
use crate::TwineFormat;
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

#[derive(Debug, Clone)]
pub struct HarloweReference {
    pub passage: String,
    pub span: Range<usize>,
    pub target: Option<String>,
    pub conditional: bool,
    pub line: usize,
    pub construct: String,
    bare: bool,
}

impl TwineSource {
    pub fn harlowe_references(&self) -> Result<Vec<HarloweReference>> {
        ensure!(
            self.format() == TwineFormat::Harlowe339,
            "Expected Harlowe 3.3.9"
        );
        let mut refs = vec![];
        for p in self.passages().iter().filter(|p| !asset(p)) {
            scan(&p.name, &p.body, &mut refs)?;
        }
        Ok(refs)
    }
}

fn asset(p: &TwinePassage) -> bool {
    p.is_script() || p.is_stylesheet()
}

pub(super) fn literal(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars()
            .all(|c| c.is_alphanumeric() || " -_.:?!".contains(c))
        && !s.starts_with('_')
}

fn wiki(text: &str) -> Option<(&str, bool)> {
    let (target, bare) = if let Some((_, target)) = text.rsplit_once("->") {
        (target, false)
    } else if let Some((target, _)) = text.split_once("<-") {
        (target, false)
    } else {
        (text, true)
    };
    literal(target).then_some((target, bare))
}

fn quoted(s: &str) -> Option<&str> {
    let q = s.chars().next()?;
    if !matches!(q, '\'' | '"') {
        return None;
    }
    let value = s.strip_prefix(q)?.strip_suffix(q)?;
    literal(value).then_some(value)
}

/// Find the matching outer close, never resuming inside an argument. A
/// malformed argument or opaque syntax consumes the rest conservatively.
fn argument_end(args: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (index, byte) in args.bytes().enumerate() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(index),
            b')' => depth -= 1,
            b'`' | b'\\' | b'[' | b']' | b'<' => return None,
            _ => {}
        }
    }
    None
}

// Skip complete opaque regions, including quoted attributes. If a delimiter
// is missing, retain one unresolved span instead of scanning inside it.
fn opaque_end(tail: &str) -> Option<usize> {
    if tail.starts_with('`') {
        let width = tail.bytes().take_while(|b| *b == b'`').count();
        let mut i = width;
        while let Some(offset) = tail[i..].find('`') {
            i += offset;
            let count = tail[i..].bytes().take_while(|b| *b == b'`').count();
            i += count;
            if count == width {
                return Some(i);
            }
        }
        return None;
    }
    if let Some(rest) = tail.strip_prefix("<!--") {
        return rest.find("-->").map(|at| at + 7);
    }
    let tag = tail.strip_prefix('<')?.trim_start_matches('/');
    if !tag.as_bytes().first()?.is_ascii_alphabetic() {
        return Some(1);
    }
    let mut quote = None;
    for (at, b) in tail.bytes().enumerate().skip(1) {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if matches!(b, b'"' | b'\'') {
            quote = Some(b);
        } else if b == b'>' {
            let name = tag
                .split([' ', '\t', '\r', '\n', '>', '/'])
                .next()?
                .to_ascii_lowercase();
            if !tail.starts_with("</")
                && matches!(name.as_str(), "script" | "style" | "textarea" | "title")
            {
                let end = format!("</{name}>");
                return tail[at + 1..]
                    .find(&end)
                    .map(|length| at + 1 + length + end.len());
            }
            return Some(at + 1);
        }
    }
    None
}

fn scan(name: &str, body: &str, refs: &mut Vec<HarloweReference>) -> Result<()> {
    let mut at = 0;
    let mut line = 1;
    let mut hooks = 0usize;
    let mut parens = 0usize;
    let mut opaque = false;
    while at < body.len() {
        let tail = &body[at..];
        let mut length = tail.chars().next().unwrap().len_utf8();
        let mut found = None;
        if let Some(inner) = tail.strip_prefix("[[") {
            if let Some((inside, _)) = inner.split_once("]]") {
                length = inside.len() + 4;
                found = Some(("link", wiki(inside)));
            } else {
                break;
            }
        } else if tail.starts_with('(') {
            let mut handled = false;
            if let Some(end) = tail.bytes().take(32).position(|c| c == b':') {
                let key = &tail[1..end];
                let kind = key.to_ascii_lowercase().replace(['-', '_'], "");
                if matches!(
                    kind.as_str(),
                    "goto" | "linkgoto" | "display" | "redirect" | "linkstorylet"
                ) {
                    let args = &tail[2 + key.len()..];
                    let close = argument_end(args);
                    let closed = close.is_some();
                    let end = close.unwrap_or(args.len());
                    length = key.len() + 2 + end + usize::from(closed);
                    let raw = args[..end].trim();
                    let target = if !closed || kind == "linkstorylet" {
                        None
                    } else if kind == "linkgoto" {
                        raw.split_once(',').and_then(|(label, to)| {
                            quoted(label.trim()).and_then(|_| quoted(to.trim()))
                        })
                    } else {
                        quoted(raw)
                    };
                    found = Some((key, target.map(|s| (s, false))));
                    handled = true;
                }
            }
            if !handled {
                parens += 1;
            }
        } else {
            match tail.as_bytes()[0] {
                b'[' => hooks += 1,
                b']' => hooks = hooks.saturating_sub(1),
                b')' => parens = parens.saturating_sub(1),
                b'`' | b'<' => {
                    if let Some(end) = opaque_end(tail) {
                        length = end;
                    } else {
                        length = tail.len();
                        found = Some(("Unclosed markup", None));
                    }
                }
                b'\\' => opaque = true,
                b'\''
                    if tail.starts_with("'s ")
                        && at > 0
                        && body[..at]
                            .chars()
                            .next_back()
                            .is_some_and(char::is_alphanumeric) => {}
                b'"' | b'\'' if parens > 0 => {
                    let quote = tail.as_bytes()[0];
                    let mut escaped = false;
                    for (i, c) in tail.bytes().enumerate().skip(1) {
                        if c == quote && !escaped {
                            length = i + 1;
                            break;
                        }
                        escaped = c == b'\\' && !escaped;
                    }
                    if length == 1 {
                        opaque = true;
                    }
                }
                _ => {}
            }
        }
        if let Some((construct, target)) = found {
            ensure!(
                refs.len() < 8192,
                "Too many references for map analysis. Native source remains editable."
            );
            let target = target.filter(|_| !opaque && parens == 0);
            let (span, target, bare) = if let Some((target, bare)) = target {
                let start = target.as_ptr() as usize - body.as_ptr() as usize;
                (start..start + target.len(), Some(target.into()), bare)
            } else {
                (at..at + length, None, false)
            };
            refs.push(HarloweReference {
                passage: name.into(),
                span,
                target,
                conditional: hooks > 0,
                line,
                construct: construct.into(),
                bare,
            });
        }
        line += tail[..length].bytes().filter(|b| *b == b'\n').count();
        at += length;
    }
    Ok(())
}

pub(super) enum Targets {
    SugarCube(Box<crate::sugarcube::Story>),
    Harlowe(BTreeSet<String>),
}
impl Targets {
    pub(super) fn new(source: &TwineSource) -> Result<Self> {
        if source.format() == TwineFormat::Harlowe339 {
            Ok(Self::Harlowe(
                source
                    .passages()
                    .iter()
                    .filter(|p| asset(p))
                    .map(|p| p.name.clone())
                    .collect(),
            ))
        } else {
            Ok(Self::SugarCube(Box::new(source.sugarcube()?)))
        }
    }
    pub(super) fn retarget(
        &self,
        name: &str,
        text: &str,
        renames: &BTreeMap<String, String>,
    ) -> Result<String> {
        let assets = match self {
            Self::SugarCube(story) => return Ok(story.retarget(name, text, renames)),
            Self::Harlowe(assets) => assets,
        };
        let mut result = text.to_owned();
        if assets.contains(name) {
            return Ok(result);
        }
        let mut references = Vec::new();
        scan(name, text, &mut references)?;
        for reference in references.into_iter().rev() {
            if let Some(target) = reference.target
                && let Some(to) = renames.get(&target)
            {
                ensure!(literal(to), "Choose a plain Harlowe target name.");
                if reference.bare {
                    result.replace_range(reference.span, &format!("{target}->{to}"));
                } else {
                    result.replace_range(reference.span, to);
                }
            }
        }
        Ok(result)
    }
}
