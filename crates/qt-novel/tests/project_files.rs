use anyhow::Result;
use qt_novel::{
    Book, ManuscriptIndex, Reader, ReaderPage, StoryStructure, export_reader_package,
    load_reader_package,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn write(root: &Path, relative: &str, contents: &str) -> Result<()> {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().expect("relative file has a parent"))?;
    fs::write(path, contents)?;
    Ok(())
}

#[test]
fn project_files_keep_chapter_order_and_work_in_reader_graph_search_and_export() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("Existing manuscript");
    write(&root, "drafts/opening.md", "The bell rings.")?;
    write(&root, "drafts/deep/middle.markdown", "A hidden compass.")?;
    write(&root, "ending.md", "The bell rings again.")?;

    let mut book = Book::start_project(
        &root,
        Some((
            PathBuf::from("drafts/opening.md"),
            "Opening".into(),
            "Part one".into(),
        )),
    )?;
    book.link_scene(
        &root,
        PathBuf::from("drafts/deep/middle.markdown"),
        "Middle",
        "Part two",
    )?;
    book.link_scene(&root, PathBuf::from("ending.md"), "Ending", "Part one")?;
    let ending_id = book.scenes[1].id.clone();
    book.assign_chapter(&ending_id, "Part two")?;
    book.save(&root)?;

    assert_eq!(
        book.scenes
            .iter()
            .map(|scene| scene.path())
            .collect::<Vec<_>>(),
        vec![
            PathBuf::from("drafts/opening.md"),
            PathBuf::from("drafts/deep/middle.markdown"),
            PathBuf::from("ending.md"),
        ]
    );

    book.move_chapter("Part two", "Part one")?;
    let publication = fs::read_to_string(qt_novel::compile(&root, &book, "md")?)?;
    assert!(
        publication.find("A hidden compass.").unwrap()
            < publication.find("The bell rings again.").unwrap()
    );
    assert!(publication.find("## Part two").unwrap() < publication.find("## Part one").unwrap());
    book.move_chapter("Part one", "Part two")?;
    let opening = book.scenes[0].id.clone();
    let middle = book.scenes[1].id.clone();
    let ending = book.scenes[2].id.clone();
    let mut graph = StoryStructure::default();
    graph.set_entry(&opening);
    graph.add_choice(&opening, "Skip ahead", &middle)?;
    graph.add_choice(&middle, "Conclude", &ending)?;
    graph.toggle_ending(&ending)?;
    graph.save(&root)?;

    let index = ManuscriptIndex::default();
    let search = index.report(&root, &book, "search", "compass", None)?;
    assert!(search.contains("drafts/deep/middle.markdown:1 · Middle — A hidden compass."));

    let reader = Reader::load(&root)?;
    assert!(matches!(
        reader.start(),
        ReaderPage::Scene { ref id, ref choices, .. }
            if id == &opening && choices.iter().any(|choice| choice.to == middle)
    ));

    let package_root = directory.path().join("reader-package");
    export_reader_package(&root, "existing-manuscript", &package_root)?;
    let package = load_reader_package(&package_root)?;
    assert_eq!(
        package
            .scenes
            .iter()
            .map(|scene| scene.id.as_str())
            .collect::<Vec<_>>(),
        [&opening, &middle, &ending]
    );
    assert_eq!(package.scenes[1].markdown, "A hidden compass.");
    assert_eq!(package.entry, opening);
    assert_eq!(package.choices[&opening][0].to, middle);
    assert!(
        package_root
            .join("manuscript")
            .join(format!("{middle}.md"))
            .is_file()
    );
    Ok(())
}

#[test]
fn project_file_linking_rejects_duplicates_and_path_escapes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("book");
    write(&root, "chapter.md", "A chapter.")?;
    fs::write(directory.path().join("outside.md"), "Outside.")?;
    let mut book = Book::start_project(&root, None)?;

    book.link_scene(&root, PathBuf::from("chapter.md"), "Chapter", "")?;
    assert!(
        book.link_scene(&root, PathBuf::from("chapter.md"), "Again", "")
            .is_err()
    );
    assert!(
        book.link_scene(&root, PathBuf::from("../outside.md"), "Outside", "")
            .is_err()
    );
    assert!(
        book.link_scene(&root, directory.path().join("outside.md"), "Outside", "")
            .is_err()
    );
    assert!(
        book.link_scene(&root, PathBuf::from("chapter\\copy.md"), "Copy", "")
            .is_err()
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn project_file_linking_refuses_symlinked_files_and_directories() -> Result<()> {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("book");
    let outside = directory.path().join("outside");
    fs::create_dir_all(&outside)?;
    fs::write(outside.join("scene.md"), "Outside prose.")?;
    fs::create_dir_all(&root)?;
    symlink(outside.join("scene.md"), root.join("file.md"))?;
    symlink(&outside, root.join("linked"))?;
    let mut book = Book::start_project(&root, None)?;

    assert!(
        book.link_scene(&root, PathBuf::from("file.md"), "File", "")
            .is_err()
    );
    assert!(
        book.link_scene(&root, PathBuf::from("linked/scene.md"), "Directory", "")
            .is_err()
    );
    Ok(())
}

#[test]
fn starting_a_project_refuses_an_existing_manifest() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("book");
    let first = Book::start_project(&root, None)?;
    let manifest = fs::read(root.join("novel.json"))?;

    let error = Book::start_project(&root, None).unwrap_err();
    assert!(error.to_string().contains("Reopen this project"));
    assert_eq!(fs::read(root.join("novel.json"))?, manifest);
    assert_eq!(Book::load(&root)?, first);
    Ok(())
}

#[test]
fn linking_into_a_standalone_book_preserves_managed_assets() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut book = Book::create(root, "Standalone")?;
    write(root, "drafts/prologue.md", "Opening")?;
    write(root, "research/map.md", "A map")?;
    book.link_scene(root, "drafts/prologue.md".into(), "Prologue", "Prologue")?;
    book.save(root)?;
    let snapshot = book.create_snapshot(root, "before")?;
    let alternate = book.create_alternate(root, "branch")?;
    let branch = root.join(".qt/alternates").join(alternate.id);
    assert_eq!(
        fs::read_to_string(branch.join("drafts/prologue.md"))?,
        "Opening"
    );
    assert!(branch.join(".pi/prompts/critique.md").exists());
    write(root, "research/map.md", "Revised")?;
    write(root, "drafts/prologue.md", "Changed")?;
    write(root, "drafts/private.md", "Leave alone")?;
    Book::restore_snapshot(root, &snapshot.id)?;
    assert_eq!(
        fs::read_to_string(root.join("drafts/prologue.md"))?,
        "Opening"
    );
    assert_eq!(
        fs::read_to_string(root.join("drafts/private.md"))?,
        "Leave alone"
    );
    assert_eq!(fs::read_to_string(root.join("research/map.md"))?, "A map");
    Ok(())
}

#[test]
fn project_restore_returns_to_linear_reading_without_touching_neighbors() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    write(root, "drafts/first.md", "First")?;
    let book = Book::start_project(
        root,
        Some(("drafts/first.md".into(), "First".into(), "One".into())),
    )?;
    let saved = book.create_snapshot(root, "linear")?;
    let mut graph = StoryStructure::default();
    graph.set_entry(&book.scenes[0].id);
    graph.save(root)?;
    write(root, "drafts/first.md", "Revision")?;
    write(root, "story/unrelated.md", "Keep")?;
    Book::restore_snapshot(root, &saved.id)?;
    assert!(StoryStructure::load(root)?.is_none());
    assert_eq!(book.scenes[0].read(root)?, "First");
    assert_eq!(fs::read_to_string(root.join("story/unrelated.md"))?, "Keep");
    Ok(())
}
