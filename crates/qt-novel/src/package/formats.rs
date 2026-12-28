//! Single-file editions contain no workspace state or author notebook.
use super::*;
use crate::publish::{prose_html, xml};
use crate::{Reader, ReadingRoute};
use std::fmt::Write as _;

fn new_edition(path: &Path, extension: &str, bytes: &[u8]) -> Result<()> {
    ensure!(
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(extension)),
        "Choose a new .{extension} file"
    );
    ensure_no_symlink_components(path)?;
    let parent = path.parent().context("Choose an output directory")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .map_err(|e| e.error)
        .with_context(|| format!("creating {}", path.display()))?;
    crate::book::sync_directory(parent)
}

/// Call under the book lock. The route must still replay on the saved manuscript.
pub fn export_route_markdown(root: &Path, route: &ReadingRoute, destination: &Path) -> Result<()> {
    let reader = Reader::read_snapshot(root)?;
    route.validate(&reader)?;
    let (book, prose) = reader.manuscript();
    let scenes = book
        .scenes
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect::<BTreeMap<_, _>>();
    let mut out = format!("# {}\n", book.title);
    if !book.author.is_empty() {
        writeln!(out, "\n{}", book.author)?;
    }
    for id in route.visited() {
        let scene = scenes.get(id).context("Missing scene on selected route")?;
        scene.ensure_publishable()?;
        if !scene.title.is_empty() {
            writeln!(out, "\n## {}", scene.title)?;
        }
        writeln!(out, "\n{}", prose.get(id).context("Missing route prose")?)?;
    }
    new_edition(destination, "md", out.as_bytes())
}

/// Call under the book lock. The browser never interprets story data as script.
pub fn export_interactive_html(root: &Path, story_id: &str, destination: &Path) -> Result<()> {
    let package = package_from_book(root, story_id)?;
    package.validate()?;
    let html = render_html(&package)?;
    new_edition(destination, "html", html.as_bytes())
}

fn flags(ids: &BTreeSet<String>) -> String {
    ids.iter().map(String::as_str).collect::<Vec<_>>().join(" ")
}

fn render_html(package: &ReaderPackage) -> Result<String> {
    let template = include_str!("reader.html");
    let (top, bottom) = template
        .split_once("<!-- SCENES -->")
        .context("Missing reader template slot")?;
    let mut out = top.to_owned();
    let title = xml(&package.title);
    writeln!(
        out,
        r#"<title>{title}</title></head>
<body data-story="{}" data-entry="{}">
<header><div><strong>{title}</strong><div class="author">{}</div></div>
<nav aria-label="Reading controls"><button id="back">Back</button><button id="restart">Restart</button></nav></header>
<main>"#,
        xml(&package.story_id),
        xml(&package.entry),
        xml(&package.author)
    )?;
    for scene in &package.scenes {
        let id = &scene.id;
        writeln!(
            out,
            r#"<article hidden data-scene="{}" data-discovers="{}">
<h1 tabindex="-1">{}</h1>
{}
<nav aria-label="Choices">"#,
            xml(id),
            package.discoveries.get(id).map(flags).unwrap_or_default(),
            xml(&scene.title),
            prose_html(&scene.markdown)
        )?;
        for choice in package.choices.get(id).into_iter().flatten() {
            let requires_relationships =
                serde_json::to_string(&choice.rules.requires_relationships)?;
            let relationships = serde_json::to_string(&choice.rules.relationships)?;
            writeln!(
                out,
                r#"<button data-to="{}" data-requires="{}" data-forbids="{}" data-grant="{}" data-remove="{}" data-requires-relationships="{}" data-relationships="{}">{}</button>"#,
                xml(&choice.to),
                flags(&choice.requires),
                flags(&choice.rules.forbids),
                flags(&choice.rules.grant),
                flags(&choice.rules.remove),
                xml(&requires_relationships),
                xml(&relationships),
                xml(&choice.label)
            )?;
        }
        out.push_str("</nav>");
        if package.endings.contains(id) {
            out.push_str("<p class=ending>End of this route.</p>");
        } else if package.choices.get(id).is_none_or(Vec::is_empty) {
            out.push_str("<p>This branch stops here without an ending.</p>");
        }
        out.push_str("</article>\n");
    }
    out.push_str(bottom);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReaderPage, Viewpoint};
    use serde_json::json;

    #[test]
    fn conditional_editions_preserve_choices_but_never_include_author_metadata() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut book = Book::create(root, "A <crossing>")?;
        book.add_scene(root, "Landing")?;
        book.add_scene(root, "Cabin")?;
        book.scenes[0].summary = "concealed summary".into();
        book.save(root)?;
        let (a, b, c) = (&book.scenes[0].id, &book.scenes[1].id, &book.scenes[2].id);
        fs::write(root.join(book.scenes[0].path()), "First **light**")?;
        fs::write(root.join(book.scenes[1].path()), "Mooring")?;
        fs::write(
            root.join(book.scenes[2].path()),
            "Unvisited </script><script>bad()</script>",
        )?;
        fs::write(root.join("story/notes.json"),json!({"notes":[{"state":"approved","kind":"secret","claim":"author only","reader_at":[b],"sources":[{"scene":b}]}]}).to_string())?;
        let mut graph = StoryStructure::default();
        graph.set_entry(a);
        graph.add_choice(a, "Land", b)?;
        graph.add_choice(b, "Return", a)?;
        graph.add_choice(a, "<Open>", c)?;
        graph.toggle_ending(c)?;
        graph
            .discoveries
            .insert(b.clone(), BTreeSet::from(["key".into()]));
        graph.choices.get_mut(a).unwrap()[1]
            .requires
            .insert("key".into());
        graph.extra.insert("private".into(), json!("editor only"));
        graph.save(root)?;
        let html = root.join("edition.html");
        export_interactive_html(root, "voyage", &html)?;
        let output = fs::read_to_string(&html)?;
        assert!(output.contains("First <strong>light</strong>"));
        assert!(output.contains("&lt;Open&gt;") && output.contains("&lt;script&gt;"));
        assert_eq!(output.matches("<script>").count(), 1);
        for hidden in ["author only", "editor only", "concealed summary"] {
            assert!(!output.contains(hidden));
        }
        assert!(export_interactive_html(root, "voyage", &html).is_err());
        let files = root.join("files");
        export_reader_package(root, "voyage", &files)?;
        let edition = load_reader_package(&files)?;
        assert_eq!(edition.schema, 2);
        assert_eq!(edition.choices[a][1].requires, edition.discoveries[b]);
        let reader = Reader::load(root)?;
        let mut route = reader.route().unwrap();
        for _ in 0..2 {
            let ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
                panic!("missing scene")
            };
            route.follow(&choices[0]);
        }
        let path = root.join("path.md");
        export_route_markdown(root, &route, &path)?;
        let text = fs::read_to_string(&path)?;
        assert_eq!(text.matches("First **light**").count(), 2);
        assert!(
            text.contains("Mooring")
                && !text.contains("Unvisited")
                && !text.contains("author only")
        );
        assert!(export_route_markdown(root, &route, &path).is_err());
        let ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
            panic!("missing scene")
        };
        route.follow(&choices[1]);
        // The locked shortcut cannot count as an alternate way to miss the clue.
        assert!(
            route
                .compare(root, &Viewpoint::Reader)?
                .contains("Always · Secret")
        );
        graph.discoveries.clear();
        graph.save(root)?;
        let stale = root.join("stale.md");
        assert!(export_route_markdown(root, &route, &stale).is_err());
        assert!(!stale.exists());
        Ok(())
    }
}
