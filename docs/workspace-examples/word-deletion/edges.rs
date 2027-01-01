use qt_novel::page::{Format, Page};
fn main() {
    let mut count = 0;
    for (prefix, suffix) in [
        ("🌊 In ", " now."),
        ("- ", " now.\r\n- Tail"),
        ("9. ", " now.\r\n10. Tail"),
        ("> ", " now."),
        ("## ", " now."),
        ("| Name | Time |\r\n| --- | --- |\r\n| ", " | Night |"),
        ("", ""),
    ] {
        let mut refused = 0;
        let mut ok = 0;
        for token in [
            "*", "_", "**", "__", "***", "___", "__*", "**_", "_**", "*__",
        ] {
            let end = token.chars().rev().collect::<String>();
            for link in [false, true] {
                for gap in [" ", "  ", "\u{a0}"] {
                    let wrap = |phrase: String| {
                        let s = if link {
                            format!("[{phrase}](map.md \"潮\")")
                        } else {
                            phrase
                        };
                        format!("{prefix}{s}{suffix}\r\n\r\nNext.\r\n")
                    };
                    let raw = wrap(format!("{token}Café{gap}海{end}"));
                    let page = Page::parse(&raw).unwrap();
                    for (del, keep, want) in [
                        ("Café", "海", format!("{gap}{token}海{end}")),
                        ("海", "Café", format!("{token}Café{end}{gap}")),
                    ] {
                        let mut result = raw.clone();
                        let edited = page.text.replacen(del, "", 1);
                        let caret = page.text[..page.text.find(del).unwrap()].chars().count();
                        if !page.replace(&mut result, &edited, caret) {
                            assert_eq!(result, raw);
                            refused += 1;
                            continue;
                        }
                        let parsed = Page::parse(&result).unwrap();
                        assert_eq!(result, wrap(want));
                        assert_eq!(parsed.text, edited);
                        let start = edited[..edited.find(keep).unwrap()].chars().count();
                        let selected = [start, start + keep.chars().count()];
                        assert_eq!(parsed.has_format(selected, Format::Bold), token.len() > 1);
                        assert_eq!(
                            parsed.has_format(selected, Format::Italic),
                            token.len() != 2
                        );
                        assert_eq!(parsed.has_format(selected, Format::Link), link);
                        ok += 1;
                    }
                }
            }
        }
        println!("{prefix:?}: {ok} applied, {refused} refused");
        assert_eq!(refused, 0);
        count += ok;
    }
    assert_eq!(count, 840);
}
