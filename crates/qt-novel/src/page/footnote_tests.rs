use super::*;

fn insert(source: &str, visible: &str, body: &str) -> (String, [usize; 2]) {
    let page = Page::parse(source).unwrap();
    let start = page.text[..page.text.find(visible).unwrap()]
        .chars()
        .count();
    let range = [start, start + visible.chars().count()];
    page.insert_footnote(source, range, body).unwrap()
}

#[test]
fn inserts_unicode_note_before_crlf_and_preserves_trailing_newline() {
    let source = "Café 🌊 here\r\nNext line\r\n";
    let (changed, caret) = insert(source, "🌊", "A short note");
    assert_eq!(
        changed,
        "Café 🌊[^1] here\r\nNext line\r\n\r\n[^1]: A short note\r\n"
    );
    let page = Page::parse(&changed).unwrap();
    assert_eq!(page.note_jump(page.selection(caret)).unwrap().label, "1");
}

#[test]
fn inserts_without_final_newline_and_uses_first_available_number() {
    let source = "Intro[^1].\r\n\r\n[^1]: Existing\r\n\r\nUnresolved [^2].\r\n\r\nBody";
    let (changed, _) = insert(source, "Body", "Added");
    assert!(changed.contains("Body[^3]"));
    assert!(changed.contains("Unresolved [^2]"));
    assert!(changed.ends_with("[^3]: Added"));
    assert!(!changed.ends_with('\n'));
}

#[test]
fn leaves_existing_jumps_and_reserved_markers_unchanged() {
    let source = "A[^3].\n\n[^3]: Three\n\nB [^9].\n\n[^9]: Nine\n";
    let (changed, _) = insert(source, "B", "New");
    let page = Page::parse(&changed).unwrap();
    assert!(changed.contains("B[^1]"));
    assert_eq!(page.note_jump([1, 1]).unwrap().label, "3");
    assert!(changed.contains("[^3]: Three") && changed.contains("[^9]: Nine"));
}

#[test]
fn refuses_code_hidden_markers_invalid_selection_and_duplicate_activation() {
    for source in ["`inline code`\n", "```md\ncode\n```\n"] {
        let page = Page::parse(source).unwrap();
        let start = page.text.chars().position(|c| c.is_alphabetic()).unwrap() + 2;
        assert!(
            page.insert_footnote(source, [start, start], "Note")
                .is_none()
        );
    }
    let source = "[^1] here\r\n\r\n[^1]: Note\r\n";
    let page = Page::parse(source).unwrap();
    let at = page.text.find('1').unwrap();
    assert!(page.insert_footnote(source, [at, at + 1], "Note").is_none());
    let source = "Plain prose\n";
    let page = Page::parse(source).unwrap();
    assert!(page.insert_footnote(source, [99, 99], "Note").is_none());
    let range = [0, 5];
    let first = page.insert_footnote(source, range, "Note");
    assert!(first.is_some());
    let (changed, _) = first.unwrap();
    let again = Page::parse(&changed).unwrap();
    assert!(again.insert_footnote(&changed, range, "Again").is_none());
    assert!(again.insert_footnote(&changed, [7, 7], "Again").is_none());
}

#[test]
fn plain_note_cannot_introduce_another_block_link_or_hidden_formatting() {
    let source = "Wind at sea.\r\n\r\n海 [^1] and [^2].\r\n\r\n[^1]: Earlier.\r\n";
    let page = Page::parse(source).unwrap();
    for body in [
        " ",
        "secret\n\n# Heading",
        "*emphasis*",
        "[link](secret.md)",
        "`code`",
        "- item",
    ] {
        assert!(
            page.insert_footnote(source, [4; 2], body).is_none(),
            "{body:?}"
        );
    }
    let (next, _) = page.insert_footnote(source, [4; 2], "North wind.").unwrap();
    assert_eq!(
        next,
        format!(
            "{}\r\n[^3]: North wind.\r\n",
            source.replace("Wind", "Wind[^3]")
        )
    );
}

#[test]
fn emphasis_around_repeated_note_references_preserves_jumps_and_definition() {
    let source = "A[^x] and B[^x].\r\n\r\n[^x]: Café 🌊\r\n";
    let page = Page::parse(source).unwrap();
    let visible_end = page.text.find('.').unwrap();
    for kind in [Format::Bold, Format::Italic] {
        let changed = page.format(source, [0, visible_end], kind).unwrap();
        assert_eq!(
            page.format(source, [visible_end, 0], kind),
            Some(changed.clone())
        );
        let next = Page::parse(&changed).unwrap();
        assert!(changed.contains("[^x]: Café 🌊\r\n"));
        assert_eq!(changed.matches("[^x]").count(), 3);
        let refs = changed
            .match_indices("[^x]")
            .take(2)
            .map(|(at, _)| changed[..at].chars().count() + 2)
            .collect::<Vec<_>>();
        let body = changed[..changed.rfind("Café").unwrap()].chars().count();
        for reference in refs {
            let jump = next.note_jump([reference, reference]).unwrap();
            assert_eq!(jump.label, "x");
            assert!(jump.to_definition);
            assert_eq!(jump.target, [body, body + "Café 🌊".chars().count()]);
        }
        let toggled = next.format(&changed, [visible_end, 0], kind).unwrap();
        assert_eq!(toggled, source);
    }

    let marker = page.text.find('x').unwrap();
    assert!(
        page.format(source, [marker, marker + 1], Format::Bold)
            .is_none()
    );
    let definition = page.text.rfind("[x]").unwrap();
    assert!(
        page.format(source, [definition, definition + 5], Format::Italic)
            .is_none()
    );
}
