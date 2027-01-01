use super::{Node, Page, byte};

fn safe_caption(value: &str) -> bool {
    !value.trim().is_empty()
        && value == value.trim()
        && !value
            .chars()
            .any(|c| c.is_control() || "[]\\*_`".contains(c))
}

fn safe_destination(value: &str) -> bool {
    !value.is_empty()
        && value == value.trim()
        && !value.starts_with('/')
        && !value
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
        && value.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg")
        })
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || "/._-~ ()".contains(c))
}

impl Page {
    /// Insert a standalone local illustration after the selected top-level
    /// paragraph, returning the visible caption selection in the new page.
    pub fn insert_illustration(
        &self,
        raw: &str,
        selection: [usize; 2],
        caption: &str,
        destination: &str,
    ) -> Option<(String, [usize; 2])> {
        if self.verbatim || !safe_caption(caption) || !safe_destination(destination) {
            return None;
        }
        let lo = selection[0].min(selection[1]);
        let hi = selection[0].max(selection[1]);
        if hi > raw.chars().count() {
            return None;
        }
        let tree = Self::parse_tree(raw).ok()?;
        let (lo, hi) = (byte(raw, lo), byte(raw, hi));
        let nl = if raw.contains("\r\n") { "\r\n" } else { "\n" };
        let blank = lo == hi
            && (lo == 0 || raw[..lo].ends_with('\n'))
            && (raw[lo..].is_empty() || raw[lo..].starts_with(nl));
        let at = if blank {
            lo
        } else {
            tree.children()?.iter().find_map(|node| {
                let Node::Paragraph(paragraph) = node else {
                    return None;
                };
                let pos = paragraph.position.as_ref()?;
                (pos.start.offset <= lo && hi <= pos.end.offset).then_some(pos.end.offset)
            })?
        };
        // Keep existing separators and the author's final newline convention.
        let before = &raw[..at];
        let after = &raw[at..];
        let pair = format!("{nl}{nl}");
        let prefix = if before.is_empty() || before.ends_with(&pair) {
            ""
        } else if before.ends_with(nl) {
            nl
        } else {
            &pair
        };
        let suffix = if after.is_empty() || after == nl || after.starts_with(&pair) {
            ""
        } else if after.starts_with(nl) {
            nl
        } else {
            &pair
        };
        let marker = format!("![{caption}](<{destination}>)");
        let next = format!("{before}{prefix}{marker}{suffix}{after}");
        let start = at + prefix.len();
        let updated = Self::parse_tree(&next).ok()?;
        // A blank line inside a list, code fence or front matter must not
        // turn the inserted reference into part of a different block.
        let blocks = updated.children()?;
        let index = blocks.iter().position(|node| {
            matches!(node,Node::Paragraph(p) if matches!(p.children.as_slice(), [Node::Image(_)])
                && p.position.as_ref().is_some_and(|pos| pos.start.offset == start && pos.end.offset == start + marker.len()))
        })?;
        let original = tree.children()?;
        if blocks.len() != original.len() + 1
            || original.iter().enumerate().any(|(i, old)| {
                let new = &blocks[i + usize::from(i >= index)];
                let (Some(a), Some(b)) = (old.position(), new.position()) else {
                    return true;
                };
                std::mem::discriminant(old) != std::mem::discriminant(new)
                    || raw[a.start.offset..a.end.offset] != next[b.start.offset..b.end.offset]
            })
        {
            return None;
        }
        let parsed = Self::project(&next, &updated);
        let anchor = next[..start].chars().count() + 2;
        let (range, _, _) = parsed
            .illustrations
            .iter()
            .find(|(r, alt, dest)| r.start == anchor && alt == caption && dest == destination)?;
        let visible = parsed.display(range.start)..parsed.display(range.end);
        Some((next, [visible.start, visible.end]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_after_paragraph_with_crlf_and_visible_caption_selection() {
        let raw = "Before the illustration.\r\n\r\nAfter the illustration.\r\n";
        let page = Page::parse(raw).unwrap();
        let (next, selection) = page
            .insert_illustration(raw, [0; 2], "Harbour lights", "art/pier.png")
            .unwrap();
        assert_eq!(
            next,
            "Before the illustration.\r\n\r\n![Harbour lights](<art/pier.png>)\r\n\r\nAfter the illustration.\r\n"
        );
        assert_eq!(
            &Page::parse(&next).unwrap().text[selection[0]..selection[1]],
            "Harbour lights"
        );
    }

    #[test]
    fn refuses_nested_or_unsafe_insertions() {
        let raw = "> Before **the** illustration.\n";
        let page = Page::parse(raw).unwrap();
        assert!(
            page.insert_illustration(raw, [0; 2], "Lights", "art/pier.png")
                .is_none()
        );
        let plain = Page::parse("Before the illustration.\n").unwrap();
        assert!(
            plain
                .insert_illustration(
                    "Before the illustration.\n",
                    [0; 2],
                    "[bad]",
                    "art/pier.png"
                )
                .is_none()
        );
        assert!(
            plain
                .insert_illustration(
                    "Before the illustration.\n",
                    [0; 2],
                    "Lights",
                    "../secret.png"
                )
                .is_none()
        );
    }

    #[test]
    fn standalone_at_empty_lines_and_after_formatted_unicode_paragraphs() {
        for (raw, at, expected) in [
            ("", 0, "@"),
            ("海 **wind**", 3, "海 **wind**\n\n@"),
            ("A\n\nB", 2, "A\n\n@\n\nB"),
            ("A\r\n", 0, "A\r\n\r\n@\r\n"),
            (
                "![海](<art old.png>)\n\nLast",
                22,
                "![海](<art old.png>)\n\nLast\n\n@",
            ),
        ] {
            let p = Page::parse(raw).unwrap();
            let (next, sel) = p
                .insert_illustration(raw, [at; 2], "海", "art old.png")
                .unwrap();
            assert_eq!(next, expected.replace('@', "![海](<art old.png>)"));
            let visible = Page::parse(&next).unwrap().text;
            assert_eq!(
                sel[0],
                visible[..visible.rfind('海').unwrap()].chars().count()
            );
            assert_eq!(sel[1], sel[0] + 1);
        }
        for raw in ["---\n\ntitle: A\n---", "```\n\ncode\n```", "- A\n\n  B"] {
            let at = raw.find("\n\n").unwrap() + 1;
            assert!(
                Page::parse(raw)
                    .unwrap()
                    .insert_illustration(raw, [at; 2], "Sea", "a.png")
                    .is_none()
            );
        }
    }
}
