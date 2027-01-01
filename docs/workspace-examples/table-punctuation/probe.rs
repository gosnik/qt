use qt_novel::page::{Format, Page};
fn main() {
    let mut total = 0;
    let mut failed = 0;
    for (open, close) in [
        ("", ""),
        ("**", "**"),
        ("[", "](map.md \"潮\")"),
        ("*", "*"),
    ] {
        for symbol in ('!'..='~').filter(char::is_ascii_punctuation) {
            for prefix in ["", "海"] {
                let source = format!(
                    "| Place | B |\r\n| --- | --- |\r\n| {open}{prefix}\\{symbol}Pier{close} | Next |\r\n"
                );
                let p = Page::parse(&source).unwrap();
                let start = "│ Place │ B │\n┼ ─── ┼ ─── ┼\n│ ".chars().count();
                let i = start + prefix.chars().count();
                let mut ok = p.text
                    == format!("│ Place │ B │\n┼ ─── ┼ ─── ┼\n│ {prefix}{symbol}Pier │ Next │\n");
                let [a, b] = p.selection([i, i + 1]);
                ok &= b == a + 2
                    && p.selection([i + 1, i]) == [b, a]
                    && p.column_heading([a, b]) == Some("Place");
                for replacement in ["", "霧", "A|B"] {
                    let edit = format!(
                        "│ Place │ B │\n┼ ─── ┼ ─── ┼\n│ {prefix}{replacement}Pier │ Next │\n"
                    );
                    let mut raw = source.clone();
                    ok &= p.replace(&mut raw, &edit, i + replacement.chars().count())
                        && raw
                            == source.replace(
                                &format!("\\{symbol}Pier"),
                                &format!("{}Pier", replacement.replace('|', "\\|")),
                            );
                }
                if !ok {
                    println!("failed {open:?} {symbol:?} {prefix:?} {:?}", p.text);
                    failed += 1;
                }
                total += 1;
            }
        }
    }
    println!("{total} combinations, {failed} failures");
    for (open, close) in [("", ""), ("[", "](map.md \"潮\")")] {
        let source =
            format!("| Place | B |\r\n| --- | --- |\r\n| {open}海\\|Pier{close} | Next |\r\n");
        let p = Page::parse(&source).unwrap();
        let start = p.text[..p.text.find('海').unwrap()].chars().count();
        for kind in [Format::Bold, Format::Italic] {
            let formatted = p.format(&source, [start, start + 6], kind).unwrap();
            let q = Page::parse(&formatted).unwrap();
            assert_eq!(q.text, p.text);
            assert_eq!(
                q.format(&formatted, [start + 6, start], kind).unwrap(),
                source
            );
        }
    }
    println!("4 format round trips passed");
    assert_eq!(failed, 0);
}
