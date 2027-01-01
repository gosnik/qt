//! Apply one style across inline boundaries that cannot share a delimiter pair.
use super::{Format, Node, Page, Range, byte};

#[derive(PartialEq)]
enum Protected<'a> {
    Link(&'a str, Option<&'a str>),
    Image(&'a str),
    Reference(&'a str),
    Break(&'a str),
}

fn prose<'a>(
    root: &'a Node,
    raw: &'a str,
    from: usize,
    to: usize,
    table: bool,
) -> Option<Vec<Protected<'a>>> {
    let block = root.children()?.iter().find(|n| {
        (matches!(n, Node::Paragraph(_)) || table && matches!(n, Node::Table(_)))
            && n.position()
                .is_some_and(|p| p.start.offset <= from && to <= p.end.offset)
    })?;
    let mut todo = vec![block];
    let mut protected = Vec::new();
    while let Some(n) = todo.pop() {
        match n {
            Node::Table(_) | Node::TableRow(_) | Node::TableCell(_) if table => {
                let pos = n.position()?;
                if pos.end.offset <= from || to <= pos.start.offset {
                    continue;
                }
            }
            Node::Link(link) => protected.push(Protected::Link(&link.url, link.title.as_deref())),
            Node::Image(_) | Node::FootnoteReference(_) | Node::Break(_) => {
                // Formatting can move the node, but cannot rewrite its spelling.
                let pos = n.position()?;
                let literal = raw.get(pos.start.offset..pos.end.offset)?;
                protected.push(if matches!(n, Node::Image(_)) {
                    Protected::Image(literal)
                } else if matches!(n, Node::Break(_)) {
                    Protected::Break(literal)
                } else {
                    Protected::Reference(literal)
                });
            }
            Node::Paragraph(_) | Node::Strong(_) | Node::Emphasis(_) | Node::Text(_) => (),
            _ => return None,
        }
        if let Some(children) = n.children() {
            todo.extend(children);
        }
    }
    Some(protected)
}

impl Page {
    pub(super) fn format_runs(
        &self,
        raw: &str,
        selection: Range<usize>,
        kind: Format,
    ) -> Option<String> {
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
        let remove = self.has_format([start, end], kind);

        // Retain unselected ends of a run. When restoring a word, include
        // the matching delimiter immediately beside the selected letters
        // so the new pair cannot collide with it.
        let [left, right] = self.selection([start, end]);
        let mut span = start..end;
        let mut edits = Vec::new();
        let mut expected = Vec::new();
        let selected_cells = self.table_content(start..end);
        let mut retained = std::collections::BTreeSet::new();
        for m in self.marks.iter().filter(|m| m.format == kind) {
            // A mixed selection applies the style. Leave cells already
            // covered by a run alone, including their delimiter spelling.
            if !remove && let Some(cells) = &selected_cells {
                let i = cells.partition_point(|c| c.end <= m.visible.start);
                if let Some(cell) = cells.get(i)
                    && m.visible.start <= cell.start
                    && cell.end <= m.visible.end
                {
                    retained.insert(cell.start);
                    expected.push((m.visible.start, m.visible.end));
                    continue;
                }
            }
            let adjacent = !remove && (m.outer.end == left || m.outer.start == right);
            if adjacent || (m.visible.start < end && start < m.visible.end) {
                span.start = span.start.min(m.visible.start);
                span.end = span.end.max(m.visible.end);
                edits.push((m.outer.start..m.inner.start, ""));
                edits.push((m.inner.end..m.outer.end, ""));
            } else {
                expected.push((m.visible.start, m.visible.end));
            }
        }
        let [from, to] = self.selection([span.start, span.end]);
        let tree = Self::parse_tree(raw).ok()?;
        let cells = self.table_content(span.clone());
        let protected = prose(&tree, raw, byte(raw, from), byte(raw, to), cells.is_some())?;

        // Never cross an untouched delimiter. Inserting just inside a label
        // keeps its destination, optional title and exact spelling intact.
        let mut cuts = vec![span.start, span.end];
        if let Some(cells) = &cells {
            for cell in cells {
                cuts.extend([cell.start, cell.end]);
            }
        }
        let mut images = std::collections::BTreeMap::new();
        if remove {
            cuts.extend([start, end]);
        }
        for m in self.marks.iter().filter(|m| m.format != kind) {
            if m.format == Format::Link && m.inner.start == m.outer.start + 2 {
                images.insert((m.visible.start, m.visible.end), &m.outer);
            }
            for edge in [m.visible.start, m.visible.end] {
                if span.contains(&edge) {
                    cuts.push(edge);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut chars = self.text.chars().skip(span.start).enumerate();
        for pair in cuts.windows(2) {
            // Cell edges are cuts, so a segment is either wholly content
            // or wholly table syntax. Always advance over skipped positions.
            if let Some(cells) = &cells {
                let i = cells.partition_point(|r| r.end <= pair[0]);
                if cells
                    .get(i)
                    .is_none_or(|cell| cell.start > pair[0] || retained.contains(&cell.start))
                {
                    chars.by_ref().nth(pair[1] - pair[0] - 1);
                    continue;
                }
            }
            let mut run = None;
            for (offset, c) in chars.by_ref().take(pair[1] - pair[0]) {
                let pos = span.start + offset;
                if !(c.is_whitespace() || remove && (start..end).contains(&pos)) {
                    run.get_or_insert(pos..pos).end = pos + 1;
                }
            }
            if let Some(run) = run {
                // Image descriptions never take internal Markdown delimiters.
                let [a, b] = match images.get(&(run.start, run.end)) {
                    Some(outer) => [outer.start, outer.end],
                    None => self.selection([run.start, run.end]),
                };
                edits.extend([(a..a, token), (b..b, token)]);
                expected.push((run.start, run.end));
            }
        }
        edits.sort_unstable_by_key(|(r, _)| (r.start, r.end));
        let mut result = String::with_capacity(raw.len());
        let mut source = raw.chars();
        let mut at = 0;
        for (r, replacement) in edits {
            result.extend(source.by_ref().take(r.start.checked_sub(at)?));
            source.by_ref().take(r.len()).for_each(drop);
            result.push_str(replacement);
            at = r.end;
        }
        result.extend(source);
        let tree = Self::parse_tree(&result).ok()?;
        let next = Self::project(&result, &tree);
        if !self.matches_emphasis(&next, kind, expected) {
            return None;
        }
        let [from, to] = next.selection([span.start, span.end]);
        if cells.is_some() && (result == raw || next.table_content(span.clone()) != cells) {
            return None;
        }
        if protected
            != prose(
                &tree,
                &result,
                byte(&result, from),
                byte(&result, to),
                cells.is_some(),
            )?
        {
            return None;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_style_toggles_keep_the_hidden_link_and_unselected_letters() {
        for (source, range, style, first, second) in [
            (
                "前 [**海 _霧_**](harbor.md \"潮\") 后\r\n",
                [0, 3],
                Format::Bold,
                "**前** [**海** _**霧**_](harbor.md \"潮\") 后\r\n",
                "前 [海 _**霧**_](harbor.md \"潮\") 后\r\n",
            ),
            (
                "one **two *trees* here** three",
                [5, 9],
                Format::Bold,
                "one **t**wo *t**rees*** **here** three",
                "one **two** ***trees*** **here** three",
            ),
            (
                "Café **blue *mist* _falls_** today",
                [5, 16],
                Format::Italic,
                "Café ***blue mist falls*** today",
                "Café **blue mist f*alls*** today",
            ),
        ] {
            let page = Page::parse(source).unwrap();
            let [a, b] = range;
            for selection in [range, [b, a]] {
                assert_eq!(
                    page.format(source, selection, style).as_deref(),
                    Some(first)
                );
                let next = Page::parse(first).unwrap();
                assert_eq!(next.text, page.text);
                assert_ne!(
                    page.has_format(selection, style),
                    next.has_format(selection, style)
                );
                assert_eq!(
                    next.format(first, selection, style).as_deref(),
                    Some(second)
                );
            }
        }
    }

    #[test]
    fn partial_bold_removal_across_a_hard_break_preserves_link_and_break() {
        for br in ["  \n", "\\\r\n"] {
            let source = format!("Sea **[青風{br}mist](a.md \"霧\")** now");
            let page = Page::parse(&source).unwrap();
            let changed = page.format(&source, [9, 5], Format::Bold).unwrap();
            assert_eq!(
                changed,
                format!("Sea [**青**風{br}mi**st**](a.md \"霧\") now")
            );
            let next = Page::parse(&changed).unwrap();
            assert_eq!(next.text, page.text);
            let restored = next.format(&changed, [5, 9], Format::Bold).unwrap();
            assert!(restored.contains(br));
            assert!(
                Page::parse(&restored)
                    .unwrap()
                    .has_format([4, 11], Format::Bold)
            );
        }
    }

    #[test]
    fn refuse_to_split_links_through_non_prose_or_across_paragraphs() {
        for raw in [
            "one ![**two**](img.png)",
            "one [**two**](a.md) and `code`",
            "one [**two**](a.md) and <span>literal</span>",
            "one\n\n[**two**](a.md)",
        ] {
            let page = Page::parse(raw).unwrap();
            let end = page.text.find("two").unwrap() + 2;
            assert_eq!(page.format_runs(raw, 0..end, Format::Bold), None, "{raw}");
        }
    }

    #[test]
    fn formats_neighboring_prose_while_preserving_images_and_footnote_references() {
        for suffix in ["[^1]\n\n[^1]: private", "![海](<art/a b.png> \"Fog\")"] {
            let raw = format!("one [**two**](a.md) and {suffix}");
            let page = Page::parse(&raw).unwrap();
            let next = page.format(&raw, [0, 6], Format::Bold).unwrap();
            assert!(next.ends_with(suffix));
            assert!(Page::parse(&next).unwrap().has_format([0, 6], Format::Bold));
        }
        for (source, word, expected, protected) in [
            (
                "Before ![chart](img.png) and blue after",
                "blue",
                "Before ![chart](img.png) and *blue* after",
                "![chart](img.png)",
            ),
            (
                "Before[^x] and blue.\n\n[^x]: Note",
                "blue",
                "Before[^x] and *blue*.\n\n[^x]: Note",
                "[^x]",
            ),
        ] {
            let page = Page::parse(source).unwrap();
            let start = page.text[..page.text.find(word).unwrap()].chars().count();
            let changed = page
                .format_runs(source, start..start + word.chars().count(), Format::Italic)
                .unwrap();
            assert_eq!(changed, expected);
            assert_eq!(
                changed.matches(protected).count(),
                source.matches(protected).count()
            );
        }
    }
}
