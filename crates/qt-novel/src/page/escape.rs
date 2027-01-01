//! Punctuation escapes and hard breaks are atomic in editable prose.
use super::Node;

/// Record source scalar ranges in document order. Keep code, unsupported tables, image
/// syntax, destinations and literal fallback blocks out of the text scan.
pub(super) fn project(
    source: &str,
    tree: &Node,
    markers: &[Option<char>],
    hidden: &mut [bool],
    offsets: &[usize],
    tables: &[super::table::Grid],
) -> Vec<std::ops::Range<usize>> {
    let mut atomic = Vec::new();
    let bytes = source.as_bytes();
    let backslashes = bytes.contains(&b'\\');
    if !backslashes && !source.lines().any(|line| line.ends_with("  ")) {
        return atomic;
    }
    let mut todo = vec![tree];
    while let Some(node) = todo.pop() {
        match node {
            // Only traverse tables whose cell boundaries were validated.
            // Unsupported grids still expose their original pipe spelling.
            Node::Table(_)
                if !node.position().is_some_and(|p| {
                    let start = offsets.partition_point(|&i| i < p.start.offset);
                    tables
                        .binary_search_by_key(&start, |grid| grid.span.start)
                        .is_ok()
                }) =>
            {
                continue;
            }
            Node::List(_) | Node::Blockquote(_)
                if !node
                    .position()
                    .is_some_and(|p| markers.get(p.start.offset).is_some_and(Option::is_some)) =>
            {
                continue;
            }
            Node::List(_)
            | Node::Table(_)
            | Node::TableRow(_)
            | Node::TableCell(_)
            | Node::ListItem(_)
            | Node::Blockquote(_)
            | Node::Root(_)
            | Node::Paragraph(_)
            | Node::Heading(_)
            | Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Link(_) => {
                if let Some(children) = node.children() {
                    todo.extend(children.iter().rev());
                }
            }
            Node::Break(line) => {
                let Some(pos) = &line.position else { continue };
                let start = pos.start.offset;
                let end = pos.end.offset;
                // Keep LF as the visible position, including for CRLF. The
                // parser distinguishes hard breaks from literal trailing
                // spaces, escaped backslashes and paragraph endings.
                let Some(prefix) = source[start..end].strip_suffix('\n') else {
                    continue;
                };
                let marker = prefix.strip_suffix('\r').unwrap_or(prefix);
                if marker == "\\" || (marker.len() >= 2 && marker.bytes().all(|b| b == b' ')) {
                    hidden[start..end - 1].fill(true);
                    let first = offsets.partition_point(|&i| i < start);
                    atomic.push(first..first + end - start);
                }
            }
            Node::Text(text) if backslashes => {
                let Some(pos) = &text.position else { continue };
                let mut at = pos.start.offset;
                // The parser can start a text node at the first decoded
                // punctuation, excluding its initial backslash.
                if at > 0 && bytes[at - 1] == b'\\' {
                    at -= 1;
                }
                while at + 1 < pos.end.offset {
                    if bytes[at] == b'\\' && bytes[at + 1].is_ascii_punctuation() {
                        hidden[at] = true;
                        let first = offsets.partition_point(|&i| i < at);
                        atomic.push(first..first + 2);
                        at += 2;
                    } else {
                        at += 1;
                    }
                }
            }
            _ => {}
        }
    }
    atomic
}

#[cfg(test)]
mod tests {
    use crate::page::{Format, Page};
    #[test]
    fn punctuation_escapes_are_atomic_in_both_selection_directions() {
        for symbol in ('!'..='~').filter(char::is_ascii_punctuation) {
            for prefix in ["", "前 "] {
                let at = prefix.chars().count();
                let raw = format!("{prefix}\\{symbol} café.\r\n");
                let page = Page::parse(&raw).unwrap();
                assert_eq!(page.text, format!("{prefix}{symbol} café.\n"));
                assert_eq!(page.selection([at, at + 1]), [at, at + 2]);
                assert_eq!(page.selection([at + 1, at]), [at + 2, at]);
                assert_eq!(page.display(at + 1), at);
                assert_eq!(page.display(at + 2), at + 1);
                for (body, expected, caret) in [
                    (format!("X{symbol}"), format!("X\\{symbol}"), at + 1),
                    (format!("{symbol}X"), format!("\\{symbol}X"), at + 2),
                    (String::new(), String::new(), at),
                    ("海".into(), "海".into(), at + 1),
                ] {
                    let mut changed = raw.clone();
                    let text = format!("{prefix}{body} café.\n");
                    assert!(page.replace(&mut changed, &text, caret), "{raw:?}");
                    assert_eq!(changed, format!("{prefix}{expected} café.\r\n"));
                    assert_eq!(Page::parse(&changed).unwrap().text, text);
                }
            }
        }
    }
    #[test]
    fn escaped_prose_keeps_link_targets_and_distinguishes_literal_blocks() {
        for (source, visible) in [
            (r"\\\*\_\*", r"\*_*"),
            (r"\n \青 \ ", r"\n \青 \ "),
            (r"- \*sea\*", "• *sea*"),
            (r"> \_sea\_", "│ _sea_"),
            (r"- [ ] \*sea\*", "☐ *sea*"),
            (r"`\*code\*`", r"`\*code\*`"),
            ("    \\*code\\*", "    \\*code\\*"),
            ("---\ntitle: \\*sea\\*\n---\n\\*sea\\*", "*sea*"),
        ] {
            assert_eq!(Page::parse(source).unwrap().text, visible, "{source:?}");
        }
        let raw = "前 [\\*sea\\*](a.md \"Fog\") now\r\n";
        let page = Page::parse(raw).unwrap();
        assert_eq!(page.text, "前 *sea* now\n");
        let bold = page.format(raw, [2, 7], Format::Bold).unwrap();
        assert_eq!(bold, "前 [**\\*sea\\***](a.md \"Fog\") now\r\n");
        let next = Page::parse(&bold).unwrap();
        assert_eq!(next.inline_link(&bold, [2, 7]), Some("a.md"));
        assert_eq!(
            next.format(&bold, [7, 2], Format::Bold).as_deref(),
            Some(raw)
        );
    }
}

#[cfg(test)]
mod breaks {
    use crate::page::{Format, Page};

    #[test]
    fn hard_breaks_preserve_source_boundaries_and_nested_formatting() {
        for ending in ["\n", "\r\n"] {
            for marker in ["\\", "  ", "    "] {
                let br = format!("{marker}{ending}");
                for (open, close) in [("", ""), ("**", "**"), ("**_", "_**")] {
                    let raw = format!("In {open}海{br}mist{close} now{ending}");
                    let page = Page::parse(&raw).unwrap();
                    assert_eq!(page.text, "In 海\nmist now\n", "{raw:?}");
                    let at = 4 + open.len();
                    let after = at + br.len();
                    assert_eq!(page.selection([4, 5]), [at, after]);
                    assert_eq!(page.selection([5, 4]), [after, at]);
                    for pos in at..after {
                        assert_eq!(page.display(pos), 4);
                    }
                    assert_eq!(page.display(after), 5);
                    for (body, caret, expected) in [
                        ("風\n", 5, format!("風{br}")),
                        ("\n風", 6, format!("{br}風")),
                        ("", 4, String::new()),
                        (" ", 5, " ".into()),
                    ] {
                        let edited = format!("In 海{body}mist now\n");
                        let mut changed = raw.clone();
                        assert!(page.replace(&mut changed, &edited, caret), "{raw:?}");
                        assert_eq!(changed, raw.replacen(&br, &expected, 1));
                        let next = Page::parse(&changed).unwrap();
                        assert_eq!(next.text, edited);
                        assert_eq!(next.marks.len(), page.marks.len());
                    }
                    if open.is_empty() {
                        let bold = page.format(&raw, [9, 3], Format::Bold).unwrap();
                        assert_eq!(bold, format!("In **海{br}mist** now{ending}"));
                    }
                }
            }
        }
    }

    #[test]
    fn only_parsed_breaks_hide_authored_syntax() {
        for (source, text) in [
            ("Sea  \nmist", "Sea\nmist"),
            ("Sea \\n", "Sea \\n"),
            ("Sea\\\\\nmist", "Sea\\\nmist"),
            ("Sea\\\\\\\nmist", "Sea\\\nmist"),
            ("Sea  \n\nFog", "Sea  \n\nFog"),
            ("Sea  \n", "Sea  \n"),
            ("Sea \nmist", "Sea \nmist"),
            ("`Sea\\\nmist`", "`Sea\\\nmist`"),
            (
                "```\nSea  \nmist\\\nFog\n```",
                "```\nSea  \nmist\\\nFog\n```",
            ),
        ] {
            assert_eq!(Page::parse(source).unwrap().text, text, "{source:?}");
        }
    }
}
