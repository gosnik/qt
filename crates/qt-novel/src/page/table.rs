//! Cell navigation uses authored content ranges. Formatting and link
//! destinations are mapped by Page when restoring the visible selection.
use super::*;
use markdown::mdast::Table;

#[derive(Debug)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
    pub previous: Option<[usize; 2]>,
    pub next: Option<[usize; 2]>,
}

#[derive(Debug)]
pub(super) struct Grid {
    pub(super) span: Range<usize>,
    columns: usize,
    cells: Vec<[usize; 2]>,
}

impl Grid {
    pub(super) fn preserved_in(&self, next: &Page) -> bool {
        next.tables.iter().any(|other| {
            other.span.start == self.span.start
                && other.columns == self.columns
                && other.cells.len() == self.cells.len()
        })
    }

    pub(super) fn read(
        table: &Table,
        source: &str,
        markers: &mut [Option<char>],
        scalar: impl Fn(usize) -> usize,
    ) -> Option<Self> {
        let columns = table.align.len();
        let position = table.position.as_ref()?;
        let start = position.start.offset;
        let raw = &source[start..position.end.offset];
        let mut cells = Vec::new();
        let mut separators = Vec::new();
        // Use authored separators to find empty cells. The AST has no text
        // child for those cells, and may otherwise normalize missing columns.
        for row in &table.children {
            let Node::TableRow(row) = row else {
                return None;
            };
            if row.children.len() != columns {
                return None;
            }
            let row_position = row.position.as_ref()?;
            let row_start = row_position.start.offset;
            let row_end = row_position.end.offset;
            let line = source.get(row_start..row_end)?;
            if line.contains(['\n', '\r']) {
                return None;
            }
            let mut pipes = Vec::new();
            let mut escaped = false;
            for (i, &b) in line.as_bytes().iter().enumerate() {
                if b == b'|' && !escaped {
                    pipes.push(row_start + i);
                }
                escaped = b == b'\\' && !escaped;
            }
            let blank = |s: &str| s.trim_matches([' ', '\t']).is_empty();
            let leading = pipes.first().is_some_and(|&p| blank(&source[row_start..p]));
            let trailing = pipes
                .last()
                .is_some_and(|&p| blank(&source[p + 1..row_end]));
            // A single pipe cannot serve as both outer delimiters.
            if leading && trailing && pipes.len() == 1 {
                return None;
            }
            let first = if leading { pipes[0] + 1 } else { row_start };
            let last = if trailing { *pipes.last()? } else { row_end };
            let inner: Vec<_> = pipes
                .iter()
                .copied()
                .filter(|&p| p >= first && p < last)
                .collect();
            if inner.len() + 1 != columns {
                return None;
            }
            let mut start = first;
            for (cell, end) in row.children.iter().zip(inner.iter().copied().chain([last])) {
                let Node::TableCell(cell) = cell else {
                    return None;
                };
                let content = &source[start..end];
                if blank(content) {
                    if !cell.children.is_empty() {
                        return None;
                    }
                    // Keep a leading padding character when present. All
                    // authored whitespace remains in place on insertion.
                    let anchor = start + usize::from(!content.is_empty());
                    cells.push([scalar(anchor), scalar(anchor)]);
                } else {
                    let mut a = cell.children.first()?.position()?.start.offset;
                    // A leading text escape can start one byte before the
                    // parser's decoded text span. Tab and the visible caret
                    // must both include the complete source pair.
                    if a > start
                        && source.as_bytes()[a - 1] == b'\\'
                        && source
                            .as_bytes()
                            .get(a)
                            .is_some_and(u8::is_ascii_punctuation)
                    {
                        a -= 1;
                    }
                    let b = cell.children.last()?.position()?.end.offset;
                    if a < start || b > end {
                        return None;
                    }
                    cells.push([scalar(a), scalar(b)]);
                }
                start = end + 1;
            }
            separators.extend(pipes);
        }
        let divider = raw.find('\n')? + 1;
        let alignment = raw[divider..].lines().next()?;
        if !alignment
            .bytes()
            .all(|c| matches!(c, b':' | b'-' | b'|' | b' ' | b'\t'))
        {
            return None;
        }
        for offset in separators {
            markers[offset] = Some('│')
        }
        for (i, c) in alignment.char_indices() {
            if let Some(marker) = match c {
                '|' => Some('┼'),
                ':' | '-' => Some('─'),
                _ => None,
            } {
                markers[start + divider + i] = Some(marker);
            }
        }
        Some(Self {
            span: scalar(start)..scalar(position.end.offset),
            columns,
            cells,
        })
    }

    fn locate(&self, [a, b]: [usize; 2]) -> Option<Cell> {
        let i = self.cells.partition_point(|cell| cell[1] < a.min(b));
        let &[start, end] = self.cells.get(i)?;
        if a.min(b) < start || a.max(b) > end {
            return None;
        }
        Some(Cell {
            row: i / self.columns + 1,
            column: i % self.columns + 1,
            previous: i.checked_sub(1).map(|p| self.cells[p]),
            next: self.cells.get(i + 1).copied(),
        })
    }
}

impl Page {
    // Editing across an alignment row, a guide or even an unmarked cell
    // boundary can silently turn a table into prose. Removing a whole
    // table is intentional and still allowed.
    pub(super) fn edited_grid(&self, left: usize, right: usize, insert: &str) -> Option<&Grid> {
        self.tables.iter().find(|grid| {
            let start = self.display(grid.span.start);
            let end = self.display(grid.span.end);
            if left == right {
                // New lines before or after the table belong to the prose.
                (start < left || (start == left && !insert.ends_with('\n')))
                    && (left < end || (left == end && !insert.starts_with(['\r', '\n'])))
            } else {
                left < end && start < right && !(left <= start && right >= end)
            }
        })
    }

    // Use authored cell boundaries, not the guide glyphs. A writer may
    // also use those glyphs literally inside a cell.
    pub(super) fn table_content(&self, span: Range<usize>) -> Option<Vec<Range<usize>>> {
        let index = self
            .tables
            .partition_point(|g| self.display(g.span.end) <= span.start);
        let grid = self.tables.get(index)?;
        let end = self.display(grid.span.end);
        // Select All and line selections may include the trailing newline.
        if span.start < self.display(grid.span.start)
            || (span.end > end
                && !(span.end == end + 1 && self.text.chars().nth(end) == Some('\n')))
        {
            return None;
        }
        let start = grid
            .cells
            .partition_point(|&[_, b]| self.display(b) <= span.start);
        Some(
            grid.cells[start..]
                .iter()
                .map(|&[a, b]| self.display(a)..self.display(b))
                .take_while(|cell| cell.start < span.end)
                .filter(|cell| !cell.is_empty())
                .map(|cell| cell.start.max(span.start)..cell.end.min(span.end))
                .collect(),
        )
    }

    pub fn table_spans(&self) -> impl Iterator<Item = (Range<usize>, usize)> + '_ {
        self.tables.iter().map(|t| {
            (
                self.display(t.span.start)..self.display(t.span.end),
                t.columns,
            )
        })
    }

    pub fn cell(&self, selection: [usize; 2]) -> Option<Cell> {
        self.tables.iter().find_map(|t| t.locate(selection))
    }

    /// Return the visible text of the header for a body-cell selection.
    /// Source-only link destinations and formatting delimiters are excluded.
    pub fn column_heading(&self, selection: [usize; 2]) -> Option<&str> {
        let grid = self
            .tables
            .iter()
            .find(|grid| grid.locate(selection).is_some())?;
        let cell = grid.locate(selection)?;
        if cell.row == 1 {
            return None;
        }
        let [start, end] = *grid.cells.get(cell.column - 1)?;
        if start == end {
            return None;
        }
        let visible_start = self.display(start);
        let visible_end = self.display(end);
        let text = self
            .text
            .get(byte(&self.text, visible_start)..byte(&self.text, visible_end))?;
        (!text.trim().is_empty()).then_some(text.trim())
    }

    /// Insert a blank row after a selected table row, preserving the source's
    /// newline convention and final-newline choice.
    pub fn insert_table_row(
        &self,
        source: &str,
        selection: [usize; 2],
    ) -> Option<(String, [usize; 2])> {
        let (grid, cell) = self
            .tables
            .iter()
            .find_map(|grid| grid.locate(selection).map(|cell| (grid, cell)))?;
        let start = byte(source, grid.span.start);
        // An empty row inside a list or quote also needs the block prefix.
        // Leave those tables to the source editor.
        let tree = Self::parse_tree(source).ok()?;
        if !tree.children()?.iter().any(|node| {
            matches!(node, Node::Table(t)
            if t.position.as_ref().is_some_and(|p| p.start.offset == start))
        }) {
            return None;
        }
        let raw = source.get(start..byte(source, grid.span.end))?;
        // The second physical line is the divider. For the header, insert
        // after it. Every later row already has the divider before it.
        let line = raw.split_inclusive('\n').nth(cell.row)?;
        let end = line.trim_end_matches(['\r', '\n']);
        let at = start
            + raw
                .split_inclusive('\n')
                .take(cell.row)
                .map(str::len)
                .sum::<usize>()
            + end.len();
        let newline =
            if source[at..].starts_with("\r\n") || (at == source.len() && raw.contains("\r\n")) {
                "\r\n"
            } else {
                "\n"
            };
        let mut changed = source.to_owned();
        changed.insert_str(at, &format!("{newline}|{}", "  |".repeat(grid.columns)));
        let parsed = Self::parse(&changed).ok()?;
        let new_grid = parsed
            .tables
            .iter()
            .find(|g| g.span.start == grid.span.start)?;
        if parsed.tables.len() != self.tables.len()
            || new_grid.columns != grid.columns
            || new_grid.cells.len() != grid.cells.len() + grid.columns
        {
            return None;
        }
        let first = new_grid.cells.get(cell.row * grid.columns)?;
        if *first != [source[..at].chars().count() + newline.len() + 2; 2] {
            return None;
        }
        Some((changed, [parsed.display(first[0]); 2]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cell_edit_cannot_silently_remove_the_table_or_change_its_shape() {
        let original = "| Place | Weather |\r\n| :--- | ---: |\r\n| 海 | Calm |\r\n";
        let page = Page::parse(original).unwrap();
        for (before, after) in [
            ("Calm", "Soft\nrain"),
            ("海 │ Calm", "海 Calm"),
            ("────", "──x─"),
        ] {
            let mut raw = original.to_owned();
            let caret = page.text[..page.text.find(before).unwrap()].chars().count()
                + after.chars().count();
            let edited = page.text.replacen(before, after, 1);
            assert!(
                !page.replace(&mut raw, &edited, caret),
                "{before:?} -> {after:?}"
            );
            assert_eq!(raw, original);
        }
        let mut raw = original.to_owned();
        let edited = page.text.replace("海", "海|Pier");
        let caret = edited[..edited.find("Pier").unwrap()].chars().count() + 4;
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, original.replace("海", "海\\|Pier"));
        let mut raw = original.to_owned();
        assert!(page.replace(&mut raw, "", 0));
        assert_eq!(raw, "");
    }
    #[test]
    fn adding_a_paragraph_before_the_first_cell_moves_the_whole_table() {
        let original = "| Place | Weather |\r\n| :--- | ---: |\r\n| 海 | Calm |\r\n";
        let page = Page::parse(original).unwrap();
        for prefix in ["\n", "Café\n\n"] {
            let mut raw = original.to_owned();
            assert!(page.replace(
                &mut raw,
                &format!("{prefix}{}", page.text),
                prefix.chars().count()
            ));
            assert_eq!(raw, prefix.replace('\n', "\r\n") + original);
            assert_eq!(Page::parse(&raw).unwrap().table_spans().count(), 1);
        }
    }
    #[test]
    fn cells_skip_alignment_and_preserve_escaped_pipes_and_links() {
        let mut raw =
            "| Place | Weather |\r\n| :--- | ---: |\r\n| 海\\|Pier | [Calm](map.md) |\r\n"
                .to_owned();
        let page = Page::parse(&raw).unwrap();
        let anchor = raw[..raw.find("Pier").unwrap()].chars().count();
        let current = page.cell([anchor; 2]).unwrap();
        assert_eq!((current.row, current.column), (2, 1));
        assert!(page.text.contains("海|Pier │ Calm"));
        assert!(page.text.contains("┼ ──── ┼ ──── ┼"));
        let target = current.next.unwrap();
        assert!(page.cell([target[1], target[0]]).unwrap().next.is_none());
        let expected = raw.replace("Calm", "Still");
        let edited = page.text.replace("Calm", "Still");
        let caret = edited[..edited.find("Still").unwrap()].chars().count() + 5;
        assert!(page.replace(&mut raw, &edited, caret));
        assert_eq!(raw, expected);
    }
    #[test]
    fn literal_pipes_are_atomic_in_styled_cells_and_header_links() {
        let original = "| [Place\\|Map](a.md \"潮\") | Weather |\r\n| :--- | ---: |\r\n| **海\\|Pier** | Calm |\r\n";
        let page = Page::parse(original).unwrap();
        let at = page.text[..page.text.find("|Pier").unwrap()]
            .chars()
            .count();
        let range = page.selection([at + 1, at]);
        assert_eq!(range[0] - range[1], 2);
        assert_eq!(page.column_heading(range), Some("Place|Map"));
        for (visible, source) in [
            ("", ""),
            ("|A|B", "\\|A\\|B"),
            ("霧", "霧"),
            ("a\\|b", "a\\\\\\|b"),
        ] {
            let mut raw = original.to_owned();
            let edited = page.text.replace("海|Pier", &format!("海{visible}Pier"));
            assert!(
                page.replace(&mut raw, &edited, at + visible.chars().count()),
                "{visible:?}"
            );
            assert_eq!(
                raw,
                original.replace("海\\|Pier", &format!("海{source}Pier"))
            );
            let next = Page::parse(&raw).unwrap();
            assert_eq!(next.text, edited);
            assert_eq!(next.cell(next.selection([at; 2])).unwrap().column, 1);
        }
    }

    #[test]
    fn leading_escape_is_inside_the_cell_for_navigation_and_replacement() {
        for symbol in ('!'..='~').filter(char::is_ascii_punctuation) {
            let mut raw =
                format!("| Place | B |\r\n| --- | --- |\r\n| \\{symbol}Pier | Next |\r\n");
            let page = Page::parse(&raw).unwrap();
            let at = raw.find('\\').unwrap();
            let visible = page.display(at);
            let selection = page.selection([visible + 1, visible]);
            assert_eq!(selection, [at + 2, at]);
            assert_eq!(page.column_heading(selection), Some("Place"));
            let next = page.cell(selection).unwrap().next.unwrap();
            assert_eq!(page.cell(next).unwrap().previous, Some([at, at + 6]));
            let edited = page.text.replace(&format!("{symbol}Pier"), "A|BPier");
            let expected = raw.replace(&format!("\\{symbol}Pier"), "A\\|BPier");
            assert!(page.replace(&mut raw, &edited, visible + 3));
            assert_eq!(raw, expected);
        }
    }

    #[test]
    fn pipe_after_a_literal_backslash_cannot_expose_a_column() {
        let mut raw = "| A | B |\n|---|---|\n| a\\b | c |\n".to_owned();
        let page = Page::parse(&raw).unwrap();
        let edited = page.text.replace("a\\b", "a\\|b");
        let caret = edited.find("|b").unwrap();
        assert!(page.replace(&mut raw, &edited, edited[..caret].chars().count() + 1));
        assert_eq!(raw, "| A | B |\n|---|---|\n| a\\\\\\|b | c |\n");
    }

    #[test]
    fn escaped_pipes_remain_literal_in_code_and_ragged_tables() {
        for raw in [
            "| A | B |\n|---|---|\n| a\\|b |\n",
            "| A | B |\n|---|---|\n| `a\\|b` | c |\n",
        ] {
            assert!(Page::parse(raw).unwrap().text.contains("a\\|b"));
        }
    }

    #[test]
    fn separators_outside_simple_tables_are_literal() {
        for source in [
            "a | b",
            "```\n| X |\n|---|\n```",
            "| A | B |\n|---|---|\n| X |",
        ] {
            let page = Page::parse(source).unwrap();
            assert_eq!(page.text, source);
            assert!(page.tables.is_empty());
        }
    }

    #[test]
    fn insert_row_below_header_preserves_links_and_selection() {
        let source = "| A | B |\r\n|---|---|\r\n| [one](one.md) | two |\r\n";
        let page = Page::parse(source).unwrap();
        let anchor = source[..source.find('A').unwrap()].chars().count() + 1;
        let (changed, selection) = page.insert_table_row(source, [anchor; 2]).unwrap();
        assert_eq!(
            changed,
            "| A | B |\r\n|---|---|\r\n|  |  |\r\n| [one](one.md) | two |\r\n"
        );
        let new_page = Page::parse(&changed).unwrap();
        let anchor = changed.find("|  |").unwrap() + 2;
        assert_eq!(new_page.selection(selection), [anchor; 2]);
    }

    #[test]
    fn insert_row_after_middle_and_last_rows_keeps_utf8_and_no_final_newline() {
        let source = "| 名 | B |\n|---|---|\n| 中 | two |\n| 末 | three |";
        let page = Page::parse(source).unwrap();
        let middle = source[..source.find('中').unwrap()].chars().count() + 1;
        let (changed, _) = page.insert_table_row(source, [middle; 2]).unwrap();
        assert_eq!(
            changed,
            "| 名 | B |\n|---|---|\n| 中 | two |\n|  |  |\n| 末 | three |"
        );
        let page = Page::parse(&changed).unwrap();
        let last = changed[..changed.find('末').unwrap()].chars().count() + 1;
        let (changed, _) = page.insert_table_row(&changed, [last; 2]).unwrap();
        assert_eq!(
            changed,
            "| 名 | B |\n|---|---|\n| 中 | two |\n|  |  |\n| 末 | three |\n|  |  |"
        );
        assert!(!changed.ends_with('\n'));
    }

    #[test]
    fn insert_row_refuses_nested_table() {
        let source = "- | A | B |\n  |---|---|\n  | x | y |\n";
        let page = Page::parse(source).unwrap();
        let x = source.find('x').unwrap();
        assert!(page.insert_table_row(source, [x; 2]).is_none());
    }

    #[test]
    fn column_heading_projects_visible_styled_and_link_text() {
        let source = "| **名** | [Path](private.md) |\r\n| --- | --- |\r\n| 海 | Calm |\r\n";
        let page = Page::parse(source).unwrap();
        let body = source[..source.find("Calm").unwrap()].chars().count();
        assert_eq!(page.column_heading([body; 2]), Some("Path"));
        assert_eq!(page.column_heading([body + 2, body]), Some("Path"));
    }

    #[test]
    fn column_heading_rejects_header_and_blank_headers() {
        let source = "|  | Weather |\n| --- | --- |\n| Pier | Calm |\n";
        let page = Page::parse(source).unwrap();
        let header = source.find("Weather").unwrap();
        let body = source.find("Pier").unwrap();
        assert_eq!(page.column_heading([header; 2]), None);
        assert_eq!(page.column_heading([body; 2]), None);
    }

    #[test]
    fn explicit_empty_cells_are_reversible_targets() {
        for (source, before, expected, row, column) in [
            (
                "| A | B | C |\r\n| :--- | ---: | --- |\r\n| 海\\|Pier |  | **Calm** |\r\n",
                "|  |",
                "| A | B | C |\r\n| :--- | ---: | --- |\r\n| 海\\|Pier | X | **Calm** |\r\n",
                2,
                2,
            ),
            (
                "A | B | C\n--- | --- | ---\none || three\n",
                "||",
                "A | B | C\n--- | --- | ---\none |X| three\n",
                2,
                2,
            ),
            (
                "| A | B |\n|---|---|\n| | [link](target.md) |\n",
                "| | [",
                "| A | B |\n|---|---|\n| X| [link](target.md) |\n",
                2,
                1,
            ),
            (
                "| A | B |\n|---|---|\n| **one** ||\n",
                " ||",
                "| A | B |\n|---|---|\n| **one** |X|\n",
                2,
                2,
            ),
        ] {
            let mut raw = source.to_owned();
            let page = Page::parse(&raw).unwrap();
            let start = raw.find(before).unwrap();
            let anchor = match before {
                "|  |" => start + 2,
                "||" => start + 1,
                "| | [" => start + 2,
                " ||" => start + 2,
                _ => unreachable!(),
            };
            let anchor = raw[..anchor].chars().count();
            let target = page.cell([anchor; 2]).unwrap();
            assert_eq!((target.row, target.column), (row, column));
            if let Some(previous) = target.previous {
                assert_eq!(page.cell(previous).unwrap().next, Some([anchor; 2]));
            }
            if let Some(next) = target.next {
                assert_eq!(page.cell(next).unwrap().previous, Some([anchor; 2]));
            }
            let visible = page.display(anchor);
            let mut edited = page.text.clone();
            edited.insert(byte(&edited, visible), 'X');
            assert!(page.replace(&mut raw, &edited, visible + 1));
            assert_eq!(raw, expected);

            let page = Page::parse(&raw).unwrap();
            let visible = page.display(anchor);
            let mut edited = page.text.clone();
            edited.remove(byte(&edited, visible));
            assert!(page.replace(&mut raw, &edited, visible));
            assert_eq!(raw, source);
        }
    }
}

#[cfg(test)]
mod format_tests;
