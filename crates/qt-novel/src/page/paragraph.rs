//! Keep an inline style across pasted paragraphs without serializing the file.
use super::{Format, Node, Page, Range, byte};

// Include soft breaks within a paragraph, leaving blank lines and padding
// outside its delimiters. Keep byte offsets so CRLF and spaces round-trip.
fn paragraphs(body: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut span: Option<Range<usize>> = None;
    let mut offset = 0;
    body.split_inclusive('\n')
        .chain([""])
        .filter_map(move |line| {
            let start = offset;
            offset += line.len();
            if line.trim().is_empty() {
                return span.take();
            }
            let end = start + line.trim_end().len();
            let first = offset - line.trim_start().len();
            span.get_or_insert(first..end).end = end;
            None
        })
}

// The parser returns delimiter ranges in source order. Walk only the
// margins of the edited run, once, even for deeply nested emphasis.
fn delimiters(text: &str, mut at: usize, parts: impl Iterator<Item = Range<usize>>) -> String {
    let mut chars = text.chars();
    let mut result = String::new();
    for part in parts {
        result.extend(chars.by_ref().skip(part.start - at).take(part.len()));
        at = part.end;
    }
    result
}

impl Page {
    // Only repeat complete wrappers around plain prose in a root paragraph.
    // Other edits use the existing container, table and cross-style guards.
    pub(super) fn styled_paragraphs(
        &self,
        raw: &str,
        edited: &str,
        visible: Range<usize>,
        insert: &str,
    ) -> Result<Option<String>, ()> {
        let Some(first) = self
            .marks
            .iter()
            .position(|m| m.visible.contains(&visible.start) && visible.end <= m.visible.end)
        else {
            return Ok(None);
        };
        let outer = &self.marks[first];
        // Marks are in source order. A sibling before the selection may
        // intervene between two of its enclosing styles.
        let [a, b] = self.selection([visible.start, visible.end]);
        let split = self.marks.partition_point(|m| m.outer.start < a);
        if split <= first {
            return Ok(None);
        }
        let stack: Vec<_> = self.marks[first..split]
            .iter()
            .enumerate()
            .filter(|(_, m)| m.outer.end > a)
            .collect();
        let Some(&(_, inner)) = stack.last() else {
            return Ok(None);
        };
        let count = stack.len();
        if stack.iter().any(|(_, m)| {
            matches!(m.format, Format::Heading(_))
                || (m.format == Format::Link && m.inner.start != m.outer.start + 1)
                || m.inner.start > a
                || b > m.inner.end
                || m.visible.start > visible.start
                || visible.end > m.visible.end
        }) || stack.windows(2).any(|pair| {
            let parent = &pair[0].1.inner;
            let child = &pair[1].1.outer;
            child.start < parent.start || child.end > parent.end
        }) || self.marks.get(split).is_some_and(|m| m.outer.start < b)
        {
            return Ok(None);
        }
        let from = byte(raw, outer.outer.start);
        let to = byte(raw, outer.outer.end);
        let tree = Self::parse_tree(raw).map_err(|_| ())?;
        if !tree.children().is_some_and(|blocks| {
            blocks.iter().any(|block| {
                matches!(block, Node::Paragraph(_))
                    && block
                        .position()
                        .is_some_and(|p| p.start.offset <= from && to <= p.end.offset)
            })
        }) {
            return Ok(None);
        }
        let begin = byte(raw, inner.inner.start);
        let end = byte(raw, inner.inner.end);
        let original = &raw[begin..end];
        // Keep authored siblings in the source body. Measure the expected
        // style ranges on the matching visible body, without their syntax.
        let mut plain = self.text
            [byte(&self.text, inner.visible.start)..byte(&self.text, inner.visible.end)]
            .to_owned();
        let left = byte(&plain, visible.start - inner.visible.start);
        let right = byte(&plain, visible.end - inner.visible.start);
        let cut = |pos| {
            let at = byte(raw, pos);
            if at > begin && raw[..at].ends_with('\r') && raw[at..].starts_with('\n') {
                at - 1
            } else {
                at
            }
        };
        let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
        let (start, finish) = (cut(a), cut(b));
        if start < begin || finish > end || start > finish {
            return Err(());
        }
        if raw[start..finish].replace("\r\n", "\n") != plain[left..right] {
            return Ok(None);
        }
        plain.replace_range(left..right, insert);
        let mut body = original.to_owned();
        body.replace_range(
            start - begin..finish - begin,
            &insert.replace('\n', newline),
        );
        // The first opening and last closing contain the surrounding
        // words. At a paragraph boundary repeat just the syntax, never
        // those words. Preserve even the exact spelling of a link title.
        let nested = outer.visible != inner.visible;
        if nested && body.trim() != body {
            return Ok(None);
        }
        let open = delimiters(
            &raw[from..begin],
            outer.outer.start,
            stack.iter().map(|(_, m)| m.outer.start..m.inner.start),
        );
        let close = delimiters(
            &raw[end..to],
            inner.inner.end,
            stack.iter().rev().map(|(_, m)| m.inner.end..m.outer.end),
        );
        let mut result = raw[..from].to_owned();
        let mut cursor = 0;
        let mut expected = Vec::new();
        let mut visible_spans = paragraphs(&plain);
        let mut at = inner.visible.start;
        for span in paragraphs(&body) {
            // Bound amplification from long link titles on many short lines.
            if expected.len().saturating_mul(open.len() + close.len()) > 256 * 1024 {
                return Err(());
            }
            let gap = &body[cursor..span.start];
            let prose = &body[span.clone()];
            result.push_str(gap);
            result.push_str(if expected.is_empty() {
                &raw[from..begin]
            } else {
                &open
            });
            result.push_str(prose);
            result.push_str(if nested && span.end == body.len() {
                &raw[end..to]
            } else {
                &close
            });
            at += gap.chars().filter(|&c| c != '\r').count();
            let projected = visible_spans.next().ok_or(())?;
            let len = plain[projected].chars().count();
            expected.push(at..at + len);
            at += len;
            cursor = span.end;
        }
        if expected.is_empty() || visible_spans.next().is_some() {
            return Err(());
        }
        result.push_str(&body[cursor..]);
        result.push_str(&raw[to..]);
        let tree = Self::parse_tree(&result).map_err(|_| ())?;
        // A pasted line must not turn any part of the run into another
        // block type (a code fence, list, heading or footnote definition).
        let new_end = result.len() - (raw.len() - to);
        if tree.children().is_some_and(|blocks| {
            blocks.iter().any(|block| {
                !matches!(block, Node::Paragraph(_))
                    && block
                        .position()
                        .is_some_and(|p| p.start.offset < new_end && from < p.end.offset)
            })
        }) {
            return Err(());
        }
        let next = Self::project(&result, &tree);
        if next.text != edited
            || next.marks.len() != self.marks.len() - count + count * expected.len()
            || self.marks[..first] != next.marks[..first]
        {
            return Err(());
        }
        // The first paragraph keeps the interleaved siblings. All later
        // paragraphs open just the enclosing stack.
        let mut marks = next.marks[split..].iter();
        let mut preceding = first;
        let last = expected.len() - 1;
        for (index, span) in expected.into_iter().enumerate() {
            // Markdown can parse *** as either nesting of bold and italic.
            // Allow that permutation only within an uninterrupted set of
            // emphasis marks covering exactly the same visible characters.
            let mut previous = None;
            let mut bold_delta = 0;
            for &(offset, old) in &stack {
                let new = if index == 0 {
                    let pos = first + offset;
                    if self.marks[preceding..pos] != next.marks[preceding..pos] {
                        return Err(());
                    }
                    preceding = pos + 1;
                    &next.marks[pos]
                } else {
                    marks.next().ok_or(())?
                };
                let mut range = span.clone();
                if index == 0 {
                    range.start -= inner.visible.start - old.visible.start;
                }
                if index == last {
                    range.end += old.visible.end - inner.visible.end;
                }
                let emphasis = |f| matches!(f, Format::Bold | Format::Italic);
                if new.visible != range {
                    return Err(());
                }
                if !emphasis(old.format) || !emphasis(new.format) {
                    if new.format != old.format || bold_delta != 0 {
                        return Err(());
                    }
                    previous = None;
                } else {
                    if previous.as_ref() != Some(&range) && bold_delta != 0 {
                        return Err(());
                    }
                    previous = Some(range);
                    bold_delta += i32::from(new.format == Format::Bold)
                        - i32::from(old.format == Format::Bold);
                }
            }
            if bold_delta != 0 {
                return Err(());
            }
        }
        if self.marks[preceding..split] != next.marks[preceding..split] {
            return Err(());
        }
        // No surrounding markup may be consumed or rebound by the paste.
        let before = raw.chars().count();
        let after = result.chars().count();
        for (old, new) in self.marks[split..].iter().zip(marks) {
            if old.format != new.format
                || before - old.outer.start != after - new.outer.start
                || before - old.outer.end != after - new.outer.end
            {
                return Err(());
            }
        }
        Ok(Some(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_paragraphs_repeat_the_original_style_and_destination_only_around_prose() {
        for (open, close) in [
            ("**", "**"),
            ("__", "__"),
            ("_**", "**_"),
            ("***", "***"),
            ("[***", "***](a.md \"Fog\")"),
            ("***[", "](a.md \"Fog\")***"),
        ] {
            for newline in ["\n", "\r\n"] {
                let wrap = |s: &str| format!("{open}{s}{close}");
                let file = |s: &str| {
                    format!("*Before* {s} [after](b.md){newline}{newline}Tail café.{newline}")
                };
                for (phrase, styled) in [
                    ("海\n霧", wrap(&format!("海{newline}霧"))),
                    (
                        " 海\n\n霧 ",
                        format!(" {}{newline}{newline}{} ", wrap("海"), wrap("霧")),
                    ),
                    (
                        "海\n \n\n霧\n\nétain",
                        format!(
                            "{}{newline} {newline}{newline}{}{newline}{newline}{}",
                            wrap("海"),
                            wrap("霧"),
                            wrap("étain")
                        ),
                    ),
                ] {
                    let mut raw = file(&wrap("mist"));
                    let page = Page::parse(&raw).unwrap();
                    let edited = page.text.replace("mist", phrase);
                    assert!(
                        page.replace(&mut raw, &edited, 7 + phrase.chars().count()),
                        "{raw:?} {phrase:?}"
                    );
                    assert_eq!(raw, file(&styled));
                }
            }
        }
    }

    #[test]
    fn multiline_edits_keep_unselected_text_and_move_breaks_outside_markers() {
        for (at, text, source) in [
            (0, "\n", "In \r\n**mist** now"),
            (0, " 海\n霧 ", "In  **海\r\n霧 mist** now"),
            (2, "\n\n", "In **mi**\r\n\r\n**st** now"),
            (2, "海\n\n霧", "In **mi海**\r\n\r\n**霧st** now"),
        ] {
            let mut raw = "In **mist** now\r\n".to_owned();
            let page = Page::parse(&raw).unwrap();
            let mut edited = page.text.clone();
            edited.insert_str(3 + at, text);
            assert!(page.replace(&mut raw, &edited, 3 + at + text.chars().count()));
            assert_eq!(raw, format!("{source}\r\n"));
        }
    }

    #[test]
    fn ambiguous_or_expansive_paragraph_edits_leave_the_source_untouched() {
        for (source, paste) in [
            ("In **mist** now".to_owned(), "海\n# Heading\n霧".to_owned()),
            ("In **mist** now".into(), "海\n\n[hidden](elsewhere)".into()),
            ("In **[mi](a.md)st and fog** now".into(), "海\n\n霧".into()),
            (
                format!("In [mist](a.md \"{}\") now", "x".repeat(4096)),
                "海\n\n".repeat(80),
            ),
        ] {
            let mut raw = source.clone();
            let page = Page::parse(&raw).unwrap();
            let edited = page.text.replace("mist", &paste);
            assert!(!page.replace(&mut raw, &edited, 3 + paste.chars().count()));
            assert_eq!(raw, source);
        }
    }

    #[test]
    fn paragraph_paste_only_repeats_styles_enclosing_the_selection() {
        for (source, expected) in [
            (
                "**[blue](b.md) _mist_ [falls](c.md)**",
                "**[blue](b.md) _m海_**\n\n**_霧t_ [falls](c.md)**",
            ),
            (
                "**[blue](b.md) mist [falls](c.md)**",
                "**[blue](b.md) m海**\n\n**霧t [falls](c.md)**",
            ),
            (
                "[**mist** _falls_](a.md \"Fog\")",
                "[**m海**](a.md \"Fog\")\n\n[**霧t** _falls_](a.md \"Fog\")",
            ),
            (
                "**[mist](a.md) and fog**",
                "**[m海](a.md)**\n\n**[霧t](a.md) and fog**",
            ),
            ("***mist* falls**", "***m海***\n\n***霧t* falls**"),
            ("**青 *mist***", "**青 *m海***\n\n***霧t***"),
        ] {
            let mut raw = format!("In {source} now\r\n");
            let page = Page::parse(&raw).unwrap();
            let at = page.text[..page.text.find("mist").unwrap()].chars().count();
            let edited = page.text.replace("mist", "m海\n\n霧t");
            assert!(page.replace(&mut raw, &edited, at + 5), "{source}");
            assert_eq!(
                raw,
                format!("In {} now\r\n", expected.replace('\n', "\r\n"))
            );
            assert_eq!(Page::parse(&raw).unwrap().text, edited);
        }
    }

    #[test]
    fn partial_inner_emphasis_replacement_keeps_wider_style_and_sibling_links() {
        for newline in ["\n", "\r\n"] {
            let source = format!(
                "One [before](before.md){newline}{newline}**blue *mist* falls**{newline}{newline}[after](after.md \"Fog\"){newline}"
            );
            let page = Page::parse(&source).unwrap();
            let start = page.text.find("mist").unwrap() + 1;
            let mut edited = page.text.clone();
            edited.replace_range(start..start + 2, "海\n\n霧");
            let mut raw = source.clone();
            assert!(page.replace(&mut raw, &edited, start + 3), "{source:?}");
            let next = Page::parse(&raw).unwrap();
            assert_eq!(next.text, edited);
            assert_eq!(next.inline_link(&raw, [5; 2]), Some("before.md"));
            let after = next.text[..next.text.find("after").unwrap()]
                .chars()
                .count();
            assert_eq!(next.inline_link(&raw, [after; 2]), Some("after.md"));
            assert_eq!(
                raw,
                format!(
                    "One [before](before.md){newline}{newline}**blue *m海***{newline}{newline}***霧t* falls**{newline}{newline}[after](after.md \"Fog\"){newline}"
                )
            );
        }
    }
}
