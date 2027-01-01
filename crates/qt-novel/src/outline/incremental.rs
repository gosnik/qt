//! Optional incremental Markdown block parser. Offsets are in the exact
//! immutable UTF-8 snapshot offered to the editor, never a normalized copy.
use super::{Heading, headings};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use tree_sitter::{InputEdit, ParseOptions, Parser, Point, Tree};

#[derive(Clone, Debug)]
pub struct Edit {
    pub removed: Range<usize>,
    pub inserted: String,
}

#[derive(Clone)]
pub struct Index {
    tree: Tree,
    text: String,
}

pub struct Update {
    pub headings: Vec<Heading>,
    /// Conservative union in the new snapshot. A deletion can invalidate a
    /// zero-width boundary even when no new nodes were created.
    pub changed: Vec<Range<usize>>,
    pub reused: bool,
    pub fallback: bool,
}

fn advance(mut point: Point, text: &str) -> Point {
    for byte in text.bytes() {
        if byte == b'\n' {
            point.row += 1;
            point.column = 0;
        } else {
            point.column += 1;
        }
    }
    point
}

fn apply(index: &mut Index, edits: &[Edit], new: &str) -> Option<Vec<Range<usize>>> {
    if edits.is_empty() {
        return None;
    }
    let mut dirty: Vec<Range<usize>> = Vec::new();
    for edit in edits {
        let r = edit.removed.clone();
        if r == (0..index.text.len()) {
            return None;
        }
        let removed = index.text.get(r.clone())?;
        let start_position = advance(Point::new(0, 0), index.text.get(..r.start)?);
        let end = r.start.checked_add(edit.inserted.len())?;
        index.tree.edit(&InputEdit {
            start_byte: r.start,
            old_end_byte: r.end,
            new_end_byte: end,
            start_position,
            old_end_position: advance(start_position, removed),
            new_end_position: advance(start_position, &edit.inserted),
        });
        // Translate prior literal changes into this edit's output coordinates.
        for prev in &mut dirty {
            if prev.end <= r.start {
                continue;
            }
            if prev.start >= r.end {
                *prev = (prev.start - r.end + end)..(prev.end - r.end + end);
            } else {
                *prev = prev.start.min(r.start)..(prev.end.saturating_sub(r.end) + end);
            }
        }
        dirty.push(r.start..end);
        index.text.replace_range(r, &edit.inserted);
    }
    (index.text == new).then_some(dirty)
}

impl Index {
    /// The host discards the prior state on a session or revision gap. Verify
    /// the replay as well, so even a malformed byte edit cannot pollute a tree.
    pub fn parse(
        previous: Option<Self>,
        text: String,
        edits: &[Edit],
    ) -> Result<(Self, Update), String> {
        let (old, mut changed) = if let Some(mut index) = previous {
            let literal = apply(&mut index, edits, &text);
            let old = literal.as_ref().map(|_| index.tree);
            (old, literal.unwrap_or_default())
        } else {
            (None, Vec::new())
        };
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_md::LANGUAGE.into())
            .map_err(|e| e.to_string())?;

        let start = Instant::now();
        let mut stop = |_: &tree_sitter::ParseState| start.elapsed() > Duration::from_secs(2);
        let tree = parser
            .parse_with_options(
                &mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(),
                old.as_ref(),
                Some(ParseOptions::new().progress_callback(&mut stop)),
            )
            .ok_or("Markdown block parsing exceeded its time budget")?;
        if let Some(previous) = &old {
            changed.extend(
                previous
                    .changed_ranges(&tree)
                    .map(|r| r.start_byte..r.end_byte),
            );
            changed.sort_unstable_by_key(|r| r.start);
            changed.dedup_by(|next, prev| {
                if next.start > prev.end {
                    return false;
                }
                prev.end = prev.end.max(next.end);
                true
            });
        } else {
            changed.push(0..text.len());
        }
        let candidate = extract(&tree, &text);
        let fallback = candidate.is_none();
        let rows = match candidate {
            Some(rows) => rows,
            None => headings(&text)?,
        };
        Ok((
            Self { tree, text },
            Update {
                headings: rows,
                changed,
                reused: old.is_some(),
                fallback,
            },
        ))
    }
}

fn extract(tree: &Tree, text: &str) -> Option<Vec<Heading>> {
    // The block scanner can miss an unfinished marker at EOF or
    // treat a leading byte order mark as ordinary paragraph content.
    if text.starts_with('\u{feff}')
        || text
            .rsplit('\n')
            .next()
            .is_some_and(|line| line.trim_start().starts_with('#'))
        || tree.root_node().has_error()
        || text.contains('\r') && text.replace("\r\n", "").contains('\r')
    {
        return None;
    }
    let mut rows = Vec::new();
    let (mut byte, mut scalar) = (0, 0);
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        match node.kind() {
            "document" | "section" if cursor.goto_first_child() => continue,
            "atx_heading" | "setext_heading" => {
                // Keep indentation and closing markers. The grammar includes
                // the newline in its block, the source selection excludes it.
                let start = node
                    .start_byte()
                    .checked_sub(node.start_position().column)?;
                let fragment = text.get(start..node.end_byte())?;
                // Link references can depend on definitions in other blocks.
                if fragment.contains('[') {
                    return None;
                }
                let [mut row]: [Heading; 1] = headings(fragment).ok()?.try_into().ok()?;
                scalar += text.get(byte..start)?.chars().count();
                byte = start;
                row.line += node.start_position().row;
                row.bytes = row.bytes.start + start..row.bytes.end + start;
                row.selection = row.selection.map(|n| n + scalar);
                rows.push(row);
            }
            _ => {}
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Some(rows);
            }
        }
    }
}

#[cfg(test)]
mod tests;
