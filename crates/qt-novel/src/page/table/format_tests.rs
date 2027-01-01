use super::super::{Format, Page};

fn span(text: &str, needle: &str) -> [usize; 2] {
    let at = text.find(needle).unwrap();
    let start = text[..at].chars().count();
    [start, start + needle.chars().count()]
}

#[test]
fn formatting_stays_within_one_cell_and_preserves_title_and_escaped_pipe() {
    let raw = "| Place | Weather |\r\n| --- | --- |\r\n| Sea\\|Pier | [Calm](map.md \"潮\") |\r\n";
    let page = Page::parse(raw).unwrap();
    let range = span(&page.text, "Calm");
    let changed = page.format(raw, range, Format::Bold).unwrap();
    assert!(changed.contains("[**Calm**](map.md \"潮\")"));
    assert!(changed.contains("Sea\\|Pier"));
    let next = Page::parse(&changed).unwrap();
    assert!(next.has_format(span(&next.text, "Calm"), Format::Bold));
    assert_eq!(
        next.format(&changed, span(&next.text, "Calm"), Format::Bold),
        Some(raw.into())
    );
}

#[test]
fn mixed_cells_apply_then_clear_as_one_selection() {
    let raw = "| A | B | C |\r\n|:---|---|---:|\r\n| __海__ |  | [Pier\\|West](map.md \"潮\") |\r\n\r\nTail";
    let page = Page::parse(raw).unwrap();
    let [a, b] = span(&page.text, "海 │  │ Pier|West");
    assert!(!page.has_format([a, b], Format::Bold));
    let changed = page.format(raw, [b, a], Format::Bold).unwrap();
    assert_eq!(changed, raw.replace("Pier\\|West", "**Pier\\|West**"));
    let next = Page::parse(&changed).unwrap();
    assert!(next.has_format([a, b], Format::Bold));
    assert_eq!(
        next.format(&changed, [a, b], Format::Bold).unwrap(),
        raw.replace("__", "")
    );
}

#[test]
fn partial_selection_across_alignment_row_skips_structure() {
    let raw = "| One | Two |\n|:---|---:|\n| Sea | Bay |\n";
    let page = Page::parse(raw).unwrap();
    let [a, _] = span(&page.text, "ne");
    let [_, b] = span(&page.text, "Se");
    for range in [[a, b], [b, a]] {
        let changed = page.format(raw, range, Format::Italic).unwrap();
        assert_eq!(changed, "| O*ne* | *Two* |\n|:---|---:|\n| *Se*a | Bay |\n");
        let next = Page::parse(&changed).unwrap();
        assert!(next.has_format(range, Format::Italic));
        assert_eq!(
            next.format(&changed, range, Format::Italic).as_deref(),
            Some(raw)
        );
    }
    assert!(
        page.format(raw, span(&page.text, "┼────┼────┼"), Format::Italic)
            .is_none()
    );
}

#[test]
fn unsupported_content_cannot_result_in_a_partial_operation() {
    let raw = "| A | B |\n|---|---|\n| `x` | y |\n\nTail";
    let page = Page::parse(raw).unwrap();
    for text in ["x", "`x` │ y", "y │\n\nTail"] {
        assert!(
            page.format(raw, span(&page.text, text), Format::Italic)
                .is_none()
        );
    }
}

#[test]
fn selecting_the_entire_table_includes_the_last_newline_but_not_the_guides() {
    let raw = "| A | B |\r\n|---|---|\r\n| x | y |\r\n";
    let page = Page::parse(raw).unwrap();
    let range = [page.text.chars().count(), 0];
    let changed = page.format(raw, range, Format::Bold).unwrap();
    assert_eq!(
        changed,
        "| **A** | **B** |\r\n|---|---|\r\n| **x** | **y** |\r\n"
    );
    let next = Page::parse(&changed).unwrap();
    assert!(next.has_format(range, Format::Bold));
    assert_eq!(
        next.format(&changed, range, Format::Bold).as_deref(),
        Some(raw)
    );
}
