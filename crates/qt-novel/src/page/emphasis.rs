//! Toggle emphasis by splicing delimiters, never by rewriting Markdown nodes.
use super::{Format, Mark, Node, Page, Range, byte};

#[cfg(test)]
mod delete_tests;
mod runs;

fn in_paragraph(root: &Node, from: usize, to: usize) -> bool {
    let mut nodes = vec![root];
    while let Some(node) = nodes.pop() {
        if node
            .position()
            .is_some_and(|p| p.start.offset > from || p.end.offset < to)
        {
            continue;
        }
        if matches!(node, Node::Paragraph(_)) {
            return true;
        }
        if let Some(children) = node.children() {
            nodes.extend(children);
        }
    }
    false
}

// Underscores between letters become literal Markdown. Only switch the
// affected pair to asterisks when moving a boundary inside a word.
fn inside_word(raw: &str, at: usize) -> bool {
    raw[..at].ends_with(char::is_alphanumeric) && raw[at..].starts_with(char::is_alphanumeric)
}

fn stacked(outer: &Mark, inner: &Mark) -> bool {
    matches!(
        (outer.format, inner.format),
        (Format::Bold, Format::Italic) | (Format::Italic, Format::Bold)
    ) && outer.inner == inner.outer
        && outer.visible == inner.visible
}

impl Page {
    // A style cannot open outside a link or another style and close
    // inside it. Split at crossed edges, leaving complete runs intact.
    fn emphasis_parts(&self, start: usize, end: usize, kind: Format) -> Vec<Range<usize>> {
        let mut cuts = Vec::new();
        for mark in &self.marks {
            if mark.format == kind || matches!(mark.format, Format::Heading(_)) {
                continue;
            }
            let v = &mark.visible;
            if v.start < start && start < v.end && v.end < end {
                cuts.push(v.end);
            } else if start < v.start && v.start < end && end < v.end {
                cuts.push(v.start);
            } else {
                continue;
            }
            // Image alt text cannot contain projected emphasis.
            if mark.format == Format::Link && mark.inner.start != mark.outer.start + 1 {
                return Vec::new();
            }
        }
        if cuts.is_empty() {
            return Vec::new();
        }
        cuts.sort_unstable();
        cuts.dedup();
        cuts.push(end);
        let mut left = start;
        let mut parts = Vec::new();
        for right in cuts {
            let segment = &self.text[byte(&self.text, left)..byte(&self.text, right)];
            let trimmed = segment.trim();
            if !trimmed.is_empty() {
                let first = left + segment.chars().take_while(|c| c.is_whitespace()).count();
                parts.push(first..first + trimmed.chars().count());
            }
            left = right;
        }
        parts
    }

    /// Match the toolbar to a single run or a style split at inline boundaries.
    pub fn has_format(&self, [a, b]: [usize; 2], kind: Format) -> bool {
        let (start, end) = (a.min(b), a.max(b));
        if self
            .marks
            .iter()
            .any(|m| m.format == kind && m.visible.start <= start && end <= m.visible.end)
        {
            return true;
        }
        if start == end || !matches!(kind, Format::Bold | Format::Italic) {
            return false;
        }
        if let Some(cells) = self.table_content(start..end) {
            // Test only the selected ink in each cell. Do not require bold
            // or italic on separators, alignment rules or padding.
            let mut marks = self.marks.iter().filter(|m| m.format == kind).peekable();
            let mut through = 0;
            let mut selected = false;
            let mut chars = self.text.chars().enumerate();
            for cell in cells {
                for (pos, c) in chars.by_ref().take_while(|(pos, _)| *pos < cell.end) {
                    if pos < cell.start || c.is_whitespace() {
                        continue;
                    }
                    selected = true;
                    while let Some(mark) = marks.next_if(|m| m.visible.start <= pos) {
                        through = through.max(mark.visible.end);
                    }
                    if through <= pos {
                        return false;
                    }
                }
            }
            return selected;
        }
        // A selection may cover multiple runs inside separate links or
        // emphasis spans. Ignore only the spaces between styled words.
        let mut cursor = start;
        let mut chars = self.text.chars().skip(start);
        let mut covered = false;
        for m in self.marks.iter().filter(|m| m.format == kind) {
            if m.visible.start >= end {
                break;
            }
            if m.visible.end <= cursor {
                continue;
            }
            if chars
                .by_ref()
                .take(m.visible.start.saturating_sub(cursor))
                .any(|c| !c.is_whitespace())
            {
                return false;
            }
            let next = m.visible.end.min(end);
            if next == end {
                return true;
            }
            chars
                .by_ref()
                .take(next - cursor.max(m.visible.start))
                .for_each(drop);
            cursor = next;
            covered = true;
        }
        covered && chars.take(end - cursor).all(char::is_whitespace)
    }

    /// A pasted phrase may begin or end with whitespace that would make
    /// Markdown delimiters literal. Move only the padding that directly
    /// touches an emphasis boundary. Never cross a link or other markup.
    pub(super) fn padded_emphasis(
        &self,
        raw: &str,
        visible: Range<usize>,
        source: Range<usize>,
        insert: &str,
    ) -> Option<(Range<usize>, String)> {
        // A deletion can expose spaces that were *inside* a phrase. Move
        // them across only the delimiters directly touching the cut.
        let deleting = insert.is_empty() && !visible.is_empty();
        let leading = deleting || insert.starts_with(char::is_whitespace);
        let trailing = deleting || insert.ends_with(char::is_whitespace);
        if !deleting && (!(leading || trailing) || insert.trim().is_empty()) {
            return None;
        }
        let mut range = source.clone();
        for mark in self.marks.iter().rev() {
            if !matches!(mark.format, Format::Bold | Format::Italic)
                || visible.start < mark.visible.start
                || visible.end > mark.visible.end
            {
                continue;
            }
            if leading && mark.visible.start == visible.start && mark.inner.start == range.start {
                range.start = mark.outer.start;
            }
            if trailing && mark.visible.end == visible.end && mark.inner.end == range.end {
                range.end = mark.outer.end;
            }
        }
        if range == source {
            return None;
        }
        if deleting {
            let start = byte(raw, source.start);
            let end = byte(raw, source.end);
            let space = |c: char| c.is_whitespace() && !matches!(c, '\r' | '\n');
            if range.start < source.start {
                let padding = &raw[end..];
                let padding = &padding[..padding.len() - padding.trim_start_matches(space).len()];
                if padding.is_empty() {
                    return None;
                }
                let open = &raw[byte(raw, range.start)..start];
                range.end += padding.chars().count();
                return Some((range, format!("{padding}{open}")));
            }
            let padding = &raw[..start];
            let padding = &padding[padding.trim_end_matches(space).len()..];
            if padding.is_empty() {
                return None;
            }
            let close = &raw[end..byte(raw, range.end)];
            range.start -= padding.chars().count();
            return Some((range, format!("{close}{padding}")));
        }
        let left = if range.start < source.start {
            insert.len() - insert.trim_start().len()
        } else {
            0
        };
        let right = if range.end > source.end {
            insert.trim_end().len()
        } else {
            insert.len()
        };
        let open = &raw[byte(raw, range.start)..byte(raw, source.start)];
        let close = &raw[byte(raw, source.end)..byte(raw, range.end)];
        Some((
            range,
            [
                &insert[..left],
                open,
                &insert[left..right],
                close,
                &insert[right..],
            ]
            .concat(),
        ))
    }

    /// Removing a gap can turn _word_ into an intraword literal. Keep
    /// valid delimiters verbatim. Only repair a pair immediately outside
    /// the splice, and require every surviving style to keep its range.
    pub(super) fn preserve_adjacent_emphasis(
        &self,
        raw: &str,
        replaced: Range<usize>,
        candidate: &mut String,
        edited: &str,
    ) -> Option<()> {
        let adjacent = |m: &&super::Mark| {
            matches!(m.format, Format::Italic | Format::Bold)
                && (m.outer.end == replaced.start || m.outer.start == replaced.end)
        };
        if !self.marks.iter().any(|m| adjacent(&m)) {
            return Some(());
        }
        let old_len = raw.chars().count();
        let new_len = candidate.chars().count();
        let shift = |at: usize| new_len.checked_sub(old_len.checked_sub(at)?);
        let rebase = |span: &Range<usize>| {
            if span.end <= replaced.start {
                Some(span.clone())
            } else if span.start >= replaced.end {
                Some(shift(span.start)?..shift(span.end)?)
            } else if span.start <= replaced.start && span.end >= replaced.end {
                Some(span.start..shift(span.end)?)
            } else {
                None
            }
        };
        let parsed = Self::parse(candidate).ok()?;
        let mut changed = false;
        for mark in self.marks.iter().filter(adjacent) {
            let outer = rebase(&mark.outer)?;
            if parsed
                .marks
                .iter()
                .any(|m| m.format == mark.format && m.outer == outer)
            {
                continue;
            }
            let (original, replacement) = if mark.format == Format::Bold {
                ("__", "**")
            } else {
                ("_", "*")
            };
            let start = byte(candidate, outer.start);
            let end = byte(candidate, outer.end);
            if !candidate.get(start..end)?.starts_with(original)
                || !candidate.get(start..end)?.ends_with(original)
            {
                return None;
            }
            candidate.replace_range(end - original.len()..end, replacement);
            candidate.replace_range(start..start + original.len(), replacement);
            changed = true;
        }
        if changed {
            let next = Self::parse(candidate).ok()?;
            if next.text != edited || next.marks.len() != self.marks.len() {
                return None;
            }
            let mut i = 0;
            while i < self.marks.len() {
                let (before, after) = (&self.marks[i], &next.marks[i]);
                if rebase(&before.outer)? != after.outer {
                    return None;
                }
                if before.format != after.format {
                    // Changing __*word*__ to ***word*** reverses Markdown's
                    // nesting order. Both styles must still wrap exactly
                    // the same source content, with no syntax between them.
                    let old_inner = self.marks.get(i + 1)?;
                    let new_inner = next.marks.get(i + 1)?;
                    if !adjacent(&before)
                        || !stacked(before, old_inner)
                        || !stacked(after, new_inner)
                        || rebase(&old_inner.inner)? != new_inner.inner
                    {
                        return None;
                    }
                    i += 1;
                }
                i += 1;
            }
        }
        Some(())
    }

    /// Join two adjacent runs after deleting their intervening source text.
    /// Reparse the splice before accepting it, since adjacent Markdown
    /// delimiters can otherwise become literal text or bind differently.
    pub(super) fn join_emphasis(
        &self,
        raw: &str,
        edited: &str,
        left: usize,
        right: usize,
    ) -> Result<Option<String>, ()> {
        if left >= right || right > self.text.chars().count() {
            return Ok(None);
        }
        let mut pairs = Vec::new();
        for (i, a) in self.marks.iter().enumerate().filter(|(_, m)| {
            matches!(m.format, Format::Bold | Format::Italic) && m.visible.end == left
        }) {
            for (j, b) in self
                .marks
                .iter()
                .enumerate()
                .filter(|(_, m)| m.format == a.format && m.visible.start == right)
            {
                if a.outer.end <= b.outer.start {
                    // One match per style. Repeated nested delimiters of the
                    // same style give no unique pairing across the gap.
                    if pairs.iter().any(|&(_, _, format)| format == a.format) {
                        return Err(());
                    }
                    pairs.push((i, j, a.format));
                }
            }
        }
        if pairs.is_empty() {
            return Ok(None);
        }
        // A whole word can be both bold and italic. Take its content once,
        // even if the two words nest the same styles in opposite orders.
        let stack = |index: usize, shared: Option<usize>| {
            let first = &self.marks[index];
            let second = if let Some(other) = shared {
                &self.marks[other]
            } else if let Some(extra) = self
                .marks
                .iter()
                .find(|m| stacked(first, m) || stacked(m, first))
            {
                extra
            } else {
                return Ok((first, first, None));
            };
            let extra = shared.is_none().then_some(second);
            if stacked(first, second) {
                Ok((first, second, extra))
            } else if stacked(second, first) {
                Ok((second, first, extra))
            } else {
                Err(())
            }
        };
        let (a, left_content, left_extra) = stack(pairs[0].0, pairs.get(1).map(|p| p.0))?;
        let (b, right_content, right_extra) = stack(pairs[0].1, pairs.get(1).map(|p| p.1))?;
        let offsets = |text: &str| {
            text.char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect::<Vec<_>>()
        };
        let raw_offsets = offsets(raw);
        let slice = |start, end| {
            let start = *raw_offsets.get(start).ok_or(())?;
            let end = *raw_offsets.get(end).ok_or(())?;
            raw.get(start..end).ok_or(())
        };
        let gap = slice(a.outer.end, b.outer.start)?;
        let selected = &self.text[byte(&self.text, left)..byte(&self.text, right)];
        // Page presents a Windows line ending as one selectable newline.
        // Any other discrepancy can indicate hidden markup in the gap.
        if gap != selected && gap.replace("\r\n", "\n") != selected {
            return Err(());
        }
        let delimiter = |mark: &Mark| {
            let open = slice(mark.outer.start, mark.inner.start)?;
            let close = slice(mark.inner.end, mark.outer.end)?;
            if open != close
                || !matches!(
                    (mark.format, open),
                    (Format::Bold, "**" | "__") | (Format::Italic, "*" | "_")
                )
            {
                return Err(());
            }
            Ok(open)
        };
        for mark in [a, b, left_content, right_content] {
            delimiter(mark)?;
        }
        let parse_join = |result: String| {
            let next = Self::parse(&result).map_err(|_| ())?;
            (next.text == edited).then_some((result, next)).ok_or(())
        };
        let (result, next) = if let Some(extra) = left_extra.or(right_extra) {
            // Keep the shared style outside. An extra style belongs only to
            // its original word, even when it used to be the outer mark.
            let shared = delimiter(&self.marks[pairs[0].0])?;
            let local = delimiter(extra)?;
            let build = |local: &str| {
                let mut result = String::with_capacity(raw.len());
                result.push_str(&raw[..raw_offsets[a.outer.start]]);
                result.push_str(shared);
                for (content, extra) in [(left_content, left_extra), (right_content, right_extra)] {
                    let token = if extra.is_some() { local } else { "" };
                    result.push_str(token);
                    result.push_str(slice(content.inner.start, content.inner.end)?);
                    result.push_str(token);
                }
                result.push_str(shared);
                result.push_str(&raw[raw_offsets[b.outer.end]..]);
                parse_join(result)
            };
            match build(local) {
                Err(()) if local.starts_with('_') => build(if extra.format == Format::Bold {
                    "**"
                } else {
                    "*"
                })?,
                joined => joined?,
            }
        } else {
            let mut result = String::with_capacity(raw.len());
            result.push_str(&raw[..raw_offsets[left_content.inner.end]]);
            result.push_str(slice(right_content.inner.start, right_content.inner.end)?);
            result.push_str(slice(left_content.inner.end, a.outer.end)?);
            result.push_str(&raw[raw_offsets[b.outer.end]..]);
            parse_join(result)?
        };

        let mut expected_text = self.text.clone();
        expected_text.replace_range(byte(&self.text, left)..byte(&self.text, right), "");
        if expected_text != edited {
            return Err(());
        }
        let rebase = |pos: usize| {
            if pos <= left {
                pos
            } else {
                pos.saturating_sub(right - left).max(left)
            }
        };
        let key = |format: Format, start: usize, end: usize| {
            let (kind, depth) = match format {
                Format::Heading(n) => (0, n),
                Format::Bold => (1, 0),
                Format::Italic => (2, 0),
                Format::Link => (3, 0),
            };
            (start, end, kind, depth)
        };
        let mut expected: Vec<_> = self
            .marks
            .iter()
            .enumerate()
            .filter(|(index, _)| !pairs.iter().any(|(i, j, _)| index == i || index == j))
            .map(|(_, m)| key(m.format, rebase(m.visible.start), rebase(m.visible.end)))
            .collect();
        for (_, _, format) in pairs {
            expected.push(key(format, a.visible.start, rebase(b.visible.end)));
        }
        let mut actual: Vec<_> = next
            .marks
            .iter()
            .map(|m| key(m.format, m.visible.start, m.visible.end))
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        if expected != actual {
            return Err(());
        }
        // A link's destination and title must survive the splice unchanged.
        let mut old_links: Vec<_> = self
            .marks
            .iter()
            .filter(|m| m.format == Format::Link)
            .map(|m| {
                Ok((
                    rebase(m.visible.start),
                    rebase(m.visible.end),
                    slice(m.inner.end, m.outer.end)?.to_owned(),
                ))
            })
            .collect::<Result<_, ()>>()?;
        let result_offsets = offsets(&result);
        let mut new_links: Vec<_> = next
            .marks
            .iter()
            .filter(|m| m.format == Format::Link)
            .map(|m| {
                (
                    m.visible.start,
                    m.visible.end,
                    result[result_offsets[m.inner.end]..result_offsets[m.outer.end]].to_owned(),
                )
            })
            .collect();
        old_links.sort_unstable();
        new_links.sort_unstable();
        if old_links != new_links {
            return Err(());
        }
        Ok(Some(result))
    }

    pub(super) fn emphasis(
        &self,
        raw: &str,
        selection: Range<usize>,
        kind: Format,
    ) -> Option<String> {
        if self
            .table_content(selection.clone())
            .is_some_and(|cells| cells.len() > 1)
        {
            return self.format_runs(raw, selection, kind);
        }
        self.splice_emphasis(raw, selection.clone(), kind)
            .or_else(|| self.format_runs(raw, selection, kind))
    }

    fn splice_emphasis(&self, raw: &str, selection: Range<usize>, kind: Format) -> Option<String> {
        let token = match kind {
            Format::Bold => "**",
            Format::Italic => "*",
            _ => return None,
        };
        let text = &self.text[byte(&self.text, selection.start)..byte(&self.text, selection.end)];
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let start = selection.start + text.chars().take_while(|c| c.is_whitespace()).count();
        let end = start + trimmed.chars().count();
        let enclosing = self
            .marks
            .iter()
            .position(|m| m.format == kind && m.visible.start <= start && end <= m.visible.end);
        let mut result = raw.to_owned();
        let mut expected: Vec<_> = self
            .marks
            .iter()
            .enumerate()
            .filter(|(i, m)| Some(*i) != enclosing && m.format == kind)
            .map(|(_, m)| (m.visible.start, m.visible.end))
            .collect();
        let [mut a, mut b] = self.selection([start, end]);
        if let Some(index) = enclosing {
            let mark = &self.marks[index];
            // A selected link or nested style includes its hidden delimiters.
            // Close/reopen the surrounding style outside those delimiters.
            for child in &self.marks {
                if mark.inner.start <= child.outer.start
                    && child.outer.end <= mark.inner.end
                    && start <= child.visible.start
                    && child.visible.end <= end
                {
                    a = a.min(child.outer.start);
                    b = b.max(child.outer.end);
                }
            }
            let inner = byte(raw, mark.inner.start)..byte(raw, mark.inner.end);
            let outer = byte(raw, mark.outer.start)..byte(raw, mark.outer.end);
            let left = raw.get(inner.start..byte(raw, a))?.trim_end();
            let right = raw.get(byte(raw, b)..inner.end)?.trim_start();
            let left_end = inner.start + left.len();
            let right_start = inner.end - right.len();
            // Work from the right so all offsets still refer to the original.
            if right.is_empty() {
                result.replace_range(inner.end..outer.end, "");
            } else {
                let mut delimiter = &raw[outer.start..inner.start];
                if delimiter.starts_with('_') && inside_word(raw, right_start) {
                    result.replace_range(inner.end..outer.end, token);
                    delimiter = token;
                }
                result.insert_str(right_start, delimiter);
                let first = self.display(raw[..right_start].chars().count());
                expected.push((first, mark.visible.end));
            }
            if left.is_empty() {
                result.replace_range(outer.start..inner.start, "");
            } else {
                let mut delimiter = &raw[inner.end..outer.end];
                if delimiter.starts_with('_') && inside_word(raw, left_end) {
                    result.replace_range(outer.start..inner.start, token);
                    delimiter = token;
                }
                result.insert_str(left_end, delimiter);
                let last = self.display(raw[..left_end].chars().count());
                expected.push((mark.visible.start, last));
            }
        } else {
            // If the selection extends beyond a link or styled phrase, wrap
            // that entire phrase. Closing inside a final link label would put
            // one delimiter inside the link and the other outside it.
            for child in &self.marks {
                if !matches!(child.format, Format::Heading(_))
                    && start <= child.visible.start
                    && child.visible.end <= end
                    && (child.visible != (start..end)
                        // An image caption is plain alt text. Style the
                        // entire image, never insert syntax into its label.
                        || (child.format == Format::Link && child.inner.start == child.outer.start + 2))
                {
                    a = a.min(child.outer.start);
                    b = b.max(child.outer.end);
                }
            }
            let from = byte(raw, a);
            let to = byte(raw, b);
            if trimmed.contains('\n') {
                // A line break is part of the prose only within one original
                // paragraph. Check before inserting any Markdown punctuation.
                let root = Self::parse_tree(raw).ok()?;
                if !in_paragraph(&root, from, to) {
                    return None;
                }
            }
            let parts = self.emphasis_parts(start, end, kind);
            if parts.is_empty() {
                if self.has_format([start, end], kind) {
                    return None;
                }
                // Extend a run through the plain portion of a mixed
                // selection. If the selection starts and ends in separate
                // runs, remove only the two delimiters between them.
                // Direct neighbours also rejoin when restoring one letter.
                let extending = self.marks.iter().any(|m| {
                    let v = &m.visible;
                    m.format == kind
                        && ((v.start < start && start < v.end && v.end < end)
                            || (start < v.start && v.start < end && end < v.end))
                });
                let left = self.marks.iter().find(|m| {
                    m.format == kind
                        && ((extending
                            && m.visible.start <= start
                            && start < m.visible.end
                            && m.visible.end < end)
                            || (m.visible.end == start
                                && m.outer.end == a
                                && raw[..from].ends_with(token)))
                });
                let right = self.marks.iter().find(|m| {
                    m.format == kind
                        && ((extending
                            && start < m.visible.start
                            && m.visible.start < end
                            && end <= m.visible.end)
                            || (m.visible.start == end
                                && m.outer.start == b
                                && raw[to..].starts_with(token)))
                });
                // Extending past an interior span would wrap it twice
                // and leave it styled after clearing this selection.
                if extending
                    && self.marks.iter().any(|m| {
                        m.format == kind && start <= m.visible.start && m.visible.end <= end
                    })
                {
                    return None;
                }
                let left_close = left.map(|m| byte(raw, m.inner.end)..byte(raw, m.outer.end));
                let right_open = right.map(|m| byte(raw, m.outer.start)..byte(raw, m.inner.start));
                if left_close.as_ref().map_or(from, |r| r.end)
                    > right_open.as_ref().map_or(to, |r| r.start)
                {
                    return None;
                }
                let mut delimiter = left_close
                    .as_ref()
                    .or(right_open.as_ref())
                    .map_or(token, |r| &raw[r.clone()]);
                if delimiter.starts_with('_') {
                    if let (Some(m), None) = (left, right)
                        && inside_word(raw, to)
                    {
                        result.replace_range(
                            byte(raw, m.outer.start)..byte(raw, m.inner.start),
                            token,
                        );
                        delimiter = token;
                    } else if let (None, Some(m)) = (left, right)
                        && inside_word(raw, from)
                    {
                        result.replace_range(byte(raw, m.inner.end)..byte(raw, m.outer.end), token);
                        delimiter = token;
                    }
                }
                if let Some(r) = right_open {
                    result.replace_range(r, "");
                } else {
                    result.insert_str(to, delimiter);
                }
                if let Some(r) = left_close {
                    result.replace_range(r, "");
                } else {
                    result.insert_str(from, delimiter);
                }
                expected.retain(|&(lo, hi)| {
                    !(left.is_some_and(|m| m.visible == (lo..hi))
                        || right.is_some_and(|m| m.visible == (lo..hi)))
                });
                expected.push((
                    left.map_or(start, |m| m.visible.start),
                    right.map_or(end, |m| m.visible.end),
                ));
            } else {
                // Never flip half a mixed selection. All runs must be
                // unstyled or all must be removable without touching
                // any prose outside the selection.
                let remove = self.has_format([start, end], kind);
                for part in parts.iter().rev() {
                    let mut overlaps = self.marks.iter().filter(|m| {
                        m.format == kind && m.visible.start < part.end && part.start < m.visible.end
                    });
                    if remove {
                        let mark = overlaps.next()?;
                        if mark.visible != *part || overlaps.next().is_some() {
                            return None;
                        }
                        result.replace_range(
                            byte(raw, mark.inner.end)..byte(raw, mark.outer.end),
                            "",
                        );
                        result.replace_range(
                            byte(raw, mark.outer.start)..byte(raw, mark.inner.start),
                            "",
                        );
                        expected.retain(|range| *range != (part.start, part.end));
                    } else {
                        if overlaps.next().is_some() {
                            return None;
                        }
                        let [left, right] = self.selection([part.start, part.end]);
                        result.insert_str(byte(raw, right), token);
                        result.insert_str(byte(raw, left), token);
                        expected.push((part.start, part.end));
                    }
                }
            }
        }
        // Balanced-looking delimiters may bind differently after a splice.
        // Require the intended ranges and preserve all unrelated marks.
        let next = Self::parse(&result).ok()?;
        self.matches_emphasis(&next, kind, expected)
            .then_some(result)
    }

    fn matches_emphasis(
        &self,
        next: &Page,
        kind: Format,
        mut expected: Vec<(usize, usize)>,
    ) -> bool {
        let other = |page: &Page| {
            page.marks
                .iter()
                .filter(|m| m.format != kind)
                .map(|m| (m.format, m.visible.clone()))
                .collect::<Vec<_>>()
        };
        let mut actual: Vec<_> = next
            .marks
            .iter()
            .filter(|m| m.format == kind)
            .map(|m| (m.visible.start, m.visible.end))
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        self.text == next.text
            && expected == actual
            && other(self) == other(next)
            && self.notes.len() == next.notes.len()
            && self.notes.iter().zip(&next.notes).all(|(before, after)| {
                before.label == after.label
                    && self.display(before.reference.start) == next.display(after.reference.start)
                    && self.display(before.definition.start) == next.display(after.definition.start)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emphasis_wraps_the_entire_illustration_without_changing_alt_or_title() {
        let image = r#"![海 fog](<art/a b.png> "Fog")"#;
        let raw = format!("{image} at dawn.\r\n");
        let page = Page::parse(&raw).unwrap();
        assert_eq!(page.text, "海 fog at dawn.\n");
        for (style, token) in [(Format::Italic, "*"), (Format::Bold, "**")] {
            let changed = page.format(&raw, [5, 0], style).unwrap();
            assert_eq!(changed, format!("{token}{image}{token} at dawn.\r\n"));
            let next = Page::parse(&changed).unwrap();
            assert_eq!(
                next.illustration(next.selection([0, 5])),
                Some(("海 fog", "art/a b.png"))
            );
            assert_eq!(next.format(&changed, [0, 5], style), Some(raw.clone()));
            for partial in [[0, 3], [2, 4], [1, 8]] {
                assert_eq!(page.format(&raw, partial, style), None);
            }
        }
    }

    #[test]
    fn removing_a_space_beside_underscores_preserves_visible_emphasis() {
        for (original, edited, caret, expected) in [
            ("Sea _mist_ now", "Seamist now", 3, "Sea*mist* now"),
            ("__Sea__ mist now", "Seamist now", 3, "**Sea**mist now"),
            ("__Sea__ mist now", "Seax mist now", 4, "**Sea**x mist now"),
            ("海 _mist_ now", "海—mist now", 2, "海—_mist_ now"),
            (
                "[Sea _海_](a.md \"title\") and **sand**.\r\n",
                "Sea海 and sand.\n",
                3,
                "[Sea*海*](a.md \"title\") and **sand**.\r\n",
            ),
        ] {
            let page = Page::parse(original).unwrap();
            let mut raw = original.to_owned();
            assert!(page.replace(&mut raw, edited, caret), "{original}");
            assert_eq!(raw, expected);
            let next = Page::parse(&raw).unwrap();
            assert_eq!(next.text, edited);
            assert!(
                page.marks
                    .iter()
                    .map(|m| m.format)
                    .eq(next.marks.iter().map(|m| m.format))
            );
        }
    }

    #[test]
    fn padded_phrase_preserves_authored_styles_and_link_boundaries() {
        for token in [
            "*", "**", "***", "_", "__", "___", "*__", "**_", "_**", "__*",
        ] {
            let end = token.chars().rev().collect::<String>();
            for linked in [false, true] {
                let wrap = |body: String| {
                    let label = if linked {
                        format!("[{body}](a.md \"Fog\")")
                    } else {
                        body
                    };
                    format!("In {label} now\r\n\r\nTail café.\r\n")
                };
                let original = wrap(format!("{token}mist{end}"));
                for (start, stop, expected) in [
                    (0, 0, format!(" {token}海 mist{end}")),
                    (0, 1, format!(" {token}海 ist{end}")),
                    (0, 4, format!(" {token}海{end} ")),
                    (1, 4, format!("{token}m 海{end} ")),
                    (1, 2, format!("{token}m 海 st{end}")),
                ] {
                    let mut raw = original.clone();
                    let page = Page::parse(&raw).unwrap();
                    let mut text = page.text.clone();
                    text.replace_range(3 + start..3 + stop, " 海 ");
                    assert!(
                        page.replace(&mut raw, &text, 6 + start),
                        "{original:?} {start}..{stop}"
                    );
                    assert_eq!(raw, wrap(expected));
                    assert_eq!(Page::parse(&raw).unwrap().text, text);
                }
            }
        }
    }

    #[test]
    fn inserting_a_space_before_emphasis_keeps_the_next_letter_inside() {
        for (source, after_space, after_letter) in [
            ("Sea**mist**", "Sea **mist**", "Sea **xmist**"),
            ("Sea***mist***", "Sea ***mist***", "Sea ***xmist***"),
            (
                "[Sea**mist**](fog.md)",
                "[Sea **mist**](fog.md)",
                "[Sea **xmist**](fog.md)",
            ),
        ] {
            let mut raw = source.to_owned();
            assert!(
                Page::parse(source)
                    .unwrap()
                    .replace(&mut raw, "Sea mist", 4)
            );
            assert_eq!(raw, after_space);
            let page = Page::parse(&raw).unwrap();
            assert_eq!(page.text, "Sea mist");
            assert!(page.replace(&mut raw, "Sea xmist", 5));
            assert_eq!(raw, after_letter);
        }
    }

    #[test]
    fn impossible_intraword_emphasis_keeps_the_original_source() {
        for original in ["Sea _?mist_ now", "Sea *?mist* now"] {
            let page = Page::parse(original).unwrap();
            let mut raw = original.to_owned();
            assert!(!page.replace(&mut raw, "Sea?mist now", 3));
            assert_eq!(raw, original);
        }
    }

    #[test]
    fn reapplying_emphasis_inside_a_word_rejoins_only_contiguous_runs() {
        for (raw, style) in [
            ("**Café**\r\n", Format::Bold),
            ("*Café*\r\n", Format::Italic),
            ("[**Café**](b.md \"Title\")\r\n", Format::Bold),
        ] {
            let page = Page::parse(raw).unwrap();
            for [a, b] in [[0, 1], [1, 3], [2, 4]] {
                let changed = page.format(raw, [a, b], style).unwrap();
                let split = Page::parse(&changed).unwrap();
                assert_eq!(split.text, page.text);
                assert!(!split.has_format([a, b], style));
                assert_eq!(split.format(&changed, [b, a], style).as_deref(), Some(raw));
            }
        }
    }

    #[test]
    fn partial_inline_styles_toggle_together_and_preserve_the_original_runs() {
        for (raw, words, style, changed) in [
            (
                "前 one **Café 海** fin\r\n",
                "ne Ca",
                Format::Italic,
                "前 o*ne* ***Ca*fé 海** fin\r\n",
            ),
            (
                "前 one **Café 海** fin\r\n",
                "fé 海 fi",
                Format::Italic,
                "前 one **Ca*fé 海*** *fi*n\r\n",
            ),
            (
                "前 one *Café 海* fin\r\n",
                "ne Ca",
                Format::Bold,
                "前 o**ne** ***Ca**fé 海* fin\r\n",
            ),
            (
                "前 one *Café 海* fin\r\n",
                "fé 海 fi",
                Format::Bold,
                "前 one *Ca**fé 海*** **fi**n\r\n",
            ),
            (
                "Café [blue sea](harbor.md \"Tide\") today\r\n",
                "Café blue",
                Format::Bold,
                "**Café** [**blue** sea](harbor.md \"Tide\") today\r\n",
            ),
            (
                "Café [blue sea](harbor.md \"Tide\") today\r\n",
                "sea today",
                Format::Italic,
                "Café [blue *sea*](harbor.md \"Tide\") *today*\r\n",
            ),
            (
                "[blue sea](a) and [green 海](b)",
                "sea and green",
                Format::Bold,
                "[blue **sea**](a) **and** [**green** 海](b)",
            ),
            (
                "*Café [blue sea](a) today*",
                "Café blue",
                Format::Bold,
                "***Café** [**blue** sea](a) today*",
            ),
            (
                "Café\r\n[blue sea](a)",
                "Café\nblue",
                Format::Italic,
                "*Café*\r\n[*blue* sea](a)",
            ),
        ] {
            let page = Page::parse(raw).unwrap();
            let start = page.text[..page.text.find(words).unwrap()].chars().count();
            let end = start + words.chars().count();
            for range in [[start, end], [end, start]] {
                assert_eq!(
                    page.format(raw, range, style).as_deref(),
                    Some(changed),
                    "{raw}"
                );
                let next = Page::parse(changed).unwrap();
                assert_eq!(next.text, page.text);
                assert!(next.has_format(range, style));
                assert!(!page.has_format(range, style));
                assert_eq!(
                    next.format(changed, range, style).as_deref(),
                    Some(raw),
                    "{changed}"
                );
            }
        }
    }

    #[test]
    fn partial_link_edits_never_apply_just_one_side() {
        for (source, expected) in [
            ("**Café** [blue sea](a)", "**Café** [**blue** sea](a)"),
            ("Café [**blue sea**](a)", "**Café** [**blue sea**](a)"),
        ] {
            let page = Page::parse(source).unwrap();
            assert_eq!(
                page.format(source, [0, 9], Format::Bold).as_deref(),
                Some(expected)
            );
        }
        for source in ["Café\n\n[blue sea](a)", "Café ![blue sea](photo.png)"] {
            let page = Page::parse(source).unwrap();
            let end = page.text.split(" sea").next().unwrap().chars().count();
            assert_eq!(
                page.format(source, [0, end], Format::Bold),
                None,
                "{source}"
            );
        }
    }

    #[test]
    fn soft_lines_keep_nested_styles_links_and_source_line_endings() {
        for (raw, style, changed) in [
            ("**Café\r\n海**", Format::Italic, "***Café\r\n海***"),
            ("_Café\n海_", Format::Bold, "_**Café\n海**_"),
            ("**Café**\n海", Format::Italic, "***Café**\n海*"),
            (
                "Café\r\n[海](port.md \"Tide\")",
                Format::Bold,
                "**Café\r\n[海](port.md \"Tide\")**",
            ),
            (
                "[Café](port.md)\n海",
                Format::Italic,
                "*[Café](port.md)\n海*",
            ),
        ] {
            let page = Page::parse(raw).unwrap();
            assert_eq!(page.text, "Café\n海");
            for selection in [[0, 6], [6, 0]] {
                assert_eq!(
                    page.format(raw, selection, style).as_deref(),
                    Some(changed),
                    "{raw}"
                );
                let next = Page::parse(changed).unwrap();
                assert_eq!(next.text, page.text);
                assert_eq!(
                    next.format(changed, selection, style).as_deref(),
                    Some(raw),
                    "{changed}"
                );
            }
        }
    }

    #[test]
    fn emphasis_does_not_bridge_distinct_blocks() {
        for raw in [
            "Café\r\n\r\n海",
            "- Café\n- 海",
            "Café\n# 海",
            "    Café\n    海",
        ] {
            let page = Page::parse(raw).unwrap();
            let start = page.text.chars().position(|c| c == 'C').unwrap();
            let end = page.text.chars().count();
            for style in [Format::Bold, Format::Italic] {
                assert_eq!(page.format(raw, [start, end], style), None, "{raw}");
            }
        }
    }

    #[test]
    fn deleting_between_matching_runs_joins_without_changing_nested_links() {
        for (source, expected) in [
            ("**one** **two**", "**onetwo**"),
            ("__été__ **海**\r\n", "__été海__\r\n"),
            ("*one* _two_", "*onetwo*"),
            (
                "[**one** **two**](target.md \"title\")",
                "[**onetwo**](target.md \"title\")",
            ),
            (
                "**[one](a.md)** **[two](b.md)**",
                "**[one](a.md)[two](b.md)**",
            ),
        ] {
            let page = Page::parse(source).unwrap();
            let left = page.text.chars().position(|c| c == ' ').unwrap();
            let right = left + 1;
            let mut edited = page.text.clone();
            edited.replace_range(byte(&page.text, left)..byte(&page.text, right), "");
            assert_eq!(
                page.join_emphasis(source, &edited, left, right),
                Ok(Some(expected.to_owned())),
                "{source}"
            );
        }
    }

    #[test]
    fn joining_all_simple_emphasis_pairs_preserves_each_characters_styles() {
        let openings = [
            "", "_", "__", "___", "*", "**", "***", "**_", "_**", "*__", "__*",
        ];
        let close = |open: &str| open.chars().rev().collect::<String>();
        let styles = |page: &Page, at: usize| {
            [Format::Italic, Format::Bold].map(|style| {
                page.marks
                    .iter()
                    .any(|m| m.format == style && m.visible.contains(&at))
            })
        };
        for first in openings {
            for second in openings {
                for gap in [" ", "\n", "\r\n"] {
                    let source =
                        format!("{first}été{}{gap}{second}海{}", close(first), close(second));
                    let page = Page::parse(&source).unwrap();
                    let mut raw = source.clone();
                    assert!(page.replace(&mut raw, "été海", 3), "{source:?}");
                    let next = Page::parse(&raw).unwrap();
                    assert_eq!(next.text, "été海", "{source:?} became {raw:?}");
                    for (before, after) in [(0, 0), (1, 1), (2, 2), (4, 3)] {
                        assert_eq!(styles(&page, before), styles(&next, after), "{source:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn shared_style_spans_both_words_and_extra_style_stays_local() {
        for (source, expected) in [
            ("***one*** __two__", "***one*two**"),
            (
                "[*one* __*two*__](a.md \"Fog\")",
                "[*one**two***](a.md \"Fog\")",
            ),
            ("__*one*__\r\ntwo", "***one***two"),
            ("one __*two*__", "one***two***"),
            ("__*one*__ __two__", "__*one*two__"),
            ("**[one](a)** __*[two](b)*__", "**[one](a)*[two](b)***"),
        ] {
            let mut raw = source.to_owned();
            let page = Page::parse(&raw).unwrap();
            assert!(page.replace(&mut raw, "onetwo", 3), "{source}");
            assert_eq!(raw, expected);
        }
    }

    #[test]
    fn nested_join_preserves_first_spelling_and_link_evidence() {
        for first in ["***", "___", "_**", "**_", "*__", "__*"] {
            for second in ["***", "___", "_**", "**_", "*__", "__*"] {
                let close = |open: &str| open.chars().rev().collect::<String>();
                for gap in [" ", "\r\n"] {
                    let mut raw = format!(
                        "[{first}été{}{gap}{second}海{}](a.md \"Fog\")\r\n\r\n*Tail*\r\n",
                        close(first),
                        close(second)
                    );
                    let page = Page::parse(&raw).unwrap();
                    assert!(page.replace(&mut raw, "été海\n\nTail\n", 3), "{raw:?}");
                    assert_eq!(
                        raw,
                        format!(
                            "[{first}été海{}](a.md \"Fog\")\r\n\r\n*Tail*\r\n",
                            close(first)
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn nested_join_refuses_partial_inner_runs_and_hidden_link_boundaries() {
        for source in [
            "**old _one_** **_two_ words**",
            "[***one***](a.md) [***two***](b.md)",
            "***one*** [***two***](b.md)",
        ] {
            let page = Page::parse(source).unwrap();
            let edited = page.text.replace("one two", "onetwo");
            let mut raw = source.to_owned();
            let caret = page.text.chars().position(|c| c == 'e').unwrap() + 1;
            assert!(!page.replace(&mut raw, &edited, caret), "{source}");
            assert_eq!(raw, source);
        }
    }

    #[test]
    fn backspace_and_paragraph_joins_preserve_one_run_and_adjacent_crlf() {
        for gap in ["\n", "\r\n", "\n\n", "\r\n\r\n"] {
            let mut raw = format!("**one**{gap}**two**\r\n\r\nMore.\r\n");
            let page = Page::parse(&raw).unwrap();
            assert!(page.replace(&mut raw, "onetwo\n\nMore.\n", 3), "{gap:?}");
            assert_eq!(raw, "**onetwo**\r\n\r\nMore.\r\n");
        }
    }

    #[test]
    fn joining_rejects_hidden_or_changed_evidence_and_ignores_nonadjacent_runs() {
        let source = "**one** *middle* **two**";
        let page = Page::parse(source).unwrap();
        assert_eq!(page.join_emphasis(source, "onemiddle two", 3, 4), Ok(None));
        let source = "**one** **two**";
        let page = Page::parse(source).unwrap();
        assert_eq!(page.join_emphasis(source, "oneWRONGtwo", 3, 4), Err(()));
    }

    #[test]
    fn toggling_one_word_keeps_siblings_nested_marks_and_link_destinations() {
        for (source, word, kind, expected) in [
            (
                "**bright harbor**",
                "bright",
                Format::Bold,
                "bright **harbor**",
            ),
            (
                "**bright harbor**",
                "harbor",
                Format::Bold,
                "**bright** harbor",
            ),
            (
                "前 __été 海 soir__\r\n",
                "海",
                Format::Bold,
                "前 __été__ 海 __soir__\r\n",
            ),
            (
                "_a quiet pier_",
                "quiet",
                Format::Italic,
                "_a_ quiet _pier_",
            ),
            (
                "**a [quiet pier](target.md) today**",
                "quiet pier",
                Format::Bold,
                "**a** [quiet pier](target.md) **today**",
            ),
            (
                "[**quiet pier**](target.md)",
                "quiet",
                Format::Bold,
                "[quiet **pier**](target.md)",
            ),
            (
                "**a *quiet pier* today**",
                "quiet pier",
                Format::Bold,
                "**a** *quiet pier* **today**",
            ),
            (
                "**a *quiet pier* today**",
                "quiet",
                Format::Italic,
                "**a quiet *pier* today**",
            ),
            (
                "**a *quiet pier* today**",
                "a quiet pier today",
                Format::Bold,
                "a *quiet pier* today",
            ),
        ] {
            let page = Page::parse(source).unwrap();
            let start = page.text[..page.text.find(word).unwrap()].chars().count();
            let end = start + word.chars().count();
            for range in [[start, end], [end, start]] {
                assert_eq!(
                    page.format(source, range, kind).as_deref(),
                    Some(expected),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn empty_and_ambiguous_toggles_do_not_clear_the_surrounding_run() {
        let source = "**a [quiet pier](target.md) today**";
        let page = Page::parse(source).unwrap();
        assert_eq!(
            page.format(source, [0, 5], Format::Bold).as_deref(),
            Some("a [qui**et pier**](target.md) **today**")
        );
        for range in [[2, 2], [1, 2]] {
            assert_eq!(page.format(source, range, Format::Bold), None);
        }
    }

    #[test]
    fn extending_between_styled_words_does_not_double_wrap_the_first_word() {
        let source = "**one** two **three**";
        let page = Page::parse(source).unwrap();
        for (range, cleared) in [
            ([0, 9], "one two t**hree**"),
            ([13, 1], "**o**ne two three"),
        ] {
            let extended = page.format(source, range, Format::Bold).unwrap();
            assert_eq!(extended, "**one two three**");
            assert_eq!(
                Page::parse(&extended)
                    .unwrap()
                    .format(&extended, range, Format::Bold)
                    .as_deref(),
                Some(cleared)
            );
        }
    }

    #[test]
    fn extend_emphasis_into_plain_prose_without_clearing_the_unselected_end() {
        for (raw, words, kind, expected) in [
            (
                "before **quiet pier** after",
                "before quiet",
                Format::Bold,
                "**before quiet pier** after",
            ),
            (
                "前 **one** two **three**.\r\n",
                "ne two th",
                Format::Bold,
                "前 **one two three**.\r\n",
            ),
            (
                "[one _two_](a.md \"Fog\")",
                "ne tw",
                Format::Italic,
                "[o*ne two*](a.md \"Fog\")",
            ),
            ("__one__ two", "ne tw", Format::Bold, "**one tw**o"),
            ("_one_ two", "ne two", Format::Italic, "_one two_"),
            ("__two__", "w", Format::Bold, "**t**w**o**"),
        ] {
            let page = Page::parse(raw).unwrap();
            let start = page.text[..page.text.find(words).unwrap()].chars().count();
            let end = start + words.chars().count();
            for range in [[start, end], [end, start]] {
                assert_eq!(
                    page.format(raw, range, kind).as_deref(),
                    Some(expected),
                    "{raw}"
                );
                let next = Page::parse(expected).unwrap();
                assert_eq!(page.text, next.text);
                assert_ne!(page.has_format(range, kind), next.has_format(range, kind));
            }
        }
    }
}
