//! A reversible view over Markdown. Never serialize the parse tree back over
//! the author's file. Only splice the edited source interval.
use markdown::{ParseOptions, mdast::Node};
use std::ops::Range;
mod block;
mod emphasis;
mod escape;
mod footnote;
#[cfg(test)]
mod footnote_tests;
mod incremental;
mod link;
mod paragraph;
mod picture;
mod recovery;
pub use recovery::FormatHint;
mod table;
mod task;
pub use block::BlockStyle;
pub use table::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Heading(u8),
    Bold,
    Italic,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub format: Format,
    pub visible: Range<usize>,
    outer: Range<usize>,
    inner: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteJump {
    pub label: String,
    pub to_definition: bool,
    pub target: [usize; 2],
    /// Exact source label range of the reference for this destination.
    pub reference: [usize; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteEdit {
    Replace,
    Delete,
    Emphasis,
}

#[derive(Debug)]
struct NotePair {
    label: String,
    reference: Range<usize>,
    label_span: [usize; 2],
    definition: Range<usize>,
    body: [usize; 2],
}

#[derive(Debug)]
pub struct Page {
    pub text: String,
    pub marks: Vec<Mark>,
    // Source scalar of each displayed character, plus a terminal sentinel.
    positions: Vec<usize>,
    // Each range projects to one glyph at its final source scalar.
    atomic: Vec<Range<usize>>,
    first: usize,
    verbatim: bool,
    prose_blocks: bool,
    unsafe_review: Vec<Range<usize>>,
    notes: Vec<NotePair>,
    tables: Vec<table::Grid>,
    illustrations: Vec<(Range<usize>, String, String)>,
    ordered_markers: Vec<Range<usize>>,
    tasks: Vec<task::Task>,
}

fn byte(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

// A year or quantity at the start of a paragraph is ordinary prose.
// Keep incomplete ordered items on the parser path while they are typed.
fn possible_ordered_item(line: &str) -> bool {
    let bytes = line.as_bytes();
    let digits = bytes
        .iter()
        .take(10)
        .take_while(|b| b.is_ascii_digit())
        .count();
    (1..=9).contains(&digits)
        && matches!(bytes.get(digits), Some(b'.' | b')'))
        && matches!(bytes.get(digits + 1), None | Some(b' ' | b'\t'))
}

// Validate the entire tree before projecting any markers. Mixing literal and
// projected bullets in a single tree would obscure which parts can be edited.
#[derive(Clone, Copy, PartialEq)]
enum ListUse {
    Display,
    Return,
    Format,
}

// The parser may include leading indentation in the item position.
fn list_marker(source: &str, pos: &markdown::unist::Position) -> Option<usize> {
    let content = source.get(pos.start.offset..pos.end.offset)?;
    Some(pos.end.offset - content.trim_start_matches(' ').len())
}

fn list_offsets(root: &markdown::mdast::List, source: &str, usage: ListUse) -> Option<Vec<usize>> {
    // A pasted soft break can continue the same paragraph without a
    // second marker. Only flat lists may use this display-only exception.
    let continuations = usage == ListUse::Display && root.children.iter().all(block::simple_item);
    let mut offsets = Vec::new();
    let mut lists = vec![root];
    while let Some(list) = lists.pop() {
        for child in &list.children {
            let Node::ListItem(item) = child else {
                return None;
            };
            let pos = item.position.as_ref()?;
            let start = list_marker(source, pos)?;
            let line = source[start..].split(['\r', '\n']).next()?;
            let bytes = line.as_bytes();
            // Keep the author's number and delimiter as editable text.
            // Only the surrounding unordered markers need substitution.
            let marker_len = if list.ordered {
                let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
                if !(1..=9).contains(&digits) || !matches!(bytes.get(digits), Some(b'.' | b')')) {
                    return None;
                }
                offsets.push(start);
                digits + 1
            } else if matches!(bytes.first(), Some(b'-' | b'+' | b'*')) {
                offsets.push(start);
                1
            } else {
                return None;
            };
            let body = line.get(marker_len..)?.trim_start();
            if !matches!(bytes.get(marker_len), Some(b' ' | b'\t')) || item.checked.is_some() {
                return None;
            }
            let task_like = body.starts_with("[ ]")
                || body.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("[x]"));
            if task_like && (usage == ListUse::Format || task::prefix(line).is_none()) {
                return None;
            }
            let mut children = item.children.iter();
            if let Some(first) = children.next() {
                let Node::Paragraph(paragraph) = first else {
                    return None;
                };
                // A shortcut reference [x] is a link even when followed by prose.
                if task_like && !matches!(paragraph.children.first(), Some(Node::Text(_))) {
                    return None;
                }
                if (!continuations || task_like)
                    && paragraph.position.as_ref()?.end.offset > start + line.len()
                {
                    return None;
                }
                for nested in children {
                    let Node::List(sublist) = nested else {
                        return None;
                    };
                    lists.push(sublist);
                }
            }
        }
    }
    Some(offsets)
}

// Only translate authored prefixes. A soft continuation belongs to the
// same paragraph according to the parser, but has no marker of its own.
// Structural commands still require an explicit prefix on every line.
fn quote_offsets(
    quote: &markdown::mdast::Blockquote,
    source: &str,
    display: bool,
) -> Option<Vec<usize>> {
    if quote.children.is_empty()
        || !quote
            .children
            .iter()
            .all(|n| matches!(n, Node::Paragraph(_)))
    {
        return None;
    }
    let pos = quote.position.as_ref()?;
    let mut offset = pos.start.offset;
    let mut found = Vec::new();
    for line in source[offset..pos.end.offset].split_inclusive('\n') {
        let indent = line.bytes().take_while(|b| *b == b' ').count();
        if indent <= 3 && line.as_bytes().get(indent) == Some(&b'>') {
            found.push(offset + indent);
        } else if !display || quote.children.len() != 1 || found.is_empty() {
            return None;
        }
        offset += line.len();
    }
    Some(found)
}

/// Only project container markers whose complete, simple structure is known.
/// Complex lists/quotes remain literal source until their editing semantics are supported.
fn container_markers(root: &Node, source: &str) -> Vec<Option<char>> {
    let mut markers = vec![None; source.len()];
    let mut todo = vec![root];
    while let Some(node) = todo.pop() {
        match node {
            Node::List(list) => {
                if let Some(offsets) = list_offsets(list, source, ListUse::Display) {
                    for index in offsets {
                        let initial = source.as_bytes()[index];
                        if initial.is_ascii_digit() {
                            markers[index] = Some(initial as char);
                        }
                        if let Some((offset, done)) = task::prefix(&source[index..]) {
                            markers[index + offset] = Some(if done { '☑' } else { '☐' });
                        } else if !initial.is_ascii_digit() {
                            markers[index] = Some('•');
                        }
                    }
                }
                continue;
            }
            Node::Blockquote(quote) => {
                if let Some(offsets) = quote_offsets(quote, source, true) {
                    for index in offsets {
                        markers[index] = Some('│');
                    }
                }
                continue;
            }
            _ => {}
        }
        if let Some(children) = node.children() {
            todo.extend(children.iter());
        }
    }
    markers
}

// Unsupported image spellings and definitions remain editable source, but
// Page-mode review must not export their destination text.
fn unsafe_review_ranges(
    source: &str,
    safe_images: &std::collections::BTreeSet<usize>,
    definitions: Vec<Range<usize>>,
) -> Vec<Range<usize>> {
    if definitions.is_empty() && !source.contains("![") && !source.contains("]:") {
        return Vec::new();
    }
    let offsets: Vec<_> = source
        .char_indices()
        .map(|(i, _)| i)
        .chain([source.len()])
        .collect();
    let scalar = |byte| offsets.partition_point(|&v| v < byte);
    let mut ranges: Vec<_> = definitions
        .into_iter()
        .map(|r| scalar(r.start)..scalar(r.end))
        .collect();
    let mut covered_until = 0;
    for (start, _) in source.match_indices("![") {
        if start < covered_until || safe_images.contains(&start) {
            continue;
        }
        let remaining = &source[start..];
        let end = remaining.find("\n\n").map_or(source.len(), |at| start + at);
        ranges.push(scalar(start)..scalar(end));
        covered_until = end;
    }
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if trimmed.starts_with('[') && trimmed.contains("]:") {
            ranges.push(scalar(start)..scalar(start + line.len()));
        }
        start += line.len();
    }
    ranges
}

impl Page {
    pub fn plain(source: &str) -> Self {
        Self {
            text: source.into(),
            positions: (0..=source.chars().count()).collect(),
            atomic: Vec::new(),
            first: 0,
            verbatim: true,
            prose_blocks: false,
            unsafe_review: unsafe_review_ranges(source, &Default::default(), Vec::new()),
            notes: Vec::new(),
            tables: Vec::new(),
            illustrations: Vec::new(),
            marks: Vec::new(),
            ordered_markers: Vec::new(),
            tasks: Vec::new(),
        }
    }
    fn parse_tree(source: &str) -> Result<Node, String> {
        let mut opts = ParseOptions::default();
        opts.constructs.frontmatter = true;
        opts.constructs.gfm_table = true;
        opts.constructs.gfm_footnote_definition = true;
        opts.constructs.gfm_label_start_footnote = true;
        markdown::to_mdast(source, &opts).map_err(|e| e.to_string())
    }

    pub fn parse(source: &str) -> Result<Self, String> {
        // Only bypass the tree when no character can introduce a projected
        // Markdown construct. Indented lines also require the full parser.
        let plain_prose = !source.lines().any(|line| {
            line.starts_with([' ', '\t']) || line.ends_with("  ") || possible_ordered_item(line)
        }) && !source
            .bytes()
            .any(|b| (b != b'\n' && b.is_ascii_control()) || br"#*_[]|><-+=`~\&".contains(&b));
        if plain_prose {
            let mut page = Self::plain(source);
            page.verbatim = false;
            page.prose_blocks = true;
            return Ok(page);
        }
        Ok(Self::project(source, &Self::parse_tree(source)?))
    }

    fn project(source: &str, tree: &Node) -> Self {
        let mut tables = Vec::new();
        let mut markers = container_markers(tree, source);
        let mut marks = vec![];
        let mut safe_images = std::collections::BTreeSet::new();
        let mut illustrations = Vec::new();
        let mut definitions = Vec::new();
        let mut first = 0;
        let mut hidden = vec![false; source.len()];
        let offsets: Vec<_> = source
            .char_indices()
            .map(|(i, _)| i)
            .chain([source.len()])
            .collect();
        let scalar = |i| offsets.partition_point(|&v| v < i);
        let mut refs =
            std::collections::BTreeMap::<String, Vec<(Range<usize>, [usize; 2], String)>>::new();
        let mut defs = std::collections::BTreeMap::<String, Vec<(Range<usize>, [usize; 2])>>::new();
        let mut scan = vec![tree];
        while let Some(node) = scan.pop() {
            if let Some(children) = node.children() {
                scan.extend(children.iter());
            }
            match node {
                Node::FootnoteReference(note) => {
                    if let Some(pos) = &note.position {
                        let raw = &source[pos.start.offset..pos.end.offset];
                        if raw.starts_with("[^")
                            && raw.ends_with(']')
                            && !raw[2..raw.len() - 1].contains(['\\', '[', ']', '\n', '\r'])
                        {
                            refs.entry(note.identifier.clone()).or_default().push((
                                scalar(pos.start.offset)..scalar(pos.end.offset),
                                [scalar(pos.start.offset + 2), scalar(pos.end.offset - 1)],
                                raw[2..raw.len() - 1].to_owned(),
                            ));
                        }
                    }
                }
                Node::FootnoteDefinition(note) => {
                    if let (Some(pos), Some(first), Some(last)) = (
                        &note.position,
                        note.children.first().and_then(Node::position),
                        note.children.last().and_then(Node::position),
                    ) {
                        let raw = &source[pos.start.offset..pos.end.offset];
                        if raw.starts_with("[^") && raw.contains("]:") {
                            defs.entry(note.identifier.clone()).or_default().push((
                                scalar(pos.start.offset)..scalar(pos.end.offset),
                                [scalar(first.start.offset), scalar(last.end.offset)],
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        // Overlapping definitions cannot be addressed independently from a
        // selection. Include duplicate definitions in the overlap check.
        let mut ranges = defs
            .iter()
            .flat_map(|(id, rows)| rows.iter().map(move |(range, _)| (id.as_str(), range)))
            .collect::<Vec<_>>();
        ranges.sort_by_key(|(_, range)| (range.start, range.end));
        let mut safe_defs = std::collections::BTreeSet::new();
        let mut prior_end = 0;
        for (i, (id, range)) in ranges.iter().enumerate() {
            if prior_end <= range.start
                && ranges
                    .get(i + 1)
                    .is_none_or(|(_, next)| next.start >= range.end)
                && defs[*id].len() == 1
            {
                safe_defs.insert(*id);
            }
            prior_end = prior_end.max(range.end);
        }
        let mut notes = Vec::new();
        for (id, references) in refs {
            if !safe_defs.contains(id.as_str()) {
                continue;
            }
            let Some(definitions) = defs.get(&id).filter(|rows| rows.len() == 1) else {
                continue;
            };
            let (definition, body) = &definitions[0];
            for (reference, label_span, label) in references {
                notes.push(NotePair {
                    label,
                    reference,
                    label_span,
                    definition: definition.clone(),
                    body: *body,
                });
            }
        }
        notes.sort_by_key(|note| note.reference.start);
        for note in &notes {
            let reference = offsets[note.reference.start];
            let definition = offsets[note.definition.start];
            hidden[reference + 1] = true;
            hidden[definition + 1] = true;
        }
        let mut todo = vec![tree];
        while let Some(node) = todo.pop() {
            if let Some(children) = node.children() {
                todo.extend(children.iter().rev());
            }
            let Some(p) = node.position() else { continue };
            let outer = p.start.offset..p.end.offset;
            let raw = &source[outer.clone()];
            let (format, left, right) = match node {
                Node::Yaml(_) if outer.start == 0 => {
                    let end =
                        source.len() - source[outer.end..].trim_start_matches(['\r', '\n']).len();
                    hidden[..end].fill(true);
                    first = scalar(end);
                    continue;
                }
                Node::Heading(h) if raw.starts_with('#') => {
                    let n = h.depth as usize;
                    // Only one separator belongs to the opening sequence.
                    // Keep additional spaces editable, including a gap left
                    // by deleting the first word of a styled heading.
                    let prefix = n + usize::from(raw[n..].starts_with([' ', '\t']));
                    // A closing ATX sequence must be separated from the
                    // content by space or tab. Escaped and attached hashes
                    // remain ordinary visible text.
                    let end = raw.trim_end_matches([' ', '\t']).len();
                    let hashes = raw[..end].trim_end_matches('#').len();
                    let closing = hashes < end
                        && hashes > 0
                        && matches!(raw.as_bytes()[hashes - 1], b' ' | b'\t');
                    let suffix = if closing {
                        // Only the final separator belongs to the closing run.
                        // Keep a space typed just before it editable on the
                        // next frame, even before the next word is entered.
                        raw.len() - (hashes - 1).max(prefix)
                    } else {
                        0
                    };
                    (Format::Heading(h.depth), prefix, suffix)
                }
                Node::Strong(_) => (Format::Bold, 2, 2),
                Node::Emphasis(_) => (Format::Italic, 1, 1),
                Node::Table(table) => {
                    if let Some(grid) = table::Grid::read(table, source, &mut markers, scalar) {
                        tables.push(grid);
                    }
                    continue;
                }
                Node::Definition(_) => {
                    definitions.push(outer.clone());
                    continue;
                }
                Node::Image(image) if raw.starts_with("![") => {
                    let Some(close) = raw.find("](") else {
                        continue;
                    };
                    let alt = &raw[2..close];
                    if alt.is_empty()
                        || alt != image.alt
                        || alt.contains(['[', ']', '\\', '\r', '\n', '*', '_', '`'])
                    {
                        continue;
                    }
                    safe_images.insert(outer.start);
                    let destination = image.url.as_str();
                    // Match the parser's destination against the literal spelling.
                    // Never resolve an escape or entity into a different local path.
                    let link = &raw[close + 2..];
                    let tail = if let Some(inner) = link.strip_prefix('<') {
                        inner
                            .strip_prefix(destination)
                            .and_then(|t| t.strip_prefix('>'))
                    } else {
                        link.strip_prefix(destination)
                    };
                    if !destination.is_empty()
                        && destination.trim() == destination
                        && tail.is_some_and(|suffix| {
                            suffix == ")" || (image.title.is_some() && suffix.starts_with(' '))
                        })
                        && destination
                            .chars()
                            .all(|c| c.is_alphanumeric() || "/.:_-~ ()".contains(c))
                    {
                        illustrations.push((
                            scalar(outer.start + 2)..scalar(outer.start + close),
                            alt.to_owned(),
                            destination.to_owned(),
                        ));
                    }
                    (Format::Link, 2, raw.len() - close)
                }
                Node::Link(link) if raw.starts_with('[') => {
                    let Some(last) = link.children.last().and_then(Node::position) else {
                        continue;
                    };
                    (Format::Link, 1, outer.end - last.end.offset)
                }
                _ => continue,
            };
            if left + right > raw.len() {
                continue;
            }
            let inner = outer.start + left..outer.end - right;
            hidden[outer.start..inner.start].fill(true);
            hidden[inner.end..outer.end].fill(true);
            marks.push(Mark {
                format,
                visible: 0..0,
                outer: scalar(outer.start)..scalar(outer.end),
                inner: scalar(inner.start)..scalar(inner.end),
            });
        }
        let mut atomic = escape::project(source, tree, &markers, &mut hidden, &offsets, &tables);
        let mut text = String::new();
        let mut positions = Vec::new();
        let escapes = atomic.len();
        let mut tasks: Vec<task::Task> = Vec::new();
        let mut ordered_markers = Vec::new();
        let mut number_start = None;
        for (n, (i, c)) in source.char_indices().enumerate() {
            if !hidden[i] && !(c == '\r' && source.as_bytes().get(i + 1) == Some(&b'\n')) {
                if let Some(glyph @ ('☐' | '☑')) = markers[i] {
                    if c != ']' {
                        // Keep the final bracket visible so source_end covers the whole prefix.
                        let last = if c == '[' { 2 } else { 4 };
                        hidden[i..i + last].fill(true);
                        markers[i + last] = Some(glyph);
                        atomic.push(n..n + last + 1);
                        continue;
                    }
                    tasks.push(task::Task {
                        line: number_start.unwrap_or(positions.len())..usize::MAX,
                        marker: positions.len(),
                        done: glyph == '☑',
                    });
                } else if c == '\n' {
                    number_start = None;
                    if let Some(task) = tasks.last_mut()
                        && task.line.end == usize::MAX
                    {
                        task.line.end = positions.len();
                    }
                }
                text.push(markers[i].unwrap_or(c));
                if markers[i].is_some() && c.is_ascii_digit() {
                    number_start = Some(positions.len());
                    let start = text.len() - 1;
                    let digits = source[i..].bytes().take_while(u8::is_ascii_digit).count();
                    ordered_markers.push(start..start + digits);
                }
                positions.push(n);
            }
        }
        if escapes > 0 && !tasks.is_empty() {
            atomic.sort_unstable_by_key(|r| r.end);
        }
        positions.push(offsets.len() - 1);
        for mark in &mut marks {
            mark.visible = positions.partition_point(|&v| v < mark.inner.start)
                ..positions.partition_point(|&v| v < mark.inner.end);
        }
        Self {
            text,
            marks,
            positions,
            atomic,
            first,
            verbatim: false,
            prose_blocks: tree.children().is_some_and(|blocks| {
                blocks
                    .iter()
                    .all(|block| matches!(block, Node::Paragraph(_) | Node::Heading(_)))
            }),
            notes,
            tables,
            illustrations,
            ordered_markers,
            tasks,
            unsafe_review: unsafe_review_ranges(source, &safe_images, definitions),
        }
    }

    pub fn word_count(&self) -> usize {
        self.word_count_in(0..self.text.len()).unwrap_or_default()
    }

    /// Count prose in a visible UTF-8 byte range, including partial selections.
    pub fn word_count_in(&self, range: Range<usize>) -> Option<usize> {
        let excerpt = self.text.get(range.clone())?;
        let markers = self
            .ordered_markers
            .iter()
            .filter(|digits| digits.start < range.end && digits.end > range.start)
            .count();
        Some(crate::workshop::words(excerpt).saturating_sub(markers))
    }

    /// Return a simple inline image only when the source selection lies in
    /// its visible alt text. Coordinates are Unicode scalar offsets.
    pub fn illustration(&self, source_selection: [usize; 2]) -> Option<(&str, &str)> {
        let start = source_selection[0].min(source_selection[1]);
        let end = source_selection[0].max(source_selection[1]);
        let mut matches = self
            .illustrations
            .iter()
            .filter(|(range, _, _)| range.start <= start && end <= range.end);
        let (_, alt, destination) = matches.next()?;
        matches
            .next()
            .is_none()
            .then_some((alt.as_str(), destination.as_str()))
    }

    /// Resolve a reference to its definition, or a definition to all of its
    /// references in source order. A reference inside a definition takes
    /// precedence over its containing definition.
    pub fn note_jumps(&self, source_selection: [usize; 2]) -> Vec<NoteJump> {
        let start = source_selection[0].min(source_selection[1]);
        let end = source_selection[0].max(source_selection[1]);
        let contains = |range: &Range<usize>| {
            if start == end {
                range.contains(&start)
            } else {
                range.start <= start && end <= range.end
            }
        };
        if let Some(note) = self.notes.iter().find(|note| contains(&note.reference)) {
            return vec![NoteJump {
                label: note.label.clone(),
                to_definition: true,
                target: note.body,
                reference: note.label_span,
            }];
        }
        // Parsing already excluded overlapping and duplicate definitions.
        self.notes
            .iter()
            .filter(|note| contains(&note.definition))
            .map(|note| NoteJump {
                label: note.label.clone(),
                to_definition: false,
                target: note.label_span,
                reference: note.label_span,
            })
            .collect()
    }

    /// Convenience for callers that can only offer one destination.
    pub fn note_jump(&self, source_selection: [usize; 2]) -> Option<NoteJump> {
        let mut jumps = self.note_jumps(source_selection).into_iter();
        let jump = jumps.next()?;
        jumps.next().is_none().then_some(jump)
    }

    /// Whether a Page-mode selection avoids unsupported destination-bearing source.
    pub fn reviewable(&self, selection: [usize; 2]) -> bool {
        let start = selection[0].min(selection[1]);
        let end = selection[0].max(selection[1]);
        !self
            .unsafe_review
            .iter()
            .any(|range| range.start < end && start < range.end)
    }

    pub fn display(&self, raw: usize) -> usize {
        self.positions
            .partition_point(|&n| n < raw)
            .min(self.positions.len() - 1)
    }
    pub fn source(&self, visible: usize) -> usize {
        let at = self.positions[visible.min(self.positions.len() - 1)];
        self.atomic
            .binary_search_by_key(&(at + 1), |range| range.end)
            .map_or(at, |index| self.atomic[index].start)
    }

    // Keep the end of an escape after the punctuation, but before any
    // following hidden syntax such as the destination of a link.
    fn source_end(&self, visible: usize) -> usize {
        self.positions[visible.min(self.positions.len() - 1)] + 1
    }
    fn closing_heading(&self, at: usize) -> Option<&Mark> {
        // Caret mapping runs every frame. A normal text boundary has no
        // hidden source between adjacent characters, so skip the mark scan.
        let after_previous = at.checked_sub(1).map_or(0, |i| self.source_end(i));
        if self.source(at) <= after_previous {
            return None;
        }
        self.marks.iter().find(|mark| {
            matches!(mark.format, Format::Heading(_))
                && mark.visible.end == at
                && mark.inner.end < mark.outer.end
        })
    }

    pub fn selection(&self, [a, b]: [usize; 2]) -> [usize; 2] {
        if a == b {
            // Type before hidden closing hashes, but map the next visible
            // character (usually a newline) past the entire delimiter.
            let at = self
                .closing_heading(a)
                .map_or_else(|| self.source(a), |mark| mark.inner.end);
            return [at; 2];
        }
        let mut range = [self.source(a.min(b)), self.source_end(a.max(b) - 1)];
        if a > b {
            range.reverse()
        }
        range
    }

    fn note_edit_allowed(&self, left: usize, right: usize, edit: NoteEdit) -> bool {
        self.notes.iter().all(|note| {
            let check = |marker: Range<usize>, whole: &Range<usize>, allow_whole: bool| {
                let start = self.display(marker.start);
                let end = self.display(marker.end);
                let touches = if left == right {
                    start < left && left < end
                } else {
                    left < end && start < right
                };
                !touches
                    || (allow_whole
                        && left <= self.display(whole.start)
                        && right >= self.display(whole.end))
            };
            // Emphasis may wrap a complete reference. Its definition prefix
            // stays protected, even when selected in full.
            check(
                note.reference.clone(),
                &note.reference,
                edit != NoteEdit::Replace,
            ) && check(
                note.definition.start..note.body[0],
                &(note.definition.start..note.body[1]),
                edit == NoteEdit::Delete,
            )
        })
    }

    /// Translate projected container markers in a multi-line replacement back
    /// to their exact authored spelling. If rows cannot be paired without
    /// guessing, leave the document untouched.
    fn container_insert(
        &self,
        raw: &str,
        edited: &str,
        left: usize,
        right: usize,
        insert_end: usize,
    ) -> Option<String> {
        let inserted = &edited[byte(edited, left)..byte(edited, insert_end)];
        // Do not replace a projected checkbox with a literal checkbox on paste.
        if inserted.contains(['☐', '☑'])
            && self
                .tasks
                .iter()
                .any(|task| (left..right).contains(&task.marker))
        {
            return None;
        }
        if !inserted.contains(['•', '│']) {
            return Some(inserted.to_owned());
        }
        let old: Vec<char> = self.text.chars().collect();
        let new: Vec<char> = edited.chars().collect();
        let insert = &new[left..insert_end];
        let source: Vec<char> = raw.chars().collect();
        let projected: Vec<_> = (left..right)
            .filter_map(|i| {
                let glyph = old[i];
                let spelling = *source.get(self.positions[i])?;
                (matches!(glyph, '•' | '│') && matches!(spelling, '-' | '+' | '*' | '>'))
                    .then_some((i, glyph, spelling))
            })
            .collect();
        if projected.is_empty() {
            return Some(insert.iter().collect());
        }
        let lines = |chars: &[char]| {
            std::iter::once(0)
                .chain(
                    chars
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &c)| (c == '\n').then_some(i + 1)),
                )
                .collect::<Vec<_>>()
        };
        let old_lines = lines(&old);
        let new_lines = lines(&new);
        let mut result = insert.to_vec();
        let mut translated = std::collections::BTreeSet::new();
        for (index, glyph, spelling) in projected {
            let row = old_lines.partition_point(|&start| start <= index) - 1;
            let start = old_lines[row];
            let new_start = *new_lines.get(row)?;
            let target = new_start.checked_add(index - start)?;
            if target < left
                || target >= insert_end
                || new.get(target) != Some(&glyph)
                || new.get(new_start..target)? != &old[start..index]
            {
                return None;
            }
            result[target - left] = spelling;
            translated.insert(target);
        }
        // A new projected-looking marker has no proven source spelling.
        for (index, &glyph) in new.iter().enumerate().take(insert_end).skip(left) {
            if matches!(glyph, '•' | '│') {
                let start = new_lines[new_lines.partition_point(|&s| s <= index) - 1];
                if new[start..index].iter().all(|c| c.is_whitespace())
                    && !translated.contains(&index)
                {
                    return None;
                }
            }
        }
        Some(result.into_iter().collect())
    }

    // Use the actual caret to disambiguate repeated words at style boundaries.
    pub fn replace(&self, raw: &mut String, edited: &str, caret: usize) -> bool {
        // Match the suffix beyond the mutation caret first. A prefix-first
        // diff consumes repeated inserted letters on the far side of markup.
        let edited_len = edited.chars().count();
        let tail = self
            .text
            .chars()
            .rev()
            .zip(edited.chars().rev())
            .take(edited_len.saturating_sub(caret))
            .take_while(|(a, b)| a == b)
            .count();
        let left = self
            .text
            .chars()
            .zip(edited.chars())
            .take(caret.min(self.positions.len() - 1 - tail))
            .take_while(|(a, b)| a == b)
            .count();
        let right = self.positions.len() - 1 - tail;
        let Some(mut insert) = self.container_insert(raw, edited, left, right, edited_len - tail)
        else {
            return false;
        };
        let translated_container =
            insert != edited[byte(edited, left)..byte(edited, edited_len - tail)];
        let edit = if insert.is_empty() {
            NoteEdit::Delete
        } else {
            NoteEdit::Replace
        };
        if !self.note_edit_allowed(left, right, edit) {
            return false;
        }
        if left < right && insert.is_empty() {
            match self.join_emphasis(raw, edited, left, right) {
                Ok(Some(joined)) => {
                    *raw = joined;
                    return true;
                }
                Err(()) => return false,
                Ok(None) => {}
            }
        }
        let multiline = insert.contains('\n');
        if multiline && !translated_container && !self.marks.is_empty() {
            match self.styled_paragraphs(raw, edited, left..right, &insert) {
                Ok(Some(next)) => {
                    *raw = next;
                    return true;
                }
                Err(()) => return false,
                Ok(None) => {}
            }
        }
        let [mut a, mut b] = self.selection([left, right]);
        // A pipe typed into cell prose is punctuation, never a new column.
        // Encode only the inserted text. The reparse below verifies both the
        // visible result and the original grid before accepting this splice.
        if insert.contains('|') && self.cell([a, b]).is_some() {
            let preceding = &raw[..byte(raw, a)];
            let slash = insert.starts_with(['|', '\\'])
                && preceding.bytes().rev().take_while(|&c| c == b'\\').count() % 2 == 1;
            insert = insert.replace('\\', "\\\\").replace('|', "\\|");
            // A preceding literal backslash would otherwise consume the
            // first escape and expose a column delimiter.
            if slash {
                insert.insert(0, '\\');
            }
        }
        // At the start of a styled word the caret maps inside its opening
        // delimiter. Spaces belong before that delimiter, otherwise Markdown
        // treats both ends as literal text. Walk nested styles inside out.
        if left == right && !insert.is_empty() && insert.chars().all(|c| c == ' ') {
            for mark in self.marks.iter().rev() {
                if matches!(mark.format, Format::Bold | Format::Italic)
                    && mark.inner.start == a
                    && mark.visible.start == left
                {
                    a = mark.outer.start;
                    b = a;
                }
            }
        }
        for mark in &self.marks {
            let r = &mark.visible;
            if left >= r.end || right <= r.start {
                continue;
            }
            if left <= r.start
                && right >= r.end
                && (insert.is_empty() || left < r.start || right > r.end)
            {
                a = a.min(mark.outer.start);
                b = b.max(mark.outer.end);
            }
        }
        // Preserve paired markup on either side of a partial cross-style edit.
        let mut prefix = String::new();
        let mut suffix = String::new();
        if left < right {
            for mark in &self.marks {
                let r = &mark.visible;
                if left < r.start && right > r.start && right < r.end {
                    suffix.push_str(&raw[byte(raw, mark.outer.start)..byte(raw, mark.inner.start)]);
                }
                if left > r.start && left < r.end && right > r.end {
                    prefix.insert_str(
                        0,
                        &raw[byte(raw, mark.inner.end)..byte(raw, mark.outer.end)],
                    );
                }
            }
        }
        // Markdown delimiters cannot enclose leading/trailing whitespace.
        // Move a whitespace-only replacement outside surviving emphasis instead.
        if !insert.is_empty() && insert.chars().all(char::is_whitespace) && left < right {
            for mark in &self.marks {
                if !matches!(mark.format, Format::Bold | Format::Italic) {
                    continue;
                }
                let r = &mark.visible;
                if left == r.start && right < r.end && right > r.start {
                    a = a.min(mark.outer.start);
                    suffix.push_str(&raw[byte(raw, mark.outer.start)..byte(raw, mark.inner.start)]);
                }
                if left > r.start && left < r.end && right == r.end {
                    b = b.max(mark.outer.end);
                    prefix.insert_str(
                        0,
                        &raw[byte(raw, mark.inner.end)..byte(raw, mark.outer.end)],
                    );
                }
            }
        }
        let padded = if prefix.is_empty() && suffix.is_empty() && !insert.contains(['\r', '\n']) {
            self.padded_emphasis(raw, left..right, a..b, &insert)
        } else {
            None
        };
        if let Some((range, _)) = &padded {
            a = range.start;
            b = range.end;
        }
        let mut start = byte(raw, a.max(self.first));
        // Map a displayed newline back to the complete Windows line ending.
        if start > 0 && raw[..start].ends_with('\r') && raw[start..].starts_with('\n') {
            start -= 1;
        }
        // An insertion consumes neither half of an existing CRLF.
        let mut end = if a == b { start } else { byte(raw, b) };
        if left == right
            && !insert.is_empty()
            && let Some(mark) = self.closing_heading(left)
        {
            let closing = &raw[start..byte(raw, mark.outer.end)];
            // In an empty "# ###" the opening and closing delimiters
            // share a separator. New content needs a separator of its own.
            let shared = mark.visible.is_empty() && closing.starts_with('#');
            if let Some(at) = insert.find(['\r', '\n']) {
                // Keep the delimiter before the first pasted line break.
                insert.insert_str(at, closing);
                if shared && at > 0 {
                    insert.insert(at, ' ');
                }
                end = byte(raw, mark.outer.end);
            } else if shared {
                suffix.insert(0, ' ');
            }
        }
        let range = start..end;
        let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
        let insert = insert.replace("\r\n", "\n").replace('\n', newline);
        if self.first > 0 && raw.len() == start && !raw.ends_with('\n') && self.text.is_empty() {
            prefix.push_str(newline);
        }
        let mut candidate = raw.clone();
        if let Some((_, replacement)) = &padded {
            candidate.replace_range(range, replacement);
        } else {
            candidate.replace_range(range, &format!("{prefix}{insert}{suffix}"));
        }
        if raw[..start].ends_with(['_', '*']) || raw[end..].starts_with(['_', '*']) {
            // Use the actual splice, including both source characters when
            // the visible newline mapped to the LF of a CRLF pair.
            let first = raw[..start].chars().count();
            let replaced = first..first + raw[start..end].chars().count();
            if self
                .preserve_adjacent_emphasis(raw, replaced, &mut candidate, edited)
                .is_none()
            {
                return false;
            }
        }
        // A surviving container marker can become literal text when an edit
        // removes its preceding newline or inserts text before its indentation.
        // Check only the next line prefix. Ordinary prose edits never reparse.
        let mut next_marker = None;
        for (visible, glyph) in self.text.chars().enumerate().skip(right) {
            if glyph == '\n' || glyph == '\r' {
                break;
            }
            if glyph == ' ' || glyph == '\t' {
                continue;
            }
            if matches!(glyph, '•' | '│' | '☑' | '☐') {
                let at = byte(raw, self.source(visible));
                if raw[at..].starts_with(['-', '+', '*', '>']) {
                    next_marker = Some((at, glyph));
                }
            }
            break;
        }
        if let Some((at, glyph)) = next_marker {
            // The original marker must survive in the unchanged source suffix.
            // Reject rather than guessing how to join or renumber containers.
            if at < end {
                return false;
            }
            let mapped_byte = candidate.len() - (raw.len() - at);
            let mapped = candidate[..mapped_byte].chars().count();
            let Ok(next) = Self::parse(&candidate) else {
                return false;
            };
            let display = next.display(mapped);
            if next.source(display) != mapped || next.text.chars().nth(display) != Some(glyph) {
                return false;
            }
        }
        let grid = self.edited_grid(left, right, &insert);
        let touches = |mark: &Mark| {
            if left == right {
                mark.visible.start < left && left < mark.visible.end
            } else {
                mark.visible.start < right && left < mark.visible.end
            }
        };
        let touched: Vec<_> = self.marks.iter().filter(|mark| touches(mark)).collect();
        let ordinary = |c: char| c.is_alphanumeric();
        // Deleting even a plain letter at the edge of emphasis can expose
        // punctuation or a newline and turn the delimiters into visible text.
        let boundary_cut = insert.is_empty()
            && touched.iter().any(|mark| {
                matches!(mark.format, Format::Bold | Format::Italic)
                    && (mark.visible.start == left || mark.visible.end == right)
            });
        let simple = !boundary_cut
            && insert.chars().all(ordinary)
            && self
                .text
                .chars()
                .skip(left)
                .take(right - left)
                .all(ordinary)
            && touched
                .iter()
                .all(|mark| left >= mark.visible.start && right <= mark.visible.end);
        let syntax_change = insert
            .chars()
            .any(|c| "\\`*_[]#{}()<>~|=+-\n\r".contains(c))
            || self
                .text
                .chars()
                .skip(left)
                .take(right - left)
                .any(|c| "\\`*_[]#{}()<>~|=+-\n\r".contains(c));
        if padded.is_some()
            || translated_container
            || grid.is_some()
            || (!self.verbatim
                && ((!touched.is_empty() && !simple) || (!self.marks.is_empty() && syntax_change)))
        {
            let Ok(next) = Self::parse(&candidate) else {
                return false;
            };
            if (padded.is_some()
                || translated_container
                || grid.is_some()
                || !touched.is_empty()
                || (multiline
                    && self.marks.iter().any(|m| {
                        m.visible.start == left && !matches!(m.format, Format::Heading(_))
                    })))
                && next.text != edited
            {
                return false;
            }
            if let Some(grid) = grid
                && !grid.preserved_in(&next)
            {
                return false;
            }
            if !self.marks.iter().any(|m| m.format == Format::Link) {
                *raw = candidate;
                return true;
            }
            // Images can occur inside links. Index ranges by destination and
            // retain prefix maxima so nested ranges remain searchable.
            let next_len = next.text.chars().count();
            let old_len = self.text.chars().count();
            let raw_offsets: Vec<_> = raw
                .char_indices()
                .map(|(i, _)| i)
                .chain([raw.len()])
                .collect();
            let candidate_offsets: Vec<_> = candidate
                .char_indices()
                .map(|(i, _)| i)
                .chain([candidate.len()])
                .collect();
            let mut links: std::collections::BTreeMap<&str, Vec<(usize, usize)>> =
                std::collections::BTreeMap::new();
            for mark in next.marks.iter().filter(|m| m.format == Format::Link) {
                let destination = &candidate
                    [candidate_offsets[mark.inner.end]..candidate_offsets[mark.outer.end]];
                links
                    .entry(destination)
                    .or_default()
                    .push((mark.visible.start, mark.visible.end));
            }
            for ranges in links.values_mut() {
                ranges.sort_unstable_by_key(|range| range.0);
                let mut max_end = 0;
                for range in ranges {
                    max_end = max_end.max(range.1);
                    range.1 = max_end;
                }
            }
            for mark in self.marks.iter().filter(|m| m.format == Format::Link) {
                let visible = &mark.visible;
                let survivor = if visible.start < left {
                    Some(visible.start)
                } else if visible.end > right {
                    let original = visible.start.max(right);
                    next_len.checked_sub(old_len - original)
                } else {
                    None
                };
                let Some(pos) = survivor else { continue };
                let destination = &raw[raw_offsets[mark.inner.end]..raw_offsets[mark.outer.end]];
                let preserved = links.get(destination).is_some_and(|ranges| {
                    let index = ranges.partition_point(|range| range.0 <= pos);
                    index.checked_sub(1).is_some_and(|i| ranges[i].1 > pos)
                });
                if !preserved {
                    return false;
                }
            }
        }
        *raw = candidate;
        true
    }

    pub fn format(&self, raw: &str, [a, b]: [usize; 2], kind: Format) -> Option<String> {
        let mut result = raw.to_owned();
        let lo = a.min(b);
        let hi = a.max(b);
        let edit = if matches!(kind, Format::Bold | Format::Italic) {
            NoteEdit::Emphasis
        } else {
            NoteEdit::Replace
        };
        if !self.note_edit_allowed(lo, hi, edit) {
            return None;
        }
        if let Format::Heading(depth) = kind {
            let at = byte(raw, self.source(lo));
            let line = raw[..at].rfind('\n').map_or(0, |v| v + 1);

            if depth > 6 || line < byte(raw, self.first) {
                return None;
            }
            let line_index = raw[..line].chars().count();
            if self
                .notes
                .iter()
                .any(|note| note.definition.start == line_index)
            {
                return None;
            }
            let content_start = line_index
                + raw[line..]
                    .chars()
                    .take_while(|c| matches!(c, ' ' | '\t'))
                    .count();
            let old = self
                .marks
                .iter()
                .find(|m| matches!(m.format, Format::Heading(_)) && m.outer.start == content_start);
            let prefix = if depth == 0 {
                String::new()
            } else {
                format!("{} ", "#".repeat(depth as usize))
            };
            if let Some(old) = old {
                if depth == 0 {
                    result.replace_range(byte(raw, old.inner.end)..byte(raw, old.outer.end), "");
                }
                result.replace_range(
                    byte(raw, old.outer.start)..byte(raw, old.inner.start),
                    &prefix,
                );
            } else {
                result.insert_str(line, &prefix);
            }
        } else {
            return self.emphasis(raw, lo..hi, kind);
        }
        let check = Self::parse(&result).ok()?;
        (check.text == self.text && result != raw).then_some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_prose_matches_full_projection_through_ordered_item_edits() {
        for digits in ["1", "0001", "2026", "123456789", "1234567890"] {
            for suffix in [
                "",
                " boats",
                " — שלום",
                ":45",
                ".25",
                ")",
                ".",
                ") 霧",
                ". sea",
                ".\tsea",
            ] {
                let raw = format!("{digits}{suffix}\n\n123 lights.");
                let page = Page::parse(&raw).unwrap();
                let full = Page::project(&raw, &Page::parse_tree(&raw).unwrap());
                assert_eq!(format!("{page:?}"), format!("{full:?}"), "{raw:?}");
                for at in [digits.len(), raw.lines().next().unwrap().chars().count()] {
                    assert_eq!(
                        page.block_return(&raw, at),
                        full.block_return(&raw, at),
                        "{raw:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn plain_prose_fast_path_matches_projection_and_markup_edits() {
        for source in [
            "",
            "ordinary prose 123",
            "Café 世界 ٣",
            "1. one\n2. two\n\n3) three",
            "波 — Introduction.\n\n1. Café\n2. 東京",
            "The café was quiet, almost still.\n‘Look,’ she said — and waited.\n\n海 shimmered!",
            "First line.\nSecond line? Yes, indeed.",
            "First line\n*emphasis*",
            "First line\n> quote",
            "First line\n    indented",
            "  leading and trailing  ",
            "    indented code",
            "ordinary *prose*",
            "# heading",
            "a\r\nb",
            "a  \nb",
            "[link](target)",
            "- list",
            "a | b",
            "![alt](image.png)",
            "[^note]",
            "---\ntext\n---",
        ] {
            let fast = Page::parse(source).unwrap();
            let projected = Page::project(source, &Page::parse_tree(source).unwrap());
            assert_eq!(format!("{fast:?}"), format!("{projected:?}"), "{source:?}");
        }
        let mut draft = String::from("海 and sky");
        let page = Page::parse(&draft).unwrap();
        assert!(page.replace(&mut draft, "**海** and sky", 5));
        let formatted = Page::parse(&draft).unwrap();
        assert_eq!(formatted.text, page.text);
        assert_eq!(formatted.marks[0].visible, 0..1);
        assert_eq!(formatted.marks[0].format, Format::Bold);
    }

    #[test]
    fn footnotes_jump_both_ways_with_unicode_and_crlf() {
        let source = "海 note[^x].\r\n\r\n[^x]: Café 🌊\r\n";
        let page = Page::parse(source).unwrap();
        assert!(page.text.contains("note[x]"), "{}", page.text);
        let reference = source[..source.find("[^x]").unwrap()].chars().count();
        let definition = source[..source.rfind("[^x]").unwrap()].chars().count();
        let body = source[..source.find("Café").unwrap()].chars().count();
        let jump = page.note_jump([reference + 2, reference + 2]).unwrap();
        assert_eq!(
            jump,
            NoteJump {
                label: "x".into(),
                to_definition: true,
                target: [body, body + "Café 🌊".chars().count()],
                reference: [reference + 2, reference + 3],
            }
        );
        let back = page.note_jump([definition, definition + 4]).unwrap();
        assert_eq!(
            back,
            NoteJump {
                label: "x".into(),
                to_definition: false,
                target: [reference + 2, reference + 3],
                reference: [reference + 2, reference + 3],
            }
        );
        let mut raw = source.to_owned();
        let edited = page.text.replace("Café", "Cafe");
        let caret = edited.find("Cafe").unwrap() + 4;
        let caret = edited[..caret].chars().count();
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, source.replace("Café", "Cafe"));
    }

    #[test]
    fn repeated_footnotes_keep_exact_reference_destinations_and_protect_markers() {
        let source = "海 A[^x] and B[^x].\r\n\r\n[^x]: Café 🌊\r\n";
        let scalar = |byte: usize| source[..byte].chars().count();
        let refs = source
            .match_indices("[^x]")
            .take(2)
            .map(|(byte, _)| [scalar(byte + 2), scalar(byte + 3)])
            .collect::<Vec<_>>();
        let definition = scalar(source.rfind("[^x]").unwrap());
        let body = scalar(source.find("Café").unwrap());
        let page = Page::parse(source).unwrap();
        for reference in &refs {
            let jumps = page.note_jumps([reference[1], reference[0]]);
            assert_eq!(jumps.len(), 1);
            assert!(jumps[0].to_definition);
            assert_eq!(jumps[0].reference, *reference);
            assert_eq!(jumps[0].target, [body, body + "Café 🌊".chars().count()]);
            assert_eq!(
                page.note_jump([reference[0], reference[0]]),
                Some(jumps[0].clone())
            );
        }
        let back = page.note_jumps([body, body]);
        assert_eq!(
            back.iter().map(|jump| jump.target).collect::<Vec<_>>(),
            refs
        );
        assert!(
            back.iter()
                .all(|jump| !jump.to_definition && jump.reference == jump.target)
        );
        assert!(page.note_jump([definition, definition]).is_none());
        assert_eq!(page.note_jumps([definition, definition]), back);

        let mut raw = source.to_owned();
        let changed = page.text.replacen("[x]", "[y]", 1);
        let caret = changed.chars().position(|c| c == 'y').unwrap();
        assert!(!page.replace(&mut raw, &changed, caret));
        assert_eq!(raw, source);
        let changed = page.text.replace("Café", "Café!");
        let caret = changed.chars().position(|c| c == '!').unwrap() + 1;
        assert!(page.replace(&mut raw, &changed, caret));
        assert_eq!(raw, source.replace("Café", "Café!"));
    }

    #[test]
    fn reference_in_a_definition_takes_precedence_over_its_container() {
        let source = "A[^x].\n\n[^x]: See [^y].\n\n[^y]: Other.\n";
        let page = Page::parse(source).unwrap();
        let at = source.find("[^y]").unwrap() + 2;
        let at = source[..at].chars().count();
        let jump = page.note_jump([at, at]).unwrap();
        assert_eq!(jump.label, "y");
        assert!(jump.to_definition);
    }

    #[test]
    fn resolved_note_delimiters_reject_partial_edits_but_allow_body_and_deletion() {
        let source = "海[^note] text\r\n\r\n[^note]: Café 🌊\r\n";
        let page = Page::parse(source).unwrap();
        for edited in [
            page.text.replace("note]", "other]"),
            page.text.replacen("[note]", "[noXte]", 1),
            page.text.replacen("[note]", "note]", 1),
        ] {
            let caret = edited.chars().position(|c| c == ']').unwrap();
            let mut raw = source.to_owned();
            assert!(!page.replace(&mut raw, &edited, caret), "{edited:?}");
            assert_eq!(raw, source);
        }
        let label = page.text.find("note").unwrap();
        let at = page.text[..label].chars().count();
        assert!(page.format(source, [at, at + 4], Format::Bold).is_none());
        let mut raw = source.to_owned();
        let edited = page.text.replace("Café", "Cafe");
        let caret = edited[..edited.find("Cafe").unwrap() + 4].chars().count();
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, source.replace("Café", "Cafe"));
        let mut raw = source.to_owned();
        let edited = page.text.replacen("[note]", "", 1);
        assert!(page.replace(&mut raw, &edited, 1));
        assert_eq!(raw, source.replacen("[^note]", "", 1));
        let mut raw = source.to_owned();
        let edited = page.text.replace("[note]: Café 🌊", "");
        let caret = page.text[..page.text.find("[note]:").unwrap()]
            .chars()
            .count();
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, source.replace("[^note]: Café 🌊", ""));
    }

    #[test]
    fn ambiguous_missing_and_literal_footnotes_do_not_jump() {
        for source in [
            "A[^x]\n\n[^x]: one\n\n[^x]: two",
            "A[^x] without definition",
            "\\[^x]\n\n[^x]: note",
            "```\n[^x]\n```\n\n[^x]: note",
        ] {
            let page = Page::parse(source).unwrap();
            let at = source.find("[^x]").unwrap();
            let scalar = source[..at].chars().count();
            assert!(
                page.note_jump([scalar + 2, scalar + 2]).is_none(),
                "{source}"
            );
        }
    }

    #[test]
    fn illustration_requires_one_simple_source_alt() {
        let source = "🌊 ![Café 海](maps/pier.png) and ![Café 海](other.png)";
        let page = Page::parse(source).unwrap();
        let start = source[..source.find("Café").unwrap()].chars().count();
        let end = start + "Café 海".chars().count();
        assert_eq!(
            page.illustration([end, start]),
            Some(("Café 海", "maps/pier.png"))
        );
        assert_eq!(
            page.illustration([start + 1, start + 1]),
            Some(("Café 海", "maps/pier.png"))
        );
        assert_eq!(page.illustration([start, end + 1]), None);
        for raw in [
            "![a &amp; b](map.png)",
            "![a\\*b](map.png)",
            "![alt](${asset})",
            "![alt][ref]\n\n[ref]: map.png",
            "![alt](broken",
        ] {
            let page = Page::parse(raw).unwrap();
            assert_eq!(page.illustration([2, 3]), None, "{raw}");
        }
        let titled = Page::parse(r#"![Pier & quay](art/pier.png "Evening")"#).unwrap();
        assert_eq!(
            titled.illustration([3, 3]),
            Some(("Pier & quay", "art/pier.png"))
        );
    }

    #[test]
    fn named_image_paths_stay_literal_while_editing_the_caption() {
        let mut raw = "![Café](<art/海 (draft).png> \"Chart\")\r\n".to_owned();
        let p = Page::parse(&raw).unwrap();
        assert_eq!(p.illustration([6, 2]), Some(("Café", "art/海 (draft).png")));
        assert!(p.replace(&mut raw, "Pier\n", 4));
        assert_eq!(raw, "![Pier](<art/海 (draft).png> \"Chart\")\r\n");
        for target in [
            "<art/a&#32;b.png>",
            "<art/a%20b.png>",
            "< art/a.png>",
            "<art/a.png >",
        ] {
            let draft = format!("![map]({target})");
            assert_eq!(
                Page::parse(&draft).unwrap().illustration([3; 2]),
                None,
                "{draft}"
            );
        }
    }

    #[test]
    fn inline_image_alt_is_visible_and_edits_preserve_destination_and_title() {
        let source = "---\r\ntitle: 海\r\n---\r\n\r\nBefore ![Café 🌊](private/map.png \"Secret title\") after";
        let mut raw = source.to_owned();
        let page = Page::parse(&raw).unwrap();
        assert_eq!(page.text, "Before Café 🌊 after");
        let all = page.selection([0, page.text.chars().count()]);
        assert!(page.reviewable(all));
        assert!(page.reviewable([all[1], all[0]]));
        assert!(page.replace(&mut raw, "Before Harbor 🌊 after", 13));
        assert_eq!(
            raw,
            "---\r\ntitle: 海\r\n---\r\n\r\nBefore ![Harbor 🌊](private/map.png \"Secret title\") after"
        );
        assert_eq!(Page::parse(&raw).unwrap().text, "Before Harbor 🌊 after");
    }

    #[test]
    fn linked_image_keeps_both_destinations_when_alt_changes() {
        let mut raw = "Before [![chart](private.png)](outer.md) after".to_owned();
        let page = Page::parse(&raw).unwrap();
        assert_eq!(page.text, "Before chart after");
        assert!(page.replace(&mut raw, "Before diagram after", 14));
        assert_eq!(raw, "Before [![diagram](private.png)](outer.md) after");
        assert!(
            Page::parse(&raw)
                .unwrap()
                .replace(&mut raw, "Before dia gram after", 11)
        );
        assert_eq!(raw, "Before [![dia gram](private.png)](outer.md) after");
    }

    #[test]
    fn unsupported_image_and_reference_definitions_cannot_be_reviewed() {
        for source in [
            "Before ![](private/empty.png) after",
            "Before ![bad *style*](private/pic.png) after",
            "Before ![broken](private/missing",
            "![Diagram][private]\n\n[private]: private/diagram.png \"title\"",
            "[private]: private/diagram.png",
        ] {
            let page = Page::parse(source).unwrap();
            assert!(!page.reviewable([0, source.chars().count()]), "{source:?}");
            assert!(!page.reviewable([source.chars().count(), 0]), "{source:?}");
            assert!(!Page::plain(source).reviewable([0, source.chars().count()]));
        }
        let page = Page::parse("safe prose\n\n![broken](private").unwrap();
        assert!(page.reviewable([0, 4]));
    }

    #[test]
    fn image_partial_crossing_preserves_destination_or_declines_without_changes() {
        for (edited, caret) in [("befXart after", 4), ("before chXter", 10)] {
            let source = "before ![chart](private.png \"secret\") after";
            let mut raw = source.to_owned();
            let page = Page::parse(&raw).unwrap();
            if page.replace(&mut raw, edited, caret) {
                assert!(raw.contains("private.png \"secret\""), "{raw}");
                assert_eq!(Page::parse(&raw).unwrap().text, edited);
            } else {
                assert_eq!(raw, source);
            }
        }
    }

    #[test]
    fn mixed_bullet_delimiters_with_blank_line_and_code_remain_distinct() {
        let source = "- First\n+ Second\n\n> Said Ada.\n\n```text\n- raw\n```\n";
        let page = Page::parse(source).unwrap();
        assert_eq!(
            page.text,
            "• First\n• Second\n\n│ Said Ada.\n\n```text\n- raw\n```\n"
        );
        let mut raw = source.to_owned();
        assert!(page.replace(
            &mut raw,
            "• First\n• Revised\n\n│ Said Ada.\n\n```text\n- raw\n```\n",
            17
        ));
        assert_eq!(raw, source.replace("Second", "Revised"));
    }

    #[test]
    fn pasted_soft_breaks_keep_prose_inside_the_same_item_or_quote() {
        for (prefix, display, style) in [
            ("- ", "• ", BlockStyle::Bullets),
            ("+ ", "• ", BlockStyle::Bullets),
            ("* ", "• ", BlockStyle::Bullets),
            ("9) ", "9) ", BlockStyle::Numbers),
            ("> ", "│ ", BlockStyle::Quote),
        ] {
            for nl in ["\n", "\r\n"] {
                let original =
                    format!("{prefix}[***mist***](notes.md \"Fog\") now{nl}{nl}Tail café.{nl}");
                let mut raw = original.clone();
                let mut page = Page::parse(&raw).unwrap();
                let start = display.chars().count();
                for (text, caret) in [("mi海\n霧st", 5), ("mi海\n霧Xst", 6), ("mist", 2)] {
                    let edited = format!("{display}{text} now\n\nTail café.\n");
                    assert!(
                        page.replace(&mut raw, &edited, start + caret),
                        "{prefix} {text}"
                    );
                    assert_eq!(raw, original.replace("mist", &text.replace('\n', nl)));
                    page = Page::parse(&raw).unwrap();
                    assert_eq!(page.text, edited);
                    assert_eq!(page.marks.len(), 3);
                    for mark in &page.marks {
                        assert_eq!(mark.visible, start..start + text.chars().count());
                    }
                    if text.contains('\n') {
                        assert!(page.block_return(&raw, start + 3).is_none());
                        assert!(page.toggle_block(&raw, [start; 2], style).is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn multiline_paste_preserves_authored_container_spelling() {
        for (source, edited, expected) in [
            (
                "- First\n+ Second\n* Third",
                "• Alpha\n• Beta\n• Gamma",
                "- Alpha\n+ Beta\n* Gamma",
            ),
            (
                "- First\r\n  + Nested\r\n* Third",
                "• Alpha\n  • 海\n• Gamma",
                "- Alpha\r\n  + 海\r\n* Gamma",
            ),
            (
                "> First\r\n> Second",
                "│ Alpha\n│ Beta",
                "> Alpha\r\n> Beta",
            ),
        ] {
            let mut raw = source.to_owned();
            let page = Page::parse(&raw).unwrap();
            assert!(page.replace(&mut raw, edited, edited.chars().count()));
            assert_eq!(raw, expected);
            assert_eq!(Page::parse(&raw).unwrap().text, edited);
        }
    }

    #[test]
    fn ambiguous_container_paste_is_rejected_without_modifying_source() {
        let source = "- First\n+ Second\n* Third";
        for edited in [
            "• Alpha\n  • Beta\n• Gamma",
            "• Alpha\n• Extra\n• Beta\n• Gamma",
            "• Alpha\n• Gamma",
        ] {
            let mut raw = source.to_owned();
            assert!(
                !Page::parse(&raw)
                    .unwrap()
                    .replace(&mut raw, edited, edited.chars().count())
            );
            assert_eq!(raw, source);
        }
    }

    #[test]
    fn multiline_deletion_and_literal_fenced_paste_remain_editable() {
        let source = "- First\n+ Second\n* Third";
        let mut raw = source.to_owned();
        assert!(Page::parse(&raw).unwrap().replace(&mut raw, "• Third", 0));
        assert_eq!(raw, "* Third");
        let source = "- item\n\n```text\n• one\n• two\n```";
        let mut raw = source.to_owned();
        let page = Page::parse(&raw).unwrap();
        let edited = page.text.replace("• one\n• two", "• alpha\n• beta");
        assert!(page.replace(&mut raw, &edited, edited.chars().count()));
        assert_eq!(raw, "- item\n\n```text\n• alpha\n• beta\n```");
    }

    #[test]
    fn simple_list_and_quote_markers_project_reversibly() {
        for (source, rendered) in [
            ("- alpha\n+ beta\n* gamma", "• alpha\n• beta\n• gamma"),
            ("> first\n> second", "│ first\n│ second"),
            (
                "---\r\ntitle: 海\r\n---\r\n\r\n- café 🌊\r\n- two",
                "• café 🌊\n• two",
            ),
        ] {
            let page = Page::parse(source).unwrap();
            assert_eq!(page.text, rendered);
            for visible in 0..page.text.chars().count() {
                let source_index = page.source(visible);
                assert_eq!(page.display(source_index), visible);
            }
        }
        let mut raw = "---\r\ntitle: 海\r\n---\r\n\r\n- café 🌊\r\n- two".to_owned();
        let page = Page::parse(&raw).unwrap();
        assert!(page.replace(&mut raw, "• café! 🌊\n• two", 7));
        assert_eq!(raw, "---\r\ntitle: 海\r\n---\r\n\r\n- café! 🌊\r\n- two");
    }

    #[test]
    fn list_edits_preserve_or_delete_authored_markers_according_to_selection() {
        let mut raw = "- alpha\n+ beta".to_owned();
        assert!(
            Page::parse(&raw)
                .unwrap()
                .replace(&mut raw, "• omega\n• beta", 7)
        );
        assert_eq!(raw, "- omega\n+ beta");
        assert!(Page::parse(&raw).unwrap().replace(&mut raw, "• beta", 0));
        assert_eq!(raw, "+ beta");
        let mut quote = "> first\n> second".to_owned();
        assert!(
            Page::parse(&quote)
                .unwrap()
                .replace(&mut quote, "│ changed\n│ second", 9)
        );
        assert_eq!(quote, "> changed\n> second");
        let mut literal = "prose".to_owned();
        assert!(
            Page::parse(&literal)
                .unwrap()
                .replace(&mut literal, "• prose", 2)
        );
        assert_eq!(literal, "• prose");
    }

    #[test]
    fn container_boundary_edits_do_not_turn_markers_into_prose() {
        for source in [
            "> first\n> second",
            "- first\r\n+ second",
            "- parent\n  + child\n    * grandchild",
        ] {
            let page = Page::parse(source).unwrap();
            let newline = page.text.chars().position(|c| c == '\n').unwrap();
            for replacement in ["", " "] {
                let mut edited: Vec<char> = page.text.chars().collect();
                edited.splice(newline..newline + 1, replacement.chars());
                let mut raw = source.to_owned();
                assert!(
                    !page.replace(
                        &mut raw,
                        &edited.into_iter().collect::<String>(),
                        newline + replacement.len()
                    ),
                    "{source:?} with {replacement:?}"
                );
                assert_eq!(raw, source);
            }
        }

        let mut raw = "- first\n+ second".to_owned();
        let page = Page::parse(&raw).unwrap();
        assert!(page.replace(&mut raw, "• first\nsecond", 8));
        assert_eq!(raw, "- first\nsecond"); // Deliberately remove the marker.

        let mut literal = "a\n• b".to_owned();
        let page = Page::parse(&literal).unwrap();
        assert!(page.replace(&mut literal, "a• b", 1));
        assert_eq!(literal, "a• b"); // Literal glyphs remain editable.

        let mut prose = "> first\n> second".to_owned();
        let page = Page::parse(&prose).unwrap();
        assert!(page.replace(&mut prose, "│ first!\n│ second", 8));
        assert_eq!(prose, "> first!\n> second");
    }

    #[test]
    fn nested_bullets_keep_indentation_and_source_spelling() {
        let source = "- café\r\n  + nested\r\n    * deep\r\n- end";
        let page = Page::parse(source).unwrap();
        assert_eq!(page.text, "• café\n  • nested\n    • deep\n• end");
        let edited = page.text.replace("nested", "海");
        let caret = edited.split_once('海').unwrap().0.chars().count() + 1;
        let mut raw = source.to_owned();
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, source.replace("nested", "海"));
    }

    #[test]
    fn only_list_numbers_are_excluded_from_prose_counts() {
        let raw = "009) **Café** 2026\r\n010) 4 boats";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "009) Café 2026\n010) 4 boats");
        assert_eq!(page.word_count(), 4);
        assert_eq!(page.word_count_in(1..page.text.len()), Some(4));
        assert_eq!(page.word_count_in(0..2), Some(0));
        assert_eq!(crate::workshop::prose_words("In 2026. Next 10) days"), 5);
    }

    #[test]
    fn mixed_list_projection_keeps_numbering_and_emphasis_when_editing() {
        let source = "- café\r\n  1) start\r\n  12) **nested**\r\n      + deep\r\n- end";
        let page = Page::parse(source).unwrap();
        assert_eq!(
            page.text,
            "• café\n  1) start\n  12) nested\n      • deep\n• end"
        );
        let edited = page.text.replace("nested", "海");
        let caret = edited.split_once('海').unwrap().0.chars().count() + 1;
        let mut raw = source.to_owned();
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, source.replace("nested", "海"));
        assert!(
            page.toggle_block(source, [0, page.text.chars().count()], BlockStyle::Bullets)
                .is_none()
        );
    }

    #[test]
    fn complex_and_literal_markers_remain_source_text() {
        for source in [
            "\\- escaped",
            "`- inline`",
            "```\n- fenced\n```",
            "1. ordered",
            "- [x] task",
            "- outer\n  - [x] nested\n    continuation",
            "- outer\n  1. [ ] numbered task\n     continued",
            "- outer\n  - first\n    continued",
            "- outer\n\n  second paragraph",
            "> - nested",
            "[label](https://example.test/-)",
        ] {
            let page = Page::parse(source).unwrap();
            assert!(
                !page.text.contains('•') && !page.text.contains('│'),
                "{source:?}: {:?}",
                page.text
            );
        }
    }

    #[test]
    fn new_chapter_and_windows_newlines() {
        let empty = Page::parse("").unwrap();
        let mut raw = empty.format("", [0, 0], Format::Heading(1)).unwrap();
        Page::parse(&raw).unwrap().replace(&mut raw, "New", 3);
        assert_eq!(raw, "# New");
        let mut raw = "## 海\r\n\r\n[Sky](notes/sky.md)".to_owned();
        let page = Page::parse(&raw).unwrap();
        assert_eq!(page.text, "海\n\nSky");
        page.replace(&mut raw, "海!\n\nSky", 2);
        assert_eq!(raw, "## 海!\r\n\r\n[Sky](notes/sky.md)");
        Page::parse(&raw).unwrap().replace(&mut raw, "海!\nSky", 3);
        assert_eq!(raw, "## 海!\r\n[Sky](notes/sky.md)");
    }
    #[test]
    fn atx_closing_delimiters_remain_source_owned() {
        let original = "## Café 海 ### \t\r\n\r\nNext";
        let page = Page::parse(original).unwrap();
        assert_eq!(page.text, "Café 海\n\nNext");
        assert_eq!(page.selection([0, 6]), [3, 9]);
        assert_eq!(page.selection([6, 6]), [9, 9]);

        let mut edited = original.to_owned();
        assert!(page.replace(&mut edited, "Café 海🌊\n\nNext", 7));
        assert_eq!(edited, "## Café 海🌊 ### \t\r\n\r\nNext");
        let page = Page::parse(&edited).unwrap();
        let deeper = page.format(&edited, [2, 2], Format::Heading(3)).unwrap();
        assert_eq!(deeper, "### Café 海🌊 ### \t\r\n\r\nNext");
        let plain = page.format(&edited, [2, 2], Format::Heading(0)).unwrap();
        assert_eq!(plain, "Café 海🌊\r\n\r\nNext");
        assert_eq!(Page::parse(&plain).unwrap().text, page.text);
    }

    #[test]
    fn atx_empty_and_literal_hashes_do_not_lose_source() {
        let mut empty = "## ##\r\nNext".to_owned();
        let page = Page::parse(&empty).unwrap();
        assert_eq!(page.text, "\nNext");
        assert!(page.replace(&mut empty, "海\nNext", 1));
        assert_eq!(empty, "## 海 ##\r\nNext");
        for (raw, visible) in [
            ("# attached#\n", "attached#\n"),
            ("# escaped \\#\n", "escaped #\n"),
            ("# escaped \\###\n", "escaped ###\n"),
            ("# literal ### text\n", "literal ### text\n"),
        ] {
            let page = Page::parse(raw).unwrap();
            assert_eq!(page.text, visible);
            let plain = page.format(raw, [0, 0], Format::Heading(0)).unwrap();
            assert_eq!(plain, raw.strip_prefix("# ").unwrap());
            assert_eq!(Page::parse(&plain).unwrap().text, visible);
        }
    }

    #[test]
    fn typing_another_word_keeps_its_space_before_the_closing_hashes() {
        let mut raw = "## Café ##\r\nNext".to_string();
        for (text, caret) in [("Café ", 5), ("Café x", 6)] {
            let page = Page::parse(&raw).unwrap();
            let edited = format!("{text}\nNext");
            assert!(page.replace(&mut raw, &edited, caret));
            assert_eq!(Page::parse(&raw).unwrap().text, edited);
            assert_eq!(raw, format!("## {text} ##\r\nNext"));
        }
    }

    #[test]
    fn enter_after_atx_closing_sequence_keeps_it_on_the_heading() {
        for (source, edited, caret, expected) in [
            ("## Title ##\r\n", "Title\n\n", 6, "## Title ##\r\n\r\n"),
            ("## 海 ##\r\n", "海辺\n\n", 3, "## 海辺 ##\r\n\r\n"),
            ("## ##\r\n", "Hi\n\n", 3, "## Hi ##\r\n\r\n"),
        ] {
            let mut raw = source.to_owned();
            assert!(
                Page::parse(source)
                    .unwrap()
                    .replace(&mut raw, edited, caret)
            );
            assert_eq!(raw, expected);
        }
    }

    #[test]
    fn editing_and_formatting_preserve_unrelated_markdown() {
        let mut source =
            "---\ntitle: One\n---\n\n# Café 🌊\n\n**Night** and [day](local.md)".to_string();
        let page = Page::parse(&source).unwrap();
        assert_eq!(page.text, "Café 🌊\n\nNight and day");
        page.replace(&mut source, "Café 🌊\n\nLight and day", 9);
        assert_eq!(
            source,
            "---\ntitle: One\n---\n\n# Café 🌊\n\n**Light** and [day](local.md)"
        );
        let page = Page::parse(&source).unwrap();
        let changed = page.format(&source, [17, 14], Format::Italic).unwrap();
        assert!(changed.ends_with("**Light** *and* [day](local.md)"));
        let next = Page::parse(&changed).unwrap();
        assert_eq!(
            next.format(&changed, [14, 17], Format::Italic).unwrap(),
            source
        );
        let plain = page.format(&source, [2, 2], Format::Heading(0)).unwrap();
        assert_eq!(plain, source.replace("# Café", "Café"));
        assert_eq!(
            page.selection([8, 13]),
            [
                source[..source.find("Light").unwrap()].chars().count(),
                source[..source.find("** and").unwrap()].chars().count()
            ]
        );
    }
    #[test]
    fn cutting_across_styles_and_replacing_all_keeps_metadata() {
        let mut source = "---\ntitle: Keep\n---\n**abc** and *def*".to_string();
        let page = Page::parse(&source).unwrap();
        page.replace(&mut source, "abef", 2);
        assert!(source.ends_with("**ab***ef*"), "{source}");
        let mut source = "---\ntitle: Keep\n---\n# Hi\n\nA **word**".to_string();
        Page::parse(&source).unwrap().replace(&mut source, "New", 3);
        assert_eq!(source, "---\ntitle: Keep\n---\nNew");
    }
    #[test]
    fn nested_and_adjacent_link_edits_preserve_surviving_markup() {
        for (source, edited, caret, expected) in [
            (
                "start [**bright** dawn](path.md) end",
                "start Xight dawn end",
                7,
                "start [**Xight** dawn](path.md) end",
            ),
            (
                "start [**bright** dawn](path.md) end",
                "start briX end",
                10,
                "start [**bri**X](path.md) end",
            ),
            (
                "left **outer *inner* tail** right",
                "left oXner tail right",
                7,
                "left **oX*ner* tail** right",
            ),
            (
                "left **outer *inner* tail** right",
                "left outer inX right",
                14,
                "left **outer *in*X** right",
            ),
            (
                "before [abc](url.md) after",
                "befXbc after",
                4,
                "befX[bc](url.md) after",
            ),
            (
                "before [abc](url.md) after",
                "before abXter",
                10,
                "before [ab](url.md)Xter",
            ),
            (
                "[abc](one.md)[def](two.md)",
                "abef",
                2,
                "[ab](one.md)[ef](two.md)",
            ),
        ] {
            let mut raw = source.to_owned();
            Page::parse(&raw).unwrap().replace(&mut raw, edited, caret);
            assert_eq!(raw, expected);
            assert_eq!(Page::parse(&raw).unwrap().text, edited);
        }
    }

    #[test]
    fn whitespace_edges_move_outside_emphasis_and_preserve_metadata() {
        for (source, edited, caret, expected) in [
            ("**abc** def", "ab  def", 3, "**ab**  def"),
            ("**abc** def", "abX  def", 4, "**abX**  def"),
            ("**abc** def", " bc def", 1, " **bc** def"),
            (
                "---\r\ntitle: 海\r\n---\r\n\r\nbefore [abc](url.md) after",
                "befXbc after",
                4,
                "---\r\ntitle: 海\r\n---\r\n\r\nbefX[bc](url.md) after",
            ),
        ] {
            let mut raw = source.to_owned();
            Page::parse(&raw).unwrap().replace(&mut raw, edited, caret);
            assert_eq!(raw, expected);
            assert_eq!(Page::parse(&raw).unwrap().text, edited);
        }
    }

    #[test]
    fn plain_intervals_accept_markdown_and_crlf_before_surviving_link() {
        let mut raw = "words and [link](target.md)".to_owned();
        assert!(
            Page::parse(&raw)
                .unwrap()
                .replace(&mut raw, "# words and link", 2)
        );
        assert_eq!(raw, "# words and [link](target.md)");
        let mut raw = "one\r\n\r\n[link](target.md)".to_owned();
        let page = Page::parse(&raw).unwrap();
        assert!(page.replace(&mut raw, "one\nnew\n\nlink", 7));
        assert_eq!(raw, "one\r\nnew\r\n\r\n[link](target.md)");
    }

    #[test]
    fn ambiguous_page_edits_keep_the_source_intact() {
        let mut raw = "**abc** def".to_owned();
        // The pasted text would become hidden Markdown within the
        // surviving bold run. Keep the draft unchanged in this case.
        assert!(
            !Page::parse(&raw)
                .unwrap()
                .replace(&mut raw, "ab*X*  def", 6)
        );
        assert_eq!(raw, "**abc** def");
        let mut plain = "plain".to_owned();
        assert!(Page::plain(&plain).replace(&mut plain, "**text**", 8));
        assert_eq!(plain, "**text**");
    }
}
