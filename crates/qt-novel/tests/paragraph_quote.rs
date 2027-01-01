use qt_novel::page::{BlockStyle, Page};

fn quote(raw: &str, reverse: bool) -> (String, [usize; 2]) {
    let page = Page::parse(raw).unwrap();
    let end = page.text.chars().count();
    page.toggle_block(
        raw,
        if reverse { [end, 0] } else { [0, end] },
        BlockStyle::Quote,
    )
    .expect("simple prose should be quotable")
}

#[test]
fn multi_paragraph_quote_roundtrips_crlf_unicode_and_emphasis() {
    for gap in ["\r\n\r\n", "\r\n\r\n\r\n"] {
        let raw = format!("**Café** 🌊{gap}Second *écho*.");
        let separators = gap.matches("\r\n").count() - 1;
        let expected = format!(
            "> **Café** 🌊\r\n{}\r\n> Second *écho*.",
            vec![">"; separators].join("\r\n")
        );
        for reverse in [false, true] {
            let (quoted, selection) = quote(&raw, reverse);
            assert_eq!(quoted, expected);
            assert_eq!(selection[0] > selection[1], reverse);
            let page = Page::parse(&quoted).unwrap();
            assert_eq!(
                page.text,
                format!(
                    "│ Café 🌊\n{}\n│ Second écho.",
                    vec!["│"; separators].join("\n")
                )
            );
            let (restored, _) = page
                .toggle_block(&quoted, selection, BlockStyle::Quote)
                .expect("quote should toggle back");
            assert_eq!(restored, raw);
            let (redone, _) = quote(&restored, reverse);
            assert_eq!(redone, quoted);
        }
    }
}

#[test]
fn authored_bare_and_spaced_separators_are_projected_and_unquoted() {
    for separator in [">", "> "] {
        let raw = format!("> **First**\n{separator}\n> 🌊 last");
        let page = Page::parse(&raw).unwrap();
        assert_eq!(
            page.text,
            format!("│ First\n{}\n│ 🌊 last", separator.replace('>', "│"))
        );
        let end = page.text.chars().count();
        let (plain, _) = page
            .toggle_block(&raw, [end, 0], BlockStyle::Quote)
            .unwrap();
        assert_eq!(plain, "**First**\n\n🌊 last");
    }
}

#[test]
fn ambiguous_or_mixed_blocks_remain_source_and_bullets_refuse_paragraphs() {
    for raw in [
        "> first\nlazy continuation",
        "> first\n\nordinary prose",
        "> > nested\n> > quote",
        "- outer\n  - nested",
        "~~~\ncode\n~~~",
        "# Heading\n\nprose",
        "prose\n\n- list",
    ] {
        let page = Page::parse(raw).unwrap();
        let end = page.text.chars().count();
        assert!(
            page.toggle_block(raw, [0, end], BlockStyle::Quote)
                .is_none(),
            "{raw}"
        );
    }
    let raw = "> first\n>\n> second";
    let page = Page::parse(raw).unwrap();
    assert!(page.toggle_block(raw, [0, 7], BlockStyle::Quote).is_none());
    let raw = "first\n\nsecond";
    let page = Page::parse(raw).unwrap();
    assert!(
        page.toggle_block(raw, [0, page.text.chars().count()], BlockStyle::Bullets)
            .is_none()
    );
}
