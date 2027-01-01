mod checklist;
use super::{ListUse, Node, Page};

// Block formatting runs on a button press. Bound synchronous parsing and
// the number of prefix edits independently of the normal typing path.
const MAX_BYTES: usize = 256 * 1024;
const MAX_LINES: usize = 200;

pub(super) fn simple_item(child: &Node) -> bool {
    matches!(child, Node::ListItem(item) if item.checked.is_none()
        && matches!(item.children.as_slice(), [Node::Paragraph(_)]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockStyle {
    Checklist,
    Bullets,
    Numbers,
    Quote,
}

// Walk only top-level simple lists and their sublists. A numeric prefix in
// code, a quote or an ordinary paragraph is not an ordered item.
struct ItemContext {
    parent: Option<usize>,
    subtree_end: Option<usize>,
}

fn item_parent(raw: &str, tree: &Node, marker: usize) -> Option<Option<usize>> {
    let item = item_context(raw, tree, marker)?;
    item.subtree_end.is_none().then_some(item.parent)
}

fn item_context(raw: &str, tree: &Node, marker: usize) -> Option<ItemContext> {
    for node in tree.children()? {
        let Node::List(root) = node else { continue };
        let pos = root.position.as_ref()?;
        if !(pos.start.offset..pos.end.offset).contains(&marker) {
            continue;
        }
        super::list_offsets(root, raw, ListUse::Return)?;
        let mut lists = vec![(root, None)];
        while let Some((list, parent)) = lists.pop() {
            for child in &list.children {
                let Node::ListItem(item) = child else {
                    return None;
                };
                let offset = super::list_marker(raw, item.position.as_ref()?)?;
                if offset == marker {
                    // Inserting before existing children could reparent them.
                    let subtree_end = if item.children.len() > 1 {
                        let end = item.position.as_ref()?.end.offset;
                        Some(raw.get(..end)?.trim_end_matches(['\n', '\r']).len())
                    } else {
                        None
                    };
                    return Some(ItemContext {
                        parent,
                        subtree_end,
                    });
                }
                for child in &item.children {
                    if let Node::List(sublist) = child {
                        lists.push((sublist, Some(offset)));
                    }
                }
            }
        }
    }
    None
}

struct Prefix<'a> {
    indent: &'a str,
    digits: &'a str,
    delimiter: char,
    padding: &'a str,
    empty: bool,
    task: bool,
}

impl<'a> Prefix<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let rest = line.trim_start_matches(' ');
        let indent = &line[..line.len() - rest.len()];
        let mark = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &rest[..rest.len() - mark.len()];
        let delimiter = mark.chars().next()?;
        match (digits.len(), delimiter) {
            (0, '-' | '+' | '*' | '>') | (1..=9, '.' | ')') => {}
            _ => return None,
        }
        let rest = &mark[1..];
        let body = rest.trim_start_matches(' ');
        let padding = &rest[..rest.len() - body.len()];
        if padding.len() > 4 || (padding.is_empty() && delimiter != '>') {
            return None;
        }
        let task = super::task::prefix(&line[indent.len()..]).is_some();
        Some(Self {
            indent,
            digits,
            delimiter,
            padding,
            empty: if task {
                body[3..].trim().is_empty()
            } else {
                body.is_empty()
            },
            task,
        })
    }

    fn sibling(&self) -> Option<(String, String)> {
        let Self {
            indent,
            digits,
            delimiter,
            padding,
            ..
        } = self;
        if self.task && digits.is_empty() {
            return Some((format!("{indent}{delimiter} [ ] "), format!("{indent}☐ ")));
        }
        if *delimiter == '>' {
            return Some((format!("{indent}>{padding}"), format!("{indent}│{padding}")));
        }
        if digits.is_empty() {
            return Some((
                format!("{indent}{delimiter}{padding}"),
                format!("{indent}•{padding}"),
            ));
        }
        let n = digits.parse::<u32>().ok()? + 1;
        if n > 999_999_999 {
            return None;
        }
        let prefix = format!(
            "{indent}{n:0width$}{delimiter}{padding}",
            width = digits.len()
        );
        if self.task {
            return Some((format!("{prefix}[ ] "), format!("{prefix}☐ ")));
        }
        Some((prefix.clone(), prefix))
    }
}

impl Page {
    /// Continue a simple list or quotation on plain Return, never on paste or a selection.
    pub fn block_return(&self, raw: &str, at: usize) -> Option<(String, [usize; 2])> {
        if raw.len() > MAX_BYTES || at >= self.positions.len() {
            return None;
        }
        let pos = super::byte(&self.text, at);
        let (before, after) = self.text.split_at(pos);
        let splitting = !after.is_empty() && !after.starts_with('\n');
        let line = before.rsplit('\n').next()?;
        if !line
            .trim_start_matches(' ')
            .starts_with(|c: char| matches!(c, '•' | '│' | '☑' | '☐') || c.is_ascii_digit())
        {
            return None;
        }
        let start = at - line.chars().count();
        let from = super::byte(raw, self.source(start));
        let to = if splitting {
            from + raw.get(from..)?.split('\n').next()?.len()
        } else {
            super::byte(raw, self.source(at))
        };
        if from != 0 && !raw[..from].ends_with('\n') {
            return None;
        }
        let authored = raw.get(from..to)?.trim_end_matches('\r');
        if authored.contains(['\n', '\r', '\t']) {
            return None;
        }
        let prefix = Prefix::read(authored)?;
        if prefix.task && self.task_at([at; 2]).is_none() {
            return None;
        }
        let tree = Self::parse_tree(raw).ok()?;
        let parent = if prefix.delimiter == '>' {
            // A projected rule may belong to a paragraph with an unmarked
            // continuation. Splitting that paragraph could reparent prose.
            let marker = from + prefix.indent.len();
            if !line.strip_prefix(prefix.indent)?.starts_with('│')
                || !tree.children()?.iter().any(|n| matches!(n, Node::Blockquote(q)
                    if q.position.as_ref().is_some_and(|pos| (pos.start.offset..pos.end.offset).contains(&marker))
                    && super::quote_offsets(q, raw, false).is_some()))
                || (prefix.empty && after.lines().nth(1).is_some_and(|s| !s.trim().is_empty()))
            {
                return None;
            }
            None
        } else {
            let item = item_context(raw, &tree, from + prefix.indent.len())?;
            if let Some(end) = item.subtree_end {
                // A sibling belongs after the entire subtree. Never move existing
                // children beneath the new item or split their parent's label.
                if !prefix.task || splitting || prefix.empty {
                    return None;
                }
                let (source, display) = prefix.sibling()?;
                let newline = if raw[end..].starts_with("\r\n")
                    || (end == raw.len() && raw.contains("\r\n"))
                {
                    "\r\n"
                } else {
                    "\n"
                };
                let mut next = raw.to_owned();
                next.insert_str(end, &format!("{newline}{source}"));
                let parsed = Self::parse_tree(&next).ok()?;
                if item_parent(&next, &parsed, end + newline.len() + prefix.indent.len())?
                    != item.parent
                {
                    return None;
                }
                let insertion = self.display(raw[..end].chars().count());
                let mut expected = self.text.clone();
                expected.insert_str(super::byte(&self.text, insertion), &format!("\n{display}"));
                let caret = insertion + 1 + display.chars().count();
                return (Self::project(&next, &parsed).text == expected)
                    .then_some((next, [caret; 2]));
            }
            item.parent
        };
        let end = from + authored.len();
        let newline =
            if raw[end..].starts_with("\r\n") || (end == raw.len() && raw.contains("\r\n")) {
                "\r\n"
            } else {
                "\n"
            };
        if splitting {
            let width = prefix.indent.len()
                + prefix.digits.len()
                + 1
                + prefix.padding.len()
                + if prefix.task && !prefix.digits.is_empty() {
                    2
                } else {
                    0
                };
            // At the first word, split before any hidden link or emphasis
            // opener. A caret inside the marker or its padding is literal.
            if line.chars().count() < width || prefix.empty {
                return None;
            }
            let (source, display) = prefix.sibling()?;
            let list = (prefix.delimiter != '>').then_some((prefix.indent.len(), parent));
            return self.split_block(
                raw,
                &tree,
                at,
                &format!("{newline}{source}"),
                &format!("\n{display}"),
                list,
            );
        }
        let mut next = raw.to_owned();
        let mut expected = self.text.clone();
        let caret = if prefix.empty {
            let (source, display) = if let Some(offset) = parent {
                // Never transfer following children to another parent.
                if after
                    .lines()
                    .skip(1)
                    .find(|s| !s.trim().is_empty())
                    .is_some_and(|s| s.starts_with([' ', '\t']))
                {
                    return None;
                }
                let parent_start = raw[..offset].rfind('\n').map_or(0, |i| i + 1);
                Prefix::read(raw[parent_start..].lines().next()?)?.sibling()?
            } else if from == 0 || before[..before.len() - line.len()].ends_with("\n\n") {
                (String::new(), String::new())
            } else {
                // A blank line prevents lazy paragraph continuation.
                (newline.to_owned(), "\n".to_owned())
            };
            next.replace_range(from..end, &source);
            expected.replace_range(pos - line.len()..pos, &display);
            start + display.chars().count()
        } else {
            let (source, display) = prefix.sibling()?;
            next.insert_str(end, &format!("{newline}{source}"));
            expected.insert_str(pos, &format!("\n{display}"));
            at + 1 + display.chars().count()
        };
        if Self::parse(&next).ok()?.text != expected {
            return None;
        }
        Some((next, [caret; 2]))
    }

    // Close any emphasis spanning the break and reopen it inside the
    // new item. Delimiters must sit against prose, outside adjoining spaces.
    fn split_block(
        &self,
        raw: &str,
        tree: &Node,
        at: usize,
        source_prefix: &str,
        display_prefix: &str,
        list: Option<(usize, Option<usize>)>,
    ) -> Option<(String, [usize; 2])> {
        let mut cut = self.source(at);
        let mut crossing = Vec::new();
        for mark in &self.marks {
            if mark.visible.start == at {
                // The visible character may be inside several openers.
                cut = cut.min(mark.outer.start);
            } else if mark.visible.start < at && at < mark.visible.end {
                if !matches!(mark.format, super::Format::Bold | super::Format::Italic) {
                    return None;
                }
                crossing.push(mark);
            }
        }
        let cut = super::byte(raw, cut);
        // Code, footnote references and unprojected links are literal on
        // Page. Splitting them can silently change their Markdown meaning.
        let mut stack = vec![tree];
        while let Some(node) = stack.pop() {
            if node
                .position()
                .is_some_and(|p| cut <= p.start.offset || cut >= p.end.offset)
            {
                continue;
            }
            match node {
                Node::Root(_)
                | Node::Blockquote(_)
                | Node::List(_)
                | Node::ListItem(_)
                | Node::Paragraph(_)
                | Node::Strong(_)
                | Node::Emphasis(_)
                | Node::Text(_) => {}
                _ => return None,
            }
            if let Some(children) = node.children() {
                stack.extend(children);
            }
        }
        let (left, right) = raw.split_at(cut);
        let mut start = cut;
        let mut end = cut;
        if !crossing.is_empty() {
            start = left.trim_end_matches(' ').len();
            end += right.len() - right.trim_start_matches(' ').len();
        }
        let mut next = raw[..start].to_owned();
        // Resolve scalar ranges once even for deeply nested emphasis.
        let offsets: Vec<_> = raw
            .char_indices()
            .map(|(i, _)| i)
            .chain([raw.len()])
            .collect();
        for mark in crossing.iter().rev() {
            next.push_str(raw.get(*offsets.get(mark.inner.end)?..*offsets.get(mark.outer.end)?)?);
        }
        next.push_str(&raw[start..cut]);
        next.push_str(source_prefix);
        next.push_str(&raw[cut..end]);
        for mark in crossing {
            next.push_str(
                raw.get(*offsets.get(mark.outer.start)?..*offsets.get(mark.inner.start)?)?,
            );
        }
        next.push_str(&raw[end..]);

        let mut parsed = Self::parse_tree(&next).ok()?;
        let mut expected = self.text.clone();
        let pos = super::byte(&self.text, at);
        expected.insert_str(pos, display_prefix);
        let mut shift = display_prefix.chars().count();
        if let Some((indent, parent)) = list {
            let first = raw[..start].rfind('\n').map_or(0, |i| i + 1);
            let mut second = next.get(start..)?.find('\n')? + start + 1;
            // An empty marker cannot interrupt a paragraph. Without a blank
            // line the first nested bullet can become part of its parent's
            // prose. Recheck both markers, including literal ordered digits.
            if item_parent(&next, &parsed, first + indent) != Some(parent) {
                if first == 0 || !Prefix::read(&raw[first..start])?.empty {
                    return None;
                }
                let newline = if raw[..first].ends_with("\r\n") {
                    "\r\n"
                } else {
                    "\n"
                };
                next.insert_str(first, newline);
                second += newline.len();
                parsed = Self::parse_tree(&next).ok()?;
                if item_parent(&next, &parsed, first + newline.len() + indent)? != parent {
                    return None;
                }
                expected.insert(expected[..pos].rfind('\n')? + 1, '\n');
                shift += 1;
            }
            if item_parent(&next, &parsed, second + indent)? != parent {
                return None;
            }
        }
        let page = Self::project(&next, &parsed);
        if page.text != expected {
            return None;
        }
        let caret = at + shift;
        // Check the formatting on each side, including any fully intact links.
        let mut wanted = Vec::new();
        for mark in &self.marks {
            let v = &mark.visible;
            if v.end <= at {
                wanted.push((v.start, v.end, mark.format));
            } else if v.start >= at {
                wanted.push((v.start + shift, v.end + shift, mark.format));
            } else {
                wanted.push((v.start, at.checked_sub(cut - start)?, mark.format));
                wanted.push((caret + (end - cut), v.end + shift, mark.format));
            }
        }
        let mut actual: Vec<_> = page
            .marks
            .iter()
            .map(|m| (m.visible.start, m.visible.end, m.format))
            .collect();
        wanted.sort_by_key(|&(a, b, _)| (a, b));
        actual.sort_by_key(|&(a, b, _)| (a, b));
        (actual == wanted).then_some((next, [caret; 2]))
    }

    // Numbers remain visible, so a text-only round trip cannot distinguish a
    // list from literal prose. Require the complete block in both directions.
    fn toggle_numbers(
        &self,
        raw: &str,
        tree: &Node,
        starts: &[usize],
        visible: [usize; 2],
    ) -> Option<(String, [usize; 2])> {
        let mapped = super::byte(raw, self.source(starts[0]));
        let start = raw[..mapped].rfind('\n').map_or(0, |i| i + 1);
        let mut lines = raw[start..].split_inclusive('\n');
        let mut end = start;
        let mut rows = Vec::new();
        for &at in starts {
            let row = lines.next()?;
            let line = row.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with(char::is_whitespace) {
                return None;
            }
            rows.push((at, end, line));
            end += row.len();
        }
        let end = raw[..end].trim_end_matches(['\r', '\n']).len();
        let shape = |tree: &Node, source: &str, end: usize| {
            let node = tree.children()?.iter().find(|node| {
                node.position().is_some_and(|pos| {
                    pos.start.offset == start
                        && source[..pos.end.offset]
                            .trim_end_matches(['\r', '\n'])
                            .len()
                            == end
                })
            })?;
            match node {
                Node::Paragraph(_) => Some(false),
                Node::List(list)
                    if list.ordered
                        && list.children.len() == starts.len()
                        && list.children.iter().all(simple_item)
                        && super::list_offsets(list, source, ListUse::Format).is_some() =>
                {
                    Some(true)
                }
                _ => None,
            }
        };
        let removing = shape(tree, raw, end)?;
        let mut source = raw.to_owned();
        let mut expected = self.text.clone();
        let mut selection = visible;
        for (i, (at, src, line)) in rows.into_iter().enumerate().rev() {
            let disp = super::byte(&self.text, at);
            let width = if removing {
                let prefix = Prefix::read(line)?;
                if prefix.digits.is_empty() || prefix.empty {
                    return None;
                }
                let width = prefix.digits.len() + 1 + prefix.padding.len();
                if !self.text[disp..].starts_with(&line[..width]) {
                    return None;
                }
                source.replace_range(src..src + width, "");
                expected.replace_range(disp..disp + width, "");
                width
            } else {
                if Prefix::read(line).is_some() {
                    return None;
                }
                let prefix = format!("{}. ", i + 1);
                source.insert_str(src, &prefix);
                expected.insert_str(disp, &prefix);
                prefix.len()
            };
            for (adjusted, original) in selection.iter_mut().zip(visible) {
                if removing {
                    *adjusted -= original.saturating_sub(at).min(width);
                } else if original >= at {
                    *adjusted += width;
                }
            }
        }
        let new_end = source.len() - (raw.len() - end);
        let parsed = Self::parse_tree(&source).ok()?;
        (shape(&parsed, &source, new_end)? != removing
            && Self::project(&source, &parsed).text == expected)
            .then_some((source, selection))
    }

    /// Toggle complete, simple source lines only when the projection proves the result.
    pub fn toggle_block(
        &self,
        raw: &str,
        visible: [usize; 2],
        style: BlockStyle,
    ) -> Option<(String, [usize; 2])> {
        if raw.len() > MAX_BYTES || self.verbatim {
            return None;
        }
        let tree = Self::parse_tree(raw).ok()?;
        let current = Self::project(raw, &tree);
        if current.text != self.text || current.positions != self.positions {
            return None;
        }
        let chars: Vec<char> = self.text.chars().collect();
        if visible.iter().any(|&n| n > chars.len()) {
            return None;
        }
        let low = visible[0].min(visible[1]);
        let high = visible[0].max(visible[1]);
        let start = chars[..low]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |i| i + 1);
        let last = if high > low && chars.get(high - 1) == Some(&'\n') {
            high - 1
        } else {
            high
        };
        let end = chars[last..]
            .iter()
            .position(|&c| c == '\n')
            .map_or(chars.len(), |i| last + i);
        let mut starts = vec![start];
        for (i, c) in chars.iter().enumerate().take(end).skip(start) {
            if *c == '\n' {
                starts.push(i + 1);
            }
        }
        if starts.len() > MAX_LINES {
            return None;
        }
        let (marker, glyph) = match style {
            BlockStyle::Checklist => return self.toggle_checklist(raw, &tree, &starts, visible),
            BlockStyle::Numbers => return self.toggle_numbers(raw, &tree, &starts, visible),
            BlockStyle::Bullets => ('-', '•'),
            BlockStyle::Quote => ('>', '│'),
        };
        let blank = |i| matches!(chars.get(i), None | Some('\n' | '\r'));
        let removing = starts.iter().all(|&i| {
            chars.get(i) == Some(&glyph)
                && (chars.get(i + 1) == Some(&' ') || (style == BlockStyle::Quote && blank(i + 1)))
        });
        if !removing
            && starts.iter().any(|&i| {
                matches!(chars.get(i), Some('•' | '│'))
                    || (blank(i)
                        && (style != BlockStyle::Quote || i == start || starts.last() == Some(&i)))
            })
        {
            return None;
        }
        // A bare quote separator occupies one scalar. Ordinary lines and
        // existing separators written as "> " occupy two.
        let width = |at: usize| {
            if style == BlockStyle::Quote && blank(at + usize::from(removing)) {
                1
            } else {
                2
            }
        };
        let source_start = super::byte(raw, self.source(start));
        let source_end = super::byte(raw, self.source(end));
        for node in tree.children()? {
            let Some(pos) = node.position() else { continue };
            if pos.start.offset <= source_end && pos.end.offset > source_start {
                match node {
                    Node::Paragraph(_) if !removing => {}
                    Node::List(list)
                        if removing
                            && style == BlockStyle::Bullets
                            && list.children.iter().all(simple_item)
                            && super::list_offsets(list, raw, ListUse::Format).is_some() => {}
                    Node::Blockquote(quote) if removing && style == BlockStyle::Quote => {
                        super::quote_offsets(quote, raw, false)?;
                        // Removing only one paragraph can leave the quote
                        // separator attached to a different paragraph.
                        if quote.children.len() > 1
                            && (source_start > pos.start.offset || source_end < pos.end.offset)
                        {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
        }
        let mut result = raw.to_owned();
        let mut expected = self.text.clone();
        for &at in starts.iter().rev() {
            let mapped = super::byte(raw, self.source(at));
            let src = raw[..mapped].rfind('\n').map_or(0, |i| i + 1);
            let disp = super::byte(&self.text, at);
            let n = width(at);
            if removing {
                let prefix = raw.get(src..src + n)?;
                if !matches!(
                    (style, prefix),
                    (BlockStyle::Bullets, "- " | "+ " | "* ") | (BlockStyle::Quote, "> " | ">")
                ) {
                    return None;
                }
                result.replace_range(src..src + n, "");
                expected.replace_range(disp..disp + glyph.len_utf8() + n - 1, "");
            } else {
                let pad = if n == 1 { "" } else { " " };
                result.insert_str(src, &format!("{marker}{pad}"));
                expected.insert_str(disp, &format!("{glyph}{pad}"));
            }
        }
        if Page::parse(&result).ok()?.text != expected {
            return None;
        }
        let map = |value: usize| -> usize {
            let mut adjusted = value as isize;
            for &at in &starts {
                if removing {
                    if value > at {
                        adjusted -= (value - at).min(width(at)) as isize;
                    }
                } else if value >= at {
                    adjusted += width(at) as isize;
                }
            }
            adjusted as usize
        };
        Some((result, [map(visible[0]), map(visible[1])]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbered_lines_preserve_formatting_and_reverse_selection_across_ten() {
        let body = format!("{}**Café**\r\n[sea](blue.md)", "tide\r\n".repeat(8));
        let raw = format!("Top\r\n\r\n{body}\r\n\r\nEnd");
        let page = Page::parse(&raw).unwrap();
        let range = [page.text.chars().count() - 5, 5];
        let (marked, selected) = page.toggle_block(&raw, range, BlockStyle::Numbers).unwrap();
        assert!(marked.ends_with("9. **Café**\r\n10. [sea](blue.md)\r\n\r\nEnd"));
        assert_eq!(selected, [range[0] + 31, 8]);
        assert_eq!(
            Page::parse(&marked)
                .unwrap()
                .toggle_block(&marked, selected, BlockStyle::Numbers),
            Some((raw, range))
        );
        let authored = "009)  Écho\n010) fin";
        assert_eq!(
            Page::parse(authored)
                .unwrap()
                .toggle_block(authored, [2, 18], BlockStyle::Numbers),
            Some(("Écho\nfin".into(), [0, 7]))
        );
    }

    #[test]
    fn numbering_refuses_partial_blocks_and_ambiguous_structures() {
        for (raw, end) in [
            ("one\ntwo", 3),
            ("1. one\n2. two", 4),
            ("1. one\n   - child", 17),
            ("one\n\ntwo", 8),
            ("- task", 6),
            ("[ ] todo", 8),
            ("1. a\ncontinued", 14),
            ("# Title", 5),
        ] {
            assert!(
                Page::parse(raw)
                    .unwrap()
                    .toggle_block(raw, [0, end], BlockStyle::Numbers)
                    .is_none(),
                "{raw}"
            );
        }
    }

    #[test]
    fn only_selected_complete_lines_change_and_complex_containers_stay_intact() {
        let source = "one\ntwo\n\nend";
        let page = Page::parse(source).unwrap();
        let (changed, selection) = page
            .toggle_block(source, [0, 8], BlockStyle::Quote)
            .unwrap();
        assert_eq!(changed, "> one\n> two\n\nend");
        assert_eq!(selection, [2, 12]);
        for raw in [
            "- outer\n  - child",
            "a | b\n--- | ---\nx | y",
            "# Title",
            "> quote",
        ] {
            let page = Page::parse(raw).unwrap();
            assert!(
                page.toggle_block(raw, [0, 1], BlockStyle::Bullets)
                    .is_none(),
                "{raw}"
            );
        }
    }

    #[test]
    fn toggle_preserves_inline_and_refuses_complex_blocks() {
        let raw = "**Café** one\r\nSecond 🌊\r\n";
        let page = Page::parse(raw).unwrap();
        let (changed, selection) = page
            .toggle_block(raw, [page.text.chars().count(), 0], BlockStyle::Bullets)
            .unwrap();
        assert_eq!(changed, "- **Café** one\r\n- Second 🌊\r\n");
        let next = Page::parse(&changed).unwrap();
        assert_eq!(
            next.toggle_block(&changed, selection, BlockStyle::Bullets)
                .unwrap()
                .0,
            raw
        );
        let code = "```\ntext\n```\n";
        assert!(
            Page::parse(code)
                .unwrap()
                .toggle_block(code, [4, 4], BlockStyle::Quote)
                .is_none()
        );
        let task = "- [ ] task\n";
        assert!(
            Page::parse(task)
                .unwrap()
                .toggle_block(task, [0, 3], BlockStyle::Bullets)
                .is_none()
        );
    }
}

#[test]
fn return_preserves_authored_list_and_hidden_suffix() {
    for (source, expected) in [
        (
            "+  **海** [café](a.md)\r\n",
            "+  **海** [café](a.md)\r\n+  \r\n",
        ),
        ("* first\n* ", "* first\n\n"),
        ("- ", ""),
        ("9) [Sea](notes.md)\r\n", "9) [Sea](notes.md)\r\n10) \r\n"),
        ("009. Café", "009. Café\n010. "),
        ("- root\n  + first", "- root\n  + first\n  + "),
        (
            "9. Parent\n   - First\n   - ",
            "9. Parent\n   - First\n10. ",
        ),
        ("- root\n  1) child\n  2) ", "- root\n  1) child\n- "),
        ("2. one\n3. ", "2. one\n\n"),
        ("- one\n- two", "- one\n- two\n- "),
    ] {
        let p = Page::parse(source).unwrap();
        let at = p.text.trim_end_matches('\n').chars().count();
        let (next, caret) = p
            .block_return(source, at)
            .unwrap_or_else(|| panic!("{source:?} {:?}", p.text));
        assert_eq!(next, expected);
        assert_eq!(
            caret[0],
            Page::parse(expected).unwrap().text.chars().count()
                - usize::from(source.ends_with('\n'))
        );
    }
    for source in [
        "• literal",
        "    - code",
        "- [ ]check",
        "> - nested",
        "    1. code",
        "- root\n  2) ordinary\n  3) ",
        "text\n2. ordinary",
        "999999999. limit",
        "1. [x] task\n\n[x]: destination",
        "~~~\n9. example",
    ] {
        let p = Page::parse(source).unwrap();
        assert!(
            p.block_return(source, p.text.chars().count()).is_none(),
            "{source}"
        );
    }
}

#[test]
fn return_preserves_quote_prefix_and_hidden_suffix() {
    for (raw, expected) in [
        ("> one", "> one\n> "),
        ("> one\n", "> one\n> \n"),
        (">Café 🌊", ">Café 🌊\n>"),
        (
            "> **First** [café](notes.md)\r\n",
            "> **First** [café](notes.md)\r\n> \r\n",
        ),
        ("  >  indented", "  >  indented\n  >  "),
        ("> one\n> ", "> one\n\n"),
        ("> one\r\n>\r\n> two\r\n> ", "> one\r\n>\r\n> two\r\n\r\n"),
    ] {
        let page = Page::parse(raw).unwrap();
        let at = page.text.trim_end_matches('\n').chars().count();
        let (next, selection) = page
            .block_return(raw, at)
            .unwrap_or_else(|| panic!("expected quote return for {raw:?}: {:?}", page.text));
        assert_eq!(next, expected);
        let end =
            Page::parse(expected).unwrap().text.chars().count() - usize::from(raw.ends_with('\n'));
        assert_eq!(selection, [end; 2]);
    }
}

#[test]
fn refuses_code_literal_complex_and_lazy_quotes() {
    for (raw, line) in [
        ("```\n> code\n```", 1),
        ("    > literal", 0),
        ("│ literal", 0),
        ("> - nested", 0),
        ("> > inner", 0),
        ("> one\nplain continuation", 0),
        ("> one\n>\n> two", 1),
    ] {
        let page = Page::parse(raw).unwrap();
        let at = page
            .text
            .lines()
            .take(line + 1)
            .map(|s| s.chars().count())
            .sum::<usize>()
            + line;
        assert!(page.block_return(raw, at).is_none(), "{raw:?}");
    }
}

#[test]
fn block_return_splits_visible_text_and_places_caret_after_marker() {
    for (marked, expected, suffix) in [
        (
            "+ [café](notes.md) |sail",
            "+ [café](notes.md) \n+ sail",
            "sail",
        ),
        ("9) **Blue |sail**", "9) **Blue** \n10) **sail**", "sail"),
        ("+ |[café](notes.md)", "+ \n+ [café](notes.md)", "café"),
        ("9) |**sail**", "9) \n10) **sail**", "sail"),
        ("> |Sea breeze", "> \n> Sea breeze", "Sea breeze"),
        ("- root\n  + |child", "- root\n\n  + \n  + child", "child"),
        ("> Sea br|eeze", "> Sea br\n> eeze", "eeze"),
        (
            "- root\r\n  + child |text",
            "- root\r\n  + child \r\n  + text",
            "text",
        ),
        (
            "+ see |[café](notes.md)",
            "+ see \n+ [café](notes.md)",
            "café",
        ),
        ("+ [café](notes.md)|!", "+ [café](notes.md)\n+ !", "!"),
        ("* ***hé|llo***", "* ***hé***\n* ***llo***", "llo"),
    ] {
        let raw = marked.replace('|', "");
        let page = Page::parse(&raw).unwrap();
        let at = page.display(marked.split_once('|').unwrap().0.chars().count());
        let (next, selection) = page
            .block_return(&raw, at)
            .unwrap_or_else(|| panic!("expected split for {marked:?}"));
        assert_eq!(next, expected, "{marked:?}");
        let projected = Page::parse(expected).unwrap();
        let caret = projected.text.strip_suffix(suffix).unwrap().chars().count();
        assert_eq!(selection, [caret; 2], "{marked:?}");
    }
}

#[test]
fn block_return_does_not_split_inside_link_code_or_prefix() {
    for marked in [
        "+ [ca|fé](notes.md) sail",
        "```\n+ code| text\n```",
        "    + code| text",
        "- `co|de`",
        ">| Sea breeze",
        "9) |  item",
        "- |parent\n  - child",
        "1|2. Blue",
        "1. Intro |[ ] todo",
        "1. Intro |# title",
    ] {
        let raw = marked.replace('|', "");
        let page = Page::parse(&raw).unwrap();
        let at = page.display(marked.split_once('|').unwrap().0.chars().count());
        assert!(page.block_return(&raw, at).is_none(), "{marked:?}");
    }
}
