//! Sample every nonempty selection over the same two-line phrase.
use qt_novel::page::{Format, Page};
fn main() {
    let (mut edits, mut blank, mut refused, mut reversals) = (0, 0, 0, 0);
    for (prefix, suffix) in [
        ("", ""),
        ("**", "**"),
        ("_", "_"),
        ("**_", "_**"),
        ("[", "](abc.md)"),
        ("**[", "](abc.md)**"),
    ] {
        for marker in ["  ", "\\", "    "] {
            for ending in ["\n", "\r\n"] {
                let br = format!("{marker}{ending}");
                let raw = format!("Sea {prefix}青風{br}mist{suffix} now{ending}");
                let p = Page::parse(&raw).unwrap();
                assert_eq!(p.text, "Sea 青風\nmist now\n");
                for l in 4..11 {
                    for r in l + 1..=11 {
                        for fmt in [Format::Bold, Format::Italic] {
                            let first = p.format(&raw, [l, r], fmt);
                            assert_eq!(first, p.format(&raw, [r, l], fmt));
                            if (l, r) == (6, 7) {
                                assert!(first.is_none());
                                blank += 1;
                                continue;
                            }
                            let Some(s) = first else {
                                if refused < 4 {
                                    println!("Refused {raw:?} {l} {r} {fmt:?}");
                                }
                                refused += 1;
                                continue;
                            };
                            edits += 1;
                            let next = Page::parse(&s).unwrap();
                            assert_eq!(next.text, p.text);
                            assert_eq!(s.matches(&br).count(), 1);
                            assert_eq!(
                                s.matches("](abc.md)").count(),
                                raw.matches("](abc.md)").count()
                            );
                            assert_ne!(p.has_format([l, r], fmt), next.has_format([l, r], fmt));
                            if let Some(second) = next.format(&s, [r, l], fmt) {
                                let restored = Page::parse(&second).unwrap();
                                assert_eq!(restored.text, p.text);
                                assert_eq!(second.matches(&br).count(), 1);
                                assert_eq!(
                                    second.matches("](abc.md)").count(),
                                    raw.matches("](abc.md)").count()
                                );
                                assert_eq!(
                                    p.has_format([l, r], fmt),
                                    restored.has_format([l, r], fmt)
                                );
                                reversals += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "{edits} changed in both directions, {blank} newline-only refusals, {refused} other refusals, {reversals} second toggles"
    );
}
