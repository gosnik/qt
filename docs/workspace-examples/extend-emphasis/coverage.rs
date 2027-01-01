use qt_novel::page::{Format, Page};

fn main() {
    let sources = [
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
    ];
    let kinds = [Format::Bold, Format::Italic];
    let mut failures = 0usize;
    let mut refusals = 0usize;
    let mut tested = 0usize;
    let mut out = String::new();
    for (sid, source) in sources.iter().enumerate() {
        let page = Page::parse(source).unwrap();
        let chars: Vec<char> = page.text.chars().collect();
        for &kind in &kinds {
            for a in 0..chars.len() {
                for b in (a + 1)..=chars.len() {
                    if chars[a].is_whitespace() || chars[b - 1].is_whitespace() {
                        continue;
                    }
                    tested += 1;
                    let range = [a, b];
                    let initial: Vec<[bool; 3]> = (0..chars.len())
                        .map(|i| {
                            [
                                page.has_format([i, i + 1], Format::Bold),
                                page.has_format([i, i + 1], Format::Italic),
                                page.has_format([i, i + 1], Format::Link),
                            ]
                        })
                        .collect();
                    let candidate = page.format(source, range, kind);
                    assert_eq!(candidate, page.format(source, [b, a], kind));
                    let Some(changed) = candidate else {
                        refusals += 1;
                        out.push_str(&format!("refusal\t{sid}\t{kind:?}\t{a}-{b}\n"));
                        continue;
                    };
                    let next = Page::parse(&changed).unwrap();
                    if next.text != page.text {
                        failures += 1;
                        out.push_str(&format!("failure\t{sid}\t{kind:?}\t{a}-{b}\ttext\n"));
                        continue;
                    }
                    let mut bad = false;
                    for i in 0..chars.len() {
                        if chars[i].is_whitespace() {
                            continue;
                        }
                        if page.inline_link(source, [i, i + 1])
                            != next.inline_link(&changed, [i, i + 1])
                        {
                            bad = true;
                        }
                        let got = [
                            next.has_format([i, i + 1], Format::Bold),
                            next.has_format([i, i + 1], Format::Italic),
                            next.has_format([i, i + 1], Format::Link),
                        ];
                        let mut want = initial[i];
                        if (a..b).contains(&i) {
                            let style = if kind == Format::Italic { 1 } else { 0 };
                            want[style] = !page.has_format(range, kind);
                        }
                        if got != want {
                            bad = true;
                        }
                    }
                    if !bad {
                        let second = next.format(&changed, [b, a], kind);
                        let status = match second.as_deref() {
                            None => "second-refused",
                            Some(v) if v == *source => "original",
                            Some(v) => {
                                let again = Page::parse(v).unwrap();
                                assert_eq!(again.text, page.text);
                                let mut consistent = true;
                                for (i, c) in chars.iter().enumerate() {
                                    if c.is_whitespace() {
                                        continue;
                                    }
                                    let one = [i, i + 1];
                                    assert_eq!(
                                        page.inline_link(source, one),
                                        again.inline_link(v, one)
                                    );
                                    for style in kinds {
                                        let want = if style == kind && (a..b).contains(&i) {
                                            page.has_format(range, kind)
                                        } else {
                                            page.has_format(one, style)
                                        };
                                        if again.has_format(one, style) != want {
                                            consistent = false;
                                        }
                                    }
                                }
                                if consistent { "reversed" } else { "other" }
                            }
                        };
                        out.push_str(&format!(
                            "{status}\t{sid}\t{kind:?}\t{a}-{b}\t{changed:?}\t{second:?}\n"
                        ));
                    }
                    if bad {
                        failures += 1;
                        out.push_str(&format!("failure\t{sid}\t{kind:?}\t{a}-{b}\tstyle\n"));
                    }
                }
            }
        }
    }
    print!("{out}");
    println!("SUMMARY\ttested={tested}\tfailures={failures}\trefusals={refusals}");
}
