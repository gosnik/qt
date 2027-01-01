//! Add a reference and its definition without rewriting surrounding Markdown.
use super::{Page, byte};
use markdown::mdast::Node;
use std::collections::BTreeSet;

impl Page {
    /// Only edit a top-level definition whose literal body maps to one
    /// paragraph of plain text. Match by span since label spelling may vary.
    fn note_text<'a>(tree: &'a Node, source: &str, target: [usize; 2]) -> Option<&'a str> {
        let [start, end] = target.map(|offset| byte(source, offset));
        tree.children()?.iter().find_map(|node| {
            let Node::FootnoteDefinition(def) = node else {
                return None;
            };
            let [Node::Paragraph(p)] = def.children.as_slice() else {
                return None;
            };
            let [Node::Text(text)] = p.children.as_slice() else {
                return None;
            };
            let pos = text.position.as_ref()?;
            let span = def.position.as_ref()?;
            (pos.start.offset == start
                && pos.end.offset == end
                && !source
                    .get(span.start.offset..span.end.offset)?
                    .trim_end_matches(['\r', '\n'])
                    .contains(['\r', '\n'])
                && source.get(start..end)? == text.value
                && !text.value.chars().any(char::is_control))
            .then_some(text.value.as_str())
        })
    }

    /// The selection is in source scalars. Count aliases of the same definition.
    pub fn plain_footnote(&self, source: &str, selection: [usize; 2]) -> Option<(String, usize)> {
        let note = self.note_jump(selection).filter(|n| n.to_definition)?;
        let tree = Self::parse_tree(source).ok()?;
        let body = Self::note_text(&tree, source, note.target)?;
        let count = self.notes.iter().filter(|n| n.body == note.target).count();
        Some((body.to_owned(), count))
    }

    /// Return the revised Markdown and the original reference selection in
    /// page coordinates, including when its definition precedes the prose.
    pub fn revise_footnote(
        &self,
        source: &str,
        selection: [usize; 2],
        body: &str,
    ) -> Option<(String, [usize; 2])> {
        let note = self.note_jump(selection).filter(|n| n.to_definition)?;
        let body = body.trim();
        if body.is_empty() || body.chars().any(char::is_control) {
            return None;
        }
        let tree = Self::parse_tree(source).ok()?;
        Self::note_text(&tree, source, note.target)?;
        let [start, end] = note.target;
        let mut next = source.to_owned();
        next.replace_range(byte(source, start)..byte(source, end), body);
        let new_end = start + body.chars().count();
        let updated = Self::parse_tree(&next).ok()?;
        if Self::note_text(&updated, &next, [start, new_end])? != body {
            return None;
        }
        let parsed = Self::project(&next, &updated);
        let moved = selection.map(|n| if n >= end { n - end + new_end } else { n });
        let jump = parsed.note_jump(moved)?;
        if !jump.to_definition
            || jump.target != [start, new_end]
            || parsed.notes.len() != self.notes.len()
        {
            return None;
        }
        Some((next, moved.map(|n| parsed.display(n))))
    }

    /// Input and result use visible scalar offsets. A range anchors the note
    /// after the selected prose. The returned cursor is on its new label.
    pub fn insert_footnote(
        &self,
        source: &str,
        visible: [usize; 2],
        body: &str,
    ) -> Option<(String, [usize; 2])> {
        let [mut a, mut b] = visible;
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        let body = body.trim();
        if self.verbatim
            || b >= self.positions.len()
            || b == 0
            || body.is_empty()
            || body.chars().any(char::is_control)
        {
            return None;
        }
        // Anchor immediately after the last visible scalar. In particular
        // never split CRLF, or cross hidden closing delimiters.
        let offset = self.source_end(b - 1);
        let at = byte(source, offset);
        let start = byte(source, self.source(a.min(b - 1)));
        if source.get(..at)?.ends_with(char::is_whitespace)
            || source.get(at..)?.starts_with("[^")
            || source.get(start..at)?.contains(['\r', '\n'])
        {
            return None;
        }
        let tree = Self::parse_tree(source).ok()?;
        // Only splice literal text in an ordinary top-level paragraph. A
        // selection in a link, code span, note, or nested block is ambiguous.
        if !tree.children()?.iter().any(|node| {
            let Node::Paragraph(p) = node else {
                return false;
            };
            p.children.iter().any(|child| {
                let Node::Text(text) = child else {
                    return false;
                };
                text.position.as_ref().is_some_and(|pos| {
                    pos.start.offset <= start
                        && at <= pos.end.offset
                        && source.get(pos.start.offset..pos.end.offset) == Some(text.value.as_str())
                })
            })
        }) {
            return None;
        }
        // Reserve unresolved and literal references too. Introducing a
        // definition must never activate an earlier use of its label.
        let taken = source
            .match_indices("[^")
            .filter_map(|(i, _)| {
                let tail = source[i + 2..].trim_start();
                let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 || !tail[digits..].trim_start().starts_with(']') {
                    return None;
                }
                tail[..digits].parse::<usize>().ok()
            })
            .collect::<BTreeSet<_>>();
        let label = (1..=taken.len() + 1).find(|n| !taken.contains(n))?;
        let marker = format!("[^{label}]");
        let nl = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let suffix = if source.ends_with('\n') { nl } else { "" };
        let gap = if source.ends_with(&format!("{nl}{nl}")) {
            ""
        } else if suffix.is_empty() {
            "\n\n"
        } else {
            "\n"
        };
        let mut next = source.to_owned();
        next.insert_str(at, &marker);
        next.push_str(&gap.replace('\n', nl));
        next.push_str(&format!("{marker}: {body}{suffix}"));
        let updated = Self::parse_tree(&next).ok()?;
        let Node::FootnoteDefinition(def) = updated.children()?.last()? else {
            return None;
        };
        let [Node::Paragraph(paragraph)] = def.children.as_slice() else {
            return None;
        };
        if !matches!(paragraph.children.as_slice(), [Node::Text(text)] if text.value == body) {
            return None;
        }
        let parsed = Self::project(&next, &updated);
        let note = parsed.note_jump([offset + 2; 2])?;
        if !note.to_definition
            || note.label != label.to_string()
            || parsed.notes.len() != self.notes.len() + 1
        {
            return None;
        }
        let mut expected = self.text.clone();
        expected.insert_str(byte(&self.text, b), &format!("[{label}]"));
        expected.push_str(&format!(
            "{gap}[{label}]: {body}{}",
            if suffix.is_empty() { "" } else { "\n" }
        ));
        if parsed.text != expected
            || &next[byte(&next, note.target[0])..byte(&next, note.target[1])] != body
        {
            return None;
        }
        Some((next, [parsed.display(offset + 2); 2]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_shared_note_preserves_spelling_spacing_and_reverse_selection() {
        let raw = "[^Sea]:  Bay.\r\n\r\n海[^sea] and pier[^SEA].\r\n";
        let page = Page::parse(raw).unwrap();
        let at = raw.split("[^SEA]").next().unwrap().chars().count() + 2;
        let sel = [at + 3, at];
        assert_eq!(page.plain_footnote(raw, sel), Some(("Bay.".into(), 2)));
        let (next, visible) = page.revise_footnote(raw, sel, "North 海.").unwrap();
        assert_eq!(next, raw.replace("Bay.", "North 海."));
        let parsed = Page::parse(&next).unwrap();
        assert_eq!(parsed.selection(visible), sel.map(|n| n + 4));
    }

    #[test]
    fn rich_ambiguous_and_structural_notes_are_preserved() {
        for content in [
            "*rich*",
            "a\n    b",
            "a\n\n[^a]: duplicate",
            "a &amp; b",
            "[link](url)",
        ] {
            let raw = format!("Here[^a].\n\n[^a]: {content}");
            let page = Page::parse(&raw).unwrap();
            assert!(
                page.revise_footnote(&raw, [6; 2], "new").is_none(),
                "{content}"
            );
        }
        let raw = "Here[^a].\n\n[^a]: Old";
        let page = Page::parse(raw).unwrap();
        for content in [
            "",
            "# title",
            "- list",
            "two\nlines",
            "*rich*",
            "[link](url)",
        ] {
            assert!(
                page.revise_footnote(raw, [6; 2], content).is_none(),
                "{content}"
            );
        }
    }
}
