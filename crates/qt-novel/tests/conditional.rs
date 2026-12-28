use anyhow::Result;
use qt_novel::{
    Book, Choice, Reader, ReaderPage, ReadingRoute, Scene, StoryStructure, Viewpoint,
    compare_reader_packages, export_reader_package, load_reader_package,
};
use std::{fs, path::Path};

fn ferry(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "The ferry")?;
    book.scenes.clear();
    for id in ["pier", "locker", "hearing", "truth", "fog"] {
        book.scenes.push(Scene {
            id: id.into(),
            title: id.into(),
            ..Default::default()
        });
        fs::write(root.join(format!("manuscript/{id}.md")), id)?;
    }
    book.save(root)?;
    fs::write(
        root.join("story/structure.json"),
        include_str!("fixtures/ferry.json"),
    )?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"notes":[{"kind":"secret","claim":"torn page","state":"approved","sources":[{"scene":"locker"}],"reader_at":["locker"]}]}"#,
    )?;
    Ok(book)
}

fn options(reader: &Reader, route: &ReadingRoute) -> Vec<Choice> {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("missing scene")
    };
    choices
}

fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    let choices = options(reader, route);
    route.follow(choices.iter().find(|c| c.label == label).unwrap());
}

#[test]
fn decisions_survive_resume_and_back_but_not_incompatible_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    take(&reader, &mut route, "Search the locker");
    take(&reader, &mut route, "Share the page");
    assert!(route.author_report(root)?.contains("mara>jo=trust"));
    assert!(
        !route
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("mara>jo")
    );
    take(&reader, &mut route, "Retract the claim");
    assert!(matches!(
        reader.route_page(&route),
        ReaderPage::Scene { blocked: 4, .. }
    ));
    route.save(root, "loop")?;
    let (reader, mut route) = Reader::resume(root, "loop")?;
    assert!(options(&reader, &route).is_empty());
    assert!(!route.author_report(root)?.contains("Current route state"));
    route.back();
    take(&reader, &mut route, "Clear Jo");
    assert!(
        route
            .compare(root, &Viewpoint::Reader)?
            .contains("Always · Secret · torn page")
    );
    route.save(root, "cleared")?;
    for path in [
        &["Search the locker", "Hide the page"][..],
        &["Stay silent"],
    ] {
        let mut other = reader.route().unwrap();
        for label in path {
            take(&reader, &mut other, label);
        }
        assert_eq!(options(&reader, &other).len(), 1);
        take(&reader, &mut other, "Sail away");
        assert!(
            other
                .compare(root, &Viewpoint::Reader)?
                .contains("Sometimes · Secret · torn page")
        );
    }
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph.choices.get_mut("locker").unwrap()[0]
        .rules
        .relationships
        .clear();
    graph.save(root)?;
    assert!(Reader::resume(root, "cleared").is_err());
    Ok(())
}

#[test]
fn diagnostics_distinguish_blocked_states_from_impossible_scenes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = ferry(root)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    let report = graph.diagnostics(&book).join("\n");
    assert!(report.contains("pier → Accuse Jo"), "{report}");
    assert!(report.contains("Choice `Testify alone` from `hearing` is never available"));
    assert_eq!(report.matches("never available").count(), 1);
    assert!(!report.contains("unreachable"));
    graph.choices.get_mut("locker").unwrap()[0]
        .rules
        .grant
        .clear();
    assert!(
        graph
            .diagnostics(&book)
            .join("\n")
            .contains("Scene `truth` is linked but unreachable")
    );
    let choices = graph.choices.get_mut("pier").unwrap();
    for i in 0..17 {
        let mut choice = choices[0].clone();
        choice.to = "pier".into();
        choice.label = format!("pick {i}");
        choice.rules.forbids.insert(format!("key{i}"));
        choice.rules.grant.insert(format!("key{i}"));
        choices.push(choice);
    }
    let partial = graph.diagnostics(&book).join("\n");
    assert!(partial.contains("analysis incomplete"));
    assert!(!partial.contains("never available"));
    Ok(())
}

#[test]
fn portable_rules_are_validated_versioned_and_compared() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = &dir.path().join("book");
    ferry(root)?;
    let old = dir.path().join("old");
    let new = dir.path().join("new");
    export_reader_package(root, "ferry", &old)?;
    let mut package = load_reader_package(&old)?;
    assert_eq!(package.schema, 3);
    package.schema = 2;
    assert!(package.validate().is_err());
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph.choices.get_mut("locker").unwrap()[0]
        .rules
        .relationships
        .insert("mara>jo".into(), "neutral".into());
    graph.save(root)?;
    export_reader_package(root, "ferry", &new)?;
    let changes = compare_reader_packages(&old, &new)?;
    assert!(
        changes.contains("mara>jo=trust") && changes.contains("mara>jo=neutral"),
        "{changes}"
    );
    graph.choices.get_mut("locker").unwrap()[0]
        .rules
        .remove
        .insert("copy".into());
    assert!(graph.save(root).is_err());
    package.schema = 3;
    package.choices.get_mut("pier").unwrap()[1]
        .rules
        .relationships
        .insert("broken".into(), "trust".into());
    assert!(package.validate().is_err());
    Ok(())
}

/// Real browser parity check. The harness runs after the unmodified reader
/// script in an instrumented copy of the export, with a fresh local profile.
#[test]
#[ignore = "requires QT_NOVEL_BROWSER pointing to Chrome or Chromium"]
fn offline_browser_replays_the_same_paths_as_preview() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let path = root.join("ferry.html");
    qt_novel::export_interactive_html(root, "ferry", &path)?;
    let html = fs::read_to_string(&path)?;
    assert!(!html.contains("torn page"));
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let mut script = String::from(
        r#"<script>
    (() => {
      const page = () => document.querySelector("article:not([hidden])");
      const choices = () => Array.from(page().querySelectorAll("button:not([hidden])"));
      function check(scene, labels, ending, locked) {
        if (page().dataset.scene !== scene ||
            JSON.stringify(choices().map(b => b.textContent)) !== JSON.stringify(labels) ||
            Boolean(page().querySelector(".ending")) !== ending ||
            document.getElementById("notice").textContent.startsWith("All choices") !== locked)
          throw Error(scene);
      }
      function take(label) { choices().find(b => b.textContent === label).click(); }
    "#,
    );
    for command in [
        "restart",
        "Search the locker",
        "Share the page",
        "Retract the claim",
        "back",
        "Clear Jo",
        "restart",
        "Accuse Jo",
        "back",
        "Stay silent",
        "Sail away",
        "restart",
        "Search the locker",
        "Hide the page",
        "Sail away",
    ] {
        match command {
            "restart" | "back" => {
                if command == "restart" {
                    route = reader.route().unwrap();
                } else {
                    route.back();
                }
                script.push_str(&format!("document.getElementById('{command}').click();\n"));
            }
            label => {
                take(&reader, &mut route, label);
                script.push_str(&format!("take({});\n", serde_json::to_string(label)?));
            }
        }
        let ReaderPage::Scene {
            id,
            choices,
            ending,
            blocked,
            ..
        } = reader.route_page(&route)
        else {
            panic!("missing scene")
        };
        let labels: Vec<_> = choices.iter().map(|c| &c.label).collect();
        script.push_str(&format!(
            "check('{id}',{},{ending},{});\n",
            serde_json::to_string(&labels)?,
            blocked > 0 && labels.is_empty()
        ));
    }
    script.push_str("document.documentElement.dataset.verified = 'yes';})();</script>");
    let exercise = root.join("exercise.html");
    fs::write(
        &exercise,
        html.replace("</body>", &format!("{script}</body>")),
    )?;
    let output = std::process::Command::new(std::env::var("QT_NOVEL_BROWSER")?)
        .args([
            "--headless=new",
            "--disable-background-networking",
            "--disable-gpu",
            "--no-first-run",
            "--dump-dom",
        ])
        .arg(format!(
            "--user-data-dir={}",
            root.join("profile").display()
        ))
        .arg(exercise)
        .output()?;
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("data-verified=\"yes\""),
        "Offline reader diverged from preview: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
