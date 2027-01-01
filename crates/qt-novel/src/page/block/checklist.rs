use super::super::{ListUse, Node, Page, byte, list_offsets};
use super::Prefix;

impl Page {
    // The selection has already been checked against this exact projection.
    // Keep list syntax independent of completion. An all-task selection
    // loses its boxes, while a mixed selection retains completed items.
    pub(super) fn toggle_checklist(
        &self,
        raw: &str,
        tree: &Node,
        starts: &[usize],
        visible: [usize; 2],
    ) -> Option<(String, [usize; 2])> {
        let mapped = byte(raw, self.source(starts[0]));
        let first = raw[..mapped].rfind('\n').map_or(0, |i| i + 1);
        // Convert display offsets once. A late selection can span 200 lines.
        let offsets: Vec<_> = self
            .text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(self.text.len()))
            .collect();
        let removing = starts.iter().all(|&at| {
            let i = self.tasks.partition_point(|task| task.line.end < at);
            self.tasks.get(i).is_some_and(|task| {
                let end = offsets[task.line.start];
                self.text[offsets[at]..end].bytes().all(|c| c == b' ')
            })
        });
        let mut source = raw.to_owned();
        let mut expected = self.text.clone();
        let mut selection = visible;
        let mut lines = raw[first..].split('\n');
        let mut offset = first;
        let mut nodes = tree.children()?.iter().peekable();
        let mut markers = Vec::new();
        let mut previous_list = None;
        let mut edits = Vec::new();
        let mut targets = Vec::new();
        let mut shift = 0;
        for &at in starts {
            let row = lines.next()?;
            let line = row.trim_end_matches('\r');
            let start = offset;
            offset += row.len() + 1;
            while nodes
                .peek()
                .is_some_and(|n| n.position().is_some_and(|p| p.end.offset <= start))
            {
                nodes.next();
            }
            let node = nodes
                .peek()
                .filter(|n| n.position().is_some_and(|p| p.start.offset < offset));

            match node {
                Some(Node::List(list)) => {
                    let key = list.position.as_ref()?.start.offset;
                    if previous_list != Some(key) {
                        markers = list_offsets(list, raw, ListUse::Return)?;
                        markers.sort_unstable();
                        previous_list = Some(key);
                    }
                    let prefix = Prefix::read(line)?;
                    let marker = start + prefix.indent.len();
                    markers.binary_search(&marker).ok()?;
                    if prefix.padding != " " || (removing && !prefix.task) {
                        return None;
                    }
                    targets.push(at + shift + prefix.indent.len());
                    if prefix.task && !removing {
                        continue;
                    }
                    let ordered = !prefix.digits.is_empty();
                    let width = prefix.digits.len() + 2;
                    let pos = at + prefix.indent.len() + if ordered { width } else { 0 };
                    let (old, new) = match (ordered, removing) {
                        (true, true) => (2, ""),
                        (true, false) => (0, "☐ "),
                        (false, true) => (1, "•"),
                        (false, false) => (1, "☐"),
                    };
                    edits.push((
                        marker + width,
                        if removing { 4 } else { 0 },
                        if removing { "" } else { "[ ] " },
                        pos,
                        old,
                        new,
                    ));
                    if ordered && !removing {
                        shift += 2;
                    }
                }
                Some(Node::Paragraph(_)) | None if !removing => {
                    if line.starts_with(char::is_whitespace)
                        || Prefix::read(line).is_some()
                        || (line.is_empty() && starts.len() > 1)
                    {
                        return None;
                    }
                    targets.push(at + shift);
                    edits.push((start, 0, "- [ ] ", at, 0, "☐ "));
                    shift += 2;
                }
                _ => return None,
            }
        }
        for (src, len, replacement, pos, old, new) in edits.into_iter().rev() {
            source.replace_range(src..src + len, replacement);
            let from = *offsets.get(pos)?;
            let to = *offsets.get(pos + old)?;
            expected.replace_range(from..to, new);
            for (&before, after) in visible.iter().zip(&mut selection) {
                if before >= pos && old != new.chars().count() {
                    *after -= (before - pos).min(old);
                    *after += new.chars().count();
                }
            }
        }
        let page = Self::parse(&source).ok()?;
        (page.text == expected
            && (removing
                || targets
                    .into_iter()
                    .all(|at| page.task_at([at; 2]).is_some())))
        .then_some((source, selection))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::BlockStyle;

    fn toggle(raw: &str, visible: [usize; 2]) -> Option<(String, [usize; 2])> {
        Page::parse(raw)
            .unwrap()
            .toggle_block(raw, visible, BlockStyle::Checklist)
    }

    #[test]
    fn plain_or_blank_lines_become_editable_tasks() {
        assert_eq!(toggle("", [0; 2]), Some(("- [ ] ".into(), [2; 2])));
        assert_eq!(
            toggle("Tail.\r\n", [6; 2]),
            Some(("Tail.\r\n- [ ] ".into(), [8; 2]))
        );
        let raw = "**Sea**\r\n[café](map.md \"潮\")\r\n\r\nTail.";
        let (next, reversed) = toggle(raw, [8, 0]).unwrap();
        assert_eq!(
            next,
            "- [ ] **Sea**\r\n- [ ] [café](map.md \"潮\")\r\n\r\nTail."
        );
        assert_eq!(reversed, [12, 2]);
        assert_eq!(
            toggle(&next, reversed),
            Some((
                "- **Sea**\r\n- [café](map.md \"潮\")\r\n\r\nTail.".into(),
                reversed
            ))
        );
    }

    #[test]
    fn converting_mixed_lists_keeps_spelling_depth_and_existing_completion() {
        let raw = "09) [X] Keep\n    + **Sea**\n10) [café](map.md)";
        let end = Page::parse(raw).unwrap().text.chars().count();
        let (next, selection) = toggle(raw, [0, end]).unwrap();
        assert_eq!(
            next,
            "09) [X] Keep\n    + [ ] **Sea**\n10) [ ] [café](map.md)"
        );
        assert_eq!(selection, [0, end + 2]);
        let (cleared, selection) = toggle(&next, selection).unwrap();
        assert_eq!(cleared, "09) Keep\n    + **Sea**\n10) [café](map.md)");
        assert_eq!(selection, [0, end - 2]);
    }

    #[test]
    fn ambiguous_structures_never_partially_change() {
        for raw in [
            "# Chapter",
            "> Quote",
            "    code",
            "Sea\n\nTail",
            "Sea\n- [x](map.md)",
            "---\nkey: value\n---",
            "-  two spaces",
            "- text\n  continuation",
            "| A | B |\n|---|---|",
            "1) [x] link\n\n[x]: url",
        ] {
            let end = Page::parse(raw).unwrap().text.chars().count();
            assert_eq!(toggle(raw, [0, end]), None, "{raw:?}");
        }
    }
}
