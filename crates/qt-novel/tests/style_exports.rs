use anyhow::Result;
use qt_novel::writer_profile::{Evidence, Profile, digest, save};
use qt_novel::{
    Book, Reader, compile, export_interactive_html, export_reader_package, export_route_markdown,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn files(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut output = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                pending.push(path);
            } else {
                output.insert(path.strip_prefix(root)?.to_owned(), fs::read(path)?);
            }
        }
    }
    Ok(output)
}

#[test]
fn private_writer_style_and_story_ledger_never_change_reader_or_manuscript_exports() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("manuscript");
    let mut book = Book::create(&root, "Export boundary")?;
    book.add_scene(&root, "Arrival")?;
    fs::write(root.join(book.scenes[0].path()), "The lantern went out.")?;
    fs::write(
        root.join(book.scenes[1].path()),
        "Dawn found the road empty.",
    )?;

    let reader = Reader::load(&root)?;
    let route = reader.route().expect("a linear manuscript has a route");

    let plain_package = temporary.path().join("plain-reader");
    let plain_html = temporary.path().join("plain.html");
    let plain_route = temporary.path().join("plain-route.md");
    export_reader_package(&root, "export-boundary", &plain_package)?;
    export_interactive_html(&root, "export-boundary", &plain_html)?;
    export_route_markdown(&root, &route, &plain_route)?;
    let plain_manuscript = fs::read(compile(&root, &book, "md")?)?;

    let source = "The lantern went out.";
    save(
        &root,
        None,
        Profile {
            preserve: "Keep the private rhythm marker.".into(),
            avoid: "Never publish the private style marker.".into(),
            sources: vec![Evidence {
                path: "manuscript/scene-001.md".into(),
                label: "Private source label".into(),
                digest: digest(source),
                document_digest: digest(source),
                summary: "Private evidence summary".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    )?;

    use qt_novel::story_ledger::{self, Audience, Change, Status};
    let pending = story_ledger::open(&root, &book)?.stage(
        &root,
        &book,
        Change {
            property: "Author plan".into(),
            value: "Never publish this private plan.".into(),
            day: 0,
            scene: book.scenes[0].id.clone(),
            reveal: book.scenes[1].id.clone(),
            span: [0, source.chars().count()],
            revision: digest(source),
            audience: Audience::Author,
        },
        source,
    )?;
    pending.decide(&root, &book, 1, Status::Approved)?;

    let styled_package = temporary.path().join("styled-reader");
    let styled_html = temporary.path().join("styled.html");
    let styled_route = temporary.path().join("styled-route.md");
    export_reader_package(&root, "export-boundary", &styled_package)?;
    export_interactive_html(&root, "export-boundary", &styled_html)?;
    export_route_markdown(&root, &route, &styled_route)?;
    let styled_manuscript = fs::read(compile(&root, &book, "md")?)?;

    assert_eq!(files(&plain_package)?, files(&styled_package)?);
    assert_eq!(fs::read(&plain_html)?, fs::read(&styled_html)?);
    assert_eq!(fs::read(&plain_route)?, fs::read(&styled_route)?);
    assert_eq!(plain_manuscript, styled_manuscript);

    for output in [
        fs::read_to_string(&styled_html)?,
        fs::read_to_string(&styled_route)?,
        String::from_utf8(styled_manuscript)?,
        String::from_utf8(files(&styled_package)?.into_values().flatten().collect())?,
    ] {
        assert!(!output.contains("private style marker"));
        assert!(!output.contains("Writer Style"));
        assert!(!output.contains("Private source label"));
        assert!(!output.contains("Private evidence summary"));
    }
    Ok(())
}
