//! Heading locations in the exact Markdown draft supplied by the host.
//! No project, manuscript metadata or filesystem access is needed.
use markdown::{ParseOptions, mdast::Node};
use std::ops::Range;

#[cfg(feature = "outline-probe")]
pub mod incremental;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub title: String,
    pub depth: u8,
    pub line: usize,
    pub bytes: Range<usize>,
    pub selection: [usize; 2],
}

#[derive(Debug, PartialEq, Eq)]
pub struct SectionMove {
    pub text: String,
    pub selection: [usize; 2],
    pub lines: [usize; 2],
    /// The sibling being crossed, at its position before the move.
    pub destination: Heading,
}

/// Swap adjacent sibling sections, retaining their nested headings and the
/// original separators. Coordinates refer to the supplied draft.
pub fn move_section(source: &str, heading: &Heading, down: bool) -> Result<SectionMove, String> {
    let mut original = parse(source)?;
    let rows = locations(source, &original)?;
    let index = rows
        .iter()
        .position(|h| h == heading)
        .ok_or("Heading has changed")?;
    let depth = heading.depth;
    let neighbor = if down {
        (index + 1..rows.len()).find(|&i| rows[i].depth <= depth)
    } else {
        (0..index).rev().find(|&i| rows[i].depth <= depth)
    }
    .ok_or("No adjacent sibling section")?;
    if rows[neighbor].depth != depth {
        return Err("Adjacent section belongs to another level".into());
    }
    let (first, second) = if down {
        (index, neighbor)
    } else {
        (neighbor, index)
    };
    let end = (second + 1..rows.len())
        .find(|&i| rows[i].depth <= depth)
        .map_or(source.len(), |i| rows[i].bytes.start);
    // Heading positions can exclude indentation. Move entire source lines.
    let line_start = |offset: usize| source[..offset].rfind('\n').map_or(0, |n| n + 1);
    let a = line_start(rows[first].bytes.start);
    let b = line_start(rows[second].bytes.start);
    let c = if end == source.len() {
        end
    } else {
        line_start(end)
    };
    if !(a < b && b < c) {
        return Err("Sections have overlapping source ranges".into());
    }
    // Keep line endings and blank lines at their original boundaries,
    // including the final newline (or its absence).
    fn split_tail(s: &str) -> (&str, &str) {
        let core = s.trim_end_matches(['\r', '\n']);
        s.split_at(core.len())
    }
    let (left, sep) = split_tail(&source[a..b]);
    let (right, tail) = split_tail(&source[b..c]);
    if !sep.contains('\n') || left.is_empty() || right.is_empty() {
        return Err("Cannot safely separate these sections".into());
    }
    let moved = if down { left } else { right };
    let start_line = heading.line;
    let end_line = start_line + moved.bytes().filter(|&v| v == b'\n').count();
    let text = format!(
        "{}{}{}{}{}{}",
        &source[..a],
        right,
        sep,
        left,
        tail,
        &source[c..]
    );
    let mut revised = parse(&text)?;
    let result = locations(&text, &revised)?;
    // Compare complete blocks, not just the heading labels. A setext heading,
    // for example, may absorb the preceding paragraph after a move.
    let blocks = original.children_mut().ok_or("No document blocks")?;
    let boundary = |offset| {
        blocks.partition_point(|node| node.position().is_some_and(|pos| pos.start.offset < offset))
    };
    let [start, split, stop] = [a, b, c].map(boundary);
    let before = normalize(&mut original);
    let after = normalize(&mut revised);
    if before != after {
        return Err("This move would change a Markdown reference destination.".into());
    }
    original.children_mut().ok_or("No document blocks")?[start..stop].rotate_left(split - start);
    if original != revised {
        return Err(
            "This move would change Markdown structure. Check the blank lines between sections."
                .into(),
        );
    }
    let at = if down {
        first + rows[second..].partition_point(|h| h.bytes.start < c)
    } else {
        first
    };
    let selection = result.get(at).ok_or("Missing moved heading")?.selection;
    Ok(SectionMove {
        text,
        selection,
        lines: [start_line, end_line],
        destination: rows[neighbor].clone(),
    })
}

// Markdown uses the first definition for each normalized reference label.
fn normalize(tree: &mut Node) -> std::collections::BTreeMap<String, Node> {
    let mut definitions = std::collections::BTreeMap::new();
    let mut stack = vec![tree];
    while let Some(node) = stack.pop() {
        node.position_set(None);
        if let Node::Definition(def) = node {
            definitions
                .entry(def.identifier.clone())
                .or_insert_with(|| node.clone());
        }
        if let Some(children) = node.children_mut() {
            stack.extend(children.iter_mut().rev());
        }
    }
    definitions
}

fn parse(source: &str) -> Result<Node, String> {
    let mut options = ParseOptions::default();
    options.constructs.frontmatter = true;
    markdown::to_mdast(source, &options).map_err(|e| e.to_string())
}

pub fn headings(source: &str) -> Result<Vec<Heading>, String> {
    locations(source, &parse(source)?)
}

fn locations(source: &str, tree: &Node) -> Result<Vec<Heading>, String> {
    let mut result = Vec::new();
    // Only headings of the document itself. Quoted material, list items
    // and code samples don't introduce manuscript sections.
    let mut byte = 0;
    let mut scalar = 0;
    for node in tree.children().into_iter().flatten() {
        let Node::Heading(heading) = node else {
            continue;
        };
        let Some(pos) = &heading.position else {
            continue;
        };
        let bytes = pos.start.offset..pos.end.offset;
        let gap = source
            .get(byte..bytes.start)
            .ok_or("Invalid heading start")?;
        let text = source.get(bytes.clone()).ok_or("Invalid heading end")?;
        let start = scalar + gap.chars().count();
        scalar = start + text.chars().count();
        byte = bytes.end;
        result.push(Heading {
            title: node
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            depth: heading.depth,
            line: pos.start.line,
            bytes,
            selection: [start, scalar],
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_siblings_preserves_subtrees_crlf_and_final_newline() {
        for ending in ["", "\r\n"] {
            let source = format!(
                "# Book\r\n\r\n## Élan\r\nA.  \r\n\r\n### Child\r\nC.\r\n\r\n## Other\r\nB.{ending}"
            );
            let rows = headings(&source).unwrap();
            let moved = move_section(&source, &rows[1], true).unwrap();
            assert_eq!(moved.lines, [3, 7]);
            assert_eq!(
                moved.text,
                format!(
                    "# Book\r\n\r\n## Other\r\nB.\r\n\r\n## Élan\r\nA.  \r\n\r\n### Child\r\nC.{ending}"
                )
            );
            assert_eq!(moved.destination, rows[3]);
            let after = headings(&moved.text).unwrap();
            assert_eq!(moved.selection, after[2].selection);
            let back = move_section(&moved.text, &after[2], false).unwrap();
            assert_eq!(back.text, source);
        }
    }

    #[test]
    fn move_disambiguates_duplicate_headings_and_ignores_code() {
        let source = "# É

## Fog

```md
## False
```

## Fog

🌊";
        let rows = headings(source).unwrap();
        let moved = move_section(source, &rows[2], false).unwrap();
        assert_eq!(
            moved.text,
            "# É

## Fog

🌊

## Fog

```md
## False
```"
        );
        assert_eq!(moved.destination.line, 3);
        assert_eq!(moved.selection, rows[1].selection);
    }

    #[test]
    fn move_does_not_retarget_a_markdown_reference() {
        let source = "# One\n\n[harbour]\n\n[harbour]: west\n\n# Two\n\n[Harbour]: east\n";
        let rows = headings(source).unwrap();
        assert!(
            move_section(source, &rows[0], true)
                .unwrap_err()
                .contains("reference")
        );
    }

    #[test]
    fn move_rejects_stale_headings_and_cross_parent_moves() {
        let source = "# One\n\n## A\n\n# Two\n\n## B\n";
        let rows = headings(source).unwrap();
        assert!(move_section(source, &rows[1], true).is_err());
        assert!(move_section(source, &rows[3], false).is_err());
        assert!(move_section(&source.replace("## A", "## Z"), &rows[1], true).is_err());
        assert!(move_section(source, &rows[0], false).is_err());
    }
    #[test]
    fn exact_locations_track_unsaved_renames_and_duplicate_labels() {
        let original = include_str!("../tests/fixtures/outline-breakwater.md");
        let before = headings(original).unwrap();
        assert_eq!(
            before.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(),
            ["The last crossing", "The signal"]
        );
        let changed = original.replace("The signal", "The beacon");
        let after = headings(&changed).unwrap();
        assert_eq!(before[1].selection, after[1].selection);
        assert_ne!(before[1].title, after[1].title);
        let draft = format!("Été 🌊\n\n{changed}\n\n```md\n## False\n```\n\n## The beacon\n");
        let rows = headings(&draft).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].title, rows[2].title);
        assert!(rows[1].selection[1] < rows[2].selection[0]);
        for h in &rows[1..] {
            let [a, b] = h.selection;
            assert_eq!(&draft[h.bytes.clone()], "## The beacon");
            assert_eq!(
                draft.chars().skip(a).take(b - a).collect::<String>(),
                "## The beacon"
            );
        }
    }
    #[test]
    fn setext_and_inline_markup_use_the_full_original_source() {
        let draft =
            "---\r\ntitle: Draft\r\n---\r\n> # Quote\r\n\r\nThe [**harbour**](place)\r\n----\r\n";
        let rows = headings(draft).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].line, 6);
        assert_eq!(rows[0].title, "The harbour");
        assert_eq!(
            &draft[rows[0].bytes.clone()],
            "The [**harbour**](place)\r\n----"
        );
    }
}
