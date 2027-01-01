use qt_novel::page::{Format, Page};
fn main() {
    let mut tried = 0;
    let mut applied = 0;
    let mut restored = 0;
    let mut errors = 0;
    for (name, left, right) in [
        ("plain", "潮Pier", "Calm"),
        ("label", "[海\\|Pier](map.md \"潮\")", "Calm"),
        ("guide", "海│Pier", "Calm"),
        ("nested", "[**海\\|Pier**](map.md \"潮\")", "Calm"),
    ] {
        let original = format!(
            "| Place | Weather |\r\n| :--- | ---: |\r\n| {left} | {right} |\r\n\r\nTail\r\n"
        );
        let p = Page::parse(&original).unwrap();
        let start = p
            .text
            .lines()
            .take(2)
            .map(|s| s.chars().count() + 1)
            .sum::<usize>()
            + 2;
        let end = p.text[..p.text.find("Calm").unwrap()].chars().count();
        let before = (tried, applied, restored, errors);
        for lo in start..end - 3 {
            for hi in end + 1..=end + 4 {
                for kind in [Format::Bold, Format::Italic] {
                    for sel in [[lo, hi], [hi, lo]] {
                        tried += 1;
                        let Some(changed) = p.format(&original, sel, kind) else {
                            assert_eq!(lo, start + 1);
                            assert!(matches!(p.text.chars().nth(lo), Some('|' | '│')));
                            let (hint, expand) = p.emphasis_hint(&original, sel, kind);
                            let corrected = if sel[0] == lo {
                                [start, hi]
                            } else {
                                [hi, start]
                            };
                            if name != "guide" {
                                assert_eq!(expand, Some(corrected));
                            }
                            let fixed = p.format(&original, corrected, kind).unwrap();
                            let page = Page::parse(&fixed).unwrap();
                            assert_eq!(page.text, p.text);
                            assert!(page.has_format(corrected, kind));
                            println!(
                                "declined: {name} {kind:?} {hint:?} offered={}",
                                expand.is_some()
                            );
                            continue;
                        };
                        applied += 1;
                        let next = Page::parse(&changed).unwrap();
                        let first = next.source(start);
                        let second = next.source(end);
                        assert_eq!(next.column_heading([first; 2]), Some("Place"));
                        assert_eq!(next.column_heading([second; 2]), Some("Weather"));
                        assert_eq!(next.text, p.text);
                        assert!(
                            changed.starts_with("| Place | Weather |\r\n| :--- | ---: |\r\n| ")
                        );
                        assert!(changed.ends_with(" |\r\n\r\nTail\r\n"));
                        assert_eq!(
                            changed.matches("](map.md \"潮\")").count(),
                            original.matches("](map.md \"潮\")").count()
                        );
                        if !next.has_format(sel, kind) {
                            errors += 1;
                        }
                        if name == "nested" && kind == Format::Bold {
                            continue;
                        }
                        if let Some(rest) = next.format(&changed, sel, kind) {
                            if rest == original {
                                restored += 1;
                            } else {
                                errors += 1;
                                println!("different: {name} {kind:?} {sel:?} {rest:?}");
                            }
                        } else {
                            errors += 1;
                            println!("refused: {name} {kind:?} {sel:?}");
                        }
                    }
                }
            }
        }
        println!(
            "{name}: {} tried, {} applied, {} exact restores, {} unexpected outcomes",
            tried - before.0,
            applied - before.1,
            restored - before.2,
            errors - before.3
        );
    }
    assert_eq!(errors, 0);
}
