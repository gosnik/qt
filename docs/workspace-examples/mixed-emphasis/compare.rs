use qt_novel::page::{Format, Page};
fn main() {
    for src in [
        "one **two** three",
        "one *two* three",
        "one _two_ three",
        "one __two__ three",
        "one [two](notes.md) three",
        "one [**two**](a.md) three",
        "one [**two** words](a.md) three",
        "one **[two](a.md) words** three",
        "**one** two **three**",
        "*one* **two** *three*",
        "one **two *trees* here** three",
        "one ***two*** three",
    ] {
        let p = Page::parse(src).unwrap();
        for kind in [Format::Bold, Format::Italic] {
            for a in 0..p.text.chars().count() {
                for b in a + 1..=p.text.chars().count() {
                    if p.text[a..b].trim() != &p.text[a..b] {
                        continue;
                    }
                    let initial = p.has_format([a, b], kind);
                    let raw = p.format(src, [a, b], kind);
                    let mut roundtrip = None;
                    let s = match &raw {
                        None => "none",
                        Some(r) => {
                            let n = Page::parse(r).unwrap();
                            roundtrip = n.format(r, [b, a], kind);
                            if n.text != p.text || n.has_format([a, b], kind) == initial {
                                "bad"
                            } else if roundtrip.as_deref() == Some(src) {
                                "exact"
                            } else if roundtrip.is_some() {
                                let restored = Page::parse(roundtrip.as_ref().unwrap()).unwrap();
                                assert_eq!(restored.text, p.text);
                                for (i, c) in p
                                    .text
                                    .chars()
                                    .enumerate()
                                    .filter(|(_, c)| !c.is_whitespace())
                                {
                                    for k in [Format::Bold, Format::Italic, Format::Link] {
                                        assert_eq!(
                                            p.has_format([i, i + 1], k),
                                            restored.has_format([i, i + 1], k),
                                            "{src} {kind:?} {a}-{b} {c} {roundtrip:?}"
                                        );
                                    }
                                }
                                "different"
                            } else {
                                "refused-second"
                            }
                        }
                    };
                    println!("{src}\t{kind:?}\t{a}-{b}\t{s}\t{raw:?}\t{roundtrip:?}");
                }
            }
        }
    }
}
