use qt_novel::page::Page;

const PUNCT: &[u8] = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

fn one(ch: char, prefix: &str) {
    let source = format!("{prefix}\\{ch} café.\r\n");
    let page = Page::parse(&source).unwrap();
    let text = page.text.clone();
    let at = prefix.chars().count();
    let slash_hidden = text == format!("{prefix}{ch} café.\n");
    let pair = page.selection([at, at + 1]) == [at, at + 2]
        && page.selection([at + 1, at]) == [at + 2, at];
    let mut deleted = source.clone();
    let mut dtext: Vec<char> = text.chars().collect();
    dtext.remove(at);
    let dtext: String = dtext.into_iter().collect();
    let delete = page.replace(&mut deleted, &dtext, at) && deleted == format!("{prefix} café.\r\n");
    let mut replaced = source.clone();
    let mut rtext: Vec<char> = text.chars().collect();
    rtext[at] = 'X';
    let rtext: String = rtext.into_iter().collect();
    let replace =
        page.replace(&mut replaced, &rtext, at + 1) && replaced == format!("{prefix}X café.\r\n");
    let mut before = source.clone();
    let mut btext: Vec<char> = text.chars().collect();
    btext.insert(at, 'X');
    let btext: String = btext.into_iter().collect();
    let insert_before =
        page.replace(&mut before, &btext, at + 1) && before == format!("{prefix}X\\{ch} café.\r\n");
    let mut after = source.clone();
    let mut atext: Vec<char> = text.chars().collect();
    atext.insert(at + 1, 'X');
    let atext: String = atext.into_iter().collect();
    let insert_after =
        page.replace(&mut after, &atext, at + 2) && after == format!("{prefix}\\{ch}X café.\r\n");
    println!(
        "{ch}\t{prefix:?}\tprojection={slash_hidden}\tselect_pair={pair}\tinsert_before={insert_before}\tinsert_after={insert_after}\tdelete={delete}\treplace={replace}"
    );
}

fn main() {
    for &byte in PUNCT {
        let ch = byte as char;
        one(ch, "前 ");
        one(ch, "");
    }
}
