use qt_novel::page::Page;
fn styles(p: &Page, pos: usize) -> Vec<String> {
    let mut s: Vec<_> = p
        .marks
        .iter()
        .filter(|m| m.visible.contains(&pos))
        .map(|m| format!("{:?}", m.format))
        .collect();
    s.sort();
    s
}
fn main() {
    let openings = [
        "_", "__", "___", "*", "**", "***", "**_", "_**", "*__", "__*", "",
    ];
    let close = |d: &str| d.chars().rev().collect::<String>();
    for a in openings {
        for b in openings {
            for (case, sep) in [
                ("space", " "),
                ("lf", "\n"),
                ("crlf", "\r\n"),
                ("unicode", " "),
                ("links", " "),
                ("enclosing", "\r\n"),
            ] {
                let (first, second) = if case == "unicode" {
                    ("été", "海")
                } else {
                    ("Sea", "mist")
                };
                let (left, right) = if case == "links" {
                    ("[Sea](a.md \"Left\")", "[mist](b.md \"Right\")")
                } else {
                    (first, second)
                };
                let mut src = format!("{a}{left}{}{sep}{b}{right}{}", close(a), close(b));
                if case == "enclosing" {
                    src = format!("[{src}](a.md \"Fog\")");
                }
                let page = Page::parse(&src).unwrap();
                assert_eq!(
                    page.text,
                    format!("{first}{}{second}", sep.replace("\r", "")),
                    "{src:?}"
                );
                let mut raw = src.clone();
                let edited = format!("{first}{second}");
                let cut = first.chars().count();
                let outcome = if !page.replace(&mut raw, &edited, cut) {
                    assert_eq!(raw, src);
                    "refused"
                } else {
                    let next = Page::parse(&raw).unwrap();
                    let ok = next.text == edited
                        && (0..edited.chars().count())
                            .all(|i| styles(&next, i) == styles(&page, i + usize::from(i >= cut)));
                    if case == "links" {
                        assert!(raw.contains(left) && raw.contains(right));
                    }
                    if case == "enclosing" {
                        assert!(raw.ends_with("](a.md \"Fog\")"));
                    }
                    if ok { "exact" } else { "leak" }
                };
                println!("{case}\t{a}\t{b}\t{outcome}\t{src:?}\t{raw:?}");
            }
        }
    }
}
