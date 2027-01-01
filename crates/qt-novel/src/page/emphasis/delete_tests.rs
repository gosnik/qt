use super::{Format, Page};

fn cut(raw: &str, word: &str, expected: &str, survivor: &str, styles: &[Format]) {
    let page = Page::parse(raw).unwrap();
    let caret = page.text[..page.text.find(word).unwrap()].chars().count();
    let edited = page.text.replacen(word, "", 1);
    let mut next = raw.to_owned();
    assert!(page.replace(&mut next, &edited, caret), "{raw:?}");
    assert_eq!(next, expected);
    let after = Page::parse(&next).unwrap();
    assert_eq!(after.text, edited);
    let start = edited[..edited.find(survivor).unwrap()].chars().count();
    for &style in styles {
        assert!(
            after.has_format([start, start + survivor.chars().count()], style),
            "{raw}"
        );
    }
}

#[test]
fn deleting_only_the_word_retains_spaces_and_authored_delimiters() {
    for (open, styles) in [
        ("*", &[Format::Italic][..]),
        ("__", &[Format::Bold]),
        ("***", &[Format::Bold, Format::Italic]),
        ("**_", &[Format::Bold, Format::Italic]),
    ] {
        let close = open.chars().rev().collect::<String>();
        for gap in [" ", "  ", "\u{a0}"] {
            for linked in [true, false] {
                let wrap = |s: String| {
                    let label = if linked {
                        format!("[{s}](map.md \"潮\")")
                    } else {
                        s
                    };
                    format!("In {label} now.\r\n\r\nTail.\r\n")
                };
                let raw = wrap(format!("{open}Café{gap}海{close}"));
                cut(
                    &raw,
                    "Café",
                    &wrap(format!("{gap}{open}海{close}")),
                    "海",
                    styles,
                );
                cut(
                    &raw,
                    "海",
                    &wrap(format!("{open}Café{close}{gap}")),
                    "Café",
                    styles,
                );
            }
        }
    }
}

#[test]
fn deletion_respects_the_surviving_link_and_nested_style_boundaries() {
    cut(
        "A **[blue mist](map.md)**",
        "blue",
        "A **[ mist](map.md)**",
        "mist",
        &[Format::Bold, Format::Link],
    );
    cut(
        "A **_blue_ mist**",
        "blue",
        "A  **mist**",
        "mist",
        &[Format::Bold],
    );
    cut(
        "A **blue _mist_**",
        "mist",
        "A **blue** ",
        "blue",
        &[Format::Bold],
    );
    cut(
        "A **blue mist**",
        "blue ",
        "A **mist**",
        "mist",
        &[Format::Bold],
    );
}

#[test]
fn unsafe_soft_break_deletion_does_not_expose_markup() {
    let mut raw = "A **blue\r\nmist**".to_owned();
    let page = Page::parse(&raw).unwrap();
    assert!(!page.replace(&mut raw, "A \nmist", 2));
    assert_eq!(raw, "A **blue\r\nmist**");
}

#[test]
fn deleting_the_first_word_keeps_the_gap_when_changing_heading_level() {
    for gap in [" ", "  ", "\t"] {
        let raw = format!("## **海{gap}mist** now ###\r\n\r\nTail.\r\n");
        let expected = raw.replace(&format!("**海{gap}"), &format!("{gap}**"));
        cut(
            &raw,
            "海",
            &expected,
            "mist",
            &[Format::Bold, Format::Heading(2)],
        );
        let page = Page::parse(&expected).unwrap();
        for (level, prefix) in [(0, ""), (1, "# "), (3, "### ")] {
            let result = page.format(&expected, [0; 2], Format::Heading(level));
            if level == 0 && gap == "\t" {
                // A leading tab would turn the former heading into indented code.
                assert!(result.is_none());
                continue;
            }
            let result = result.unwrap_or_else(|| panic!("gap {gap:?} level {level}"));
            let close = if level == 0 { "" } else { " ###" };
            assert_eq!(
                result,
                format!("{prefix}{gap}**mist** now{close}\r\n\r\nTail.\r\n")
            );
            assert_eq!(Page::parse(&result).unwrap().text, page.text);
        }
    }
}
