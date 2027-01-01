use qt_novel::page::{Format, Page};
fn main() {
    let sources = [
        (
            3,
            r#"Escaped \*stars\* and **real** [link](notes.md "A title")"#,
        ),
        (4, "![Harbour lights](art/pier.png) and **text**"),
        (5, "A[^1] and **note**\r\n\r\n[^1]: Café *detail*"),
        (8, "[**blue _sea_**](a.md \"Fog\") then ![霧](img.png)"),
        (9, "A \\_literal\\_ and ***mixed*** prose"),
    ];
    for (id, raw) in sources {
        let page = Page::parse(raw).unwrap();
        let n = page.text.chars().count();
        for style in [Format::Bold, Format::Italic] {
            for a in 0..n {
                for b in a + 1..=n {
                    if page
                        .text
                        .chars()
                        .skip(a)
                        .take(b - a)
                        .all(char::is_whitespace)
                        || page.format(raw, [a, b], style).is_some()
                    {
                        continue;
                    }
                    let (hint, range) = page.emphasis_hint(raw, [a, b], style);
                    let (reverse, r) = page.emphasis_hint(raw, [b, a], style);
                    assert_eq!(hint, reverse);
                    assert_eq!(range, r.map(|[start, end]| [end, start]));
                    let outcome = if let Some([x, y]) = range {
                        assert!(x <= a && b <= y && y <= n && (x < a || b < y));
                        if page.format(raw, [x, y], style).is_some() {
                            "accepted"
                        } else {
                            "refused"
                        }
                    } else {
                        "no expansion"
                    };
                    println!("{id}\t{style:?}\t{a}-{b}\t{hint:?}\t{range:?}\t{outcome}");
                }
            }
        }
    }
}
