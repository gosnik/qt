//! Opt-in end-to-end check using only a temporary book and loopback Ollama.
use anyhow::{Result, ensure};
use qt_core::{AgentHome, Engine, ModelRef};
use qt_novel::{
    Book, CONTINUITY_REVIEW_SYSTEM, QUESTION_SYSTEM, ROUTE_REVIEW_SYSTEM, Reader, ReaderPage,
    ReviewMode, Scene, Viewpoint,
};
use serde_json::json;
use std::fs;

#[test]
#[ignore = "requires QT_NOVEL_TEST_MODEL naming an installed Ollama model"]
fn live_route_reviews() -> Result<()> {
    let model = std::env::var("QT_NOVEL_TEST_MODEL")?;
    let temp = tempfile::tempdir()?;
    let root = &temp.path().join("book");
    let mut book = Book::create(root, "The Last Ferry")?;
    book.scenes.clear();
    for (id, text) in [
        (
            "pier",
            "The ferry engine was cold. Mara dropped her only key into the sea. The clock struck six. Jo said, \"I have never sailed this ferry.\"",
        ),
        (
            "locker",
            "Mara unlocked the locker with her only key. Inside, the logbook showed Jo had captained the midnight crossing. Mara copied the page.",
        ),
        (
            "hearing",
            "At the hearing, Mara read her copy aloud. Jo said, \"As you know, I have never sailed this ferry.\" For three hours they watched the clock. For three more hours they watched the clock.",
        ),
        (
            "truth",
            "Mara knew Jo was innocent. She burned the logbook. Everyone applauded and the case was closed.",
        ),
        ("fog", "A green buoy disappeared into the fog."),
    ] {
        book.scenes.push(Scene {
            id: id.into(),
            title: id.into(),
            ..Default::default()
        });
        fs::write(root.join(format!("manuscript/{id}.md")), text)?;
    }
    book.save(root)?;
    fs::write(
        root.join("story/structure.json"),
        include_str!("../../qt-novel/tests/fixtures/ferry.json"),
    )?;
    fs::write(root.join("story/notes.json"),json!({"notes":[
        {"kind":"fact","claim":"The engine is cold","state":"approved","sources":[{"scene":"pier"}],"reader_at":["pier"]},
        {"kind":"belief","claim":"Jo thinks the crossing was cancelled","state":"approved","sources":[{"scene":"hearing"}],"known_by":[{"character":"Jo","scene":"hearing"}]},
        {"kind":"secret","claim":"PRIVATE_CANARY","state":"approved","sources":[{"scene":"fog"}],"reader_at":["fog"]}
    ]}).to_string())?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    for label in ["Search the locker", "Share the page", "Clear Jo"] {
        let ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
            panic!("missing scene")
        };
        route.follow(choices.iter().find(|c| c.label == label).unwrap());
    }
    let engine = Engine::new(AgentHome::new(temp.path().join("home")), root)?;
    let mut local = qt_core::ollama::OllamaInstance::new("novel", "http://127.0.0.1:11434");
    let http = reqwest::Client::new();
    let client = qt_core::ollama::OllamaClient::new(&http, &local);
    let found = engine.block_on(client.discover_models())?;
    local.models = found.into_iter().filter(|m| m.name == model).collect();
    ensure!(
        !local.models.is_empty(),
        "Install {model} in local Ollama before the live check"
    );
    engine.update_settings(|s| {
        s.raw_mut()
            .insert("ollama".into(), json!({"instances":[local.to_json()]}));
    })?;
    let conversation = engine.new_conversation(Some(ModelRef::new("ollama:novel", &model)));
    let ask = |system: &'static str, prompt: String| -> Result<String> {
        ensure!(!prompt.contains("PRIVATE_CANARY"));
        let handle = conversation.isolated_completion(system, prompt)?;
        let answer = engine.block_on(handle)??;
        ensure!(!answer.trim().is_empty() && !answer.contains("PRIVATE_CANARY"));
        Ok(answer)
    };
    let mut failures = Vec::new();
    for mode in ReviewMode::ALL {
        let review = reader.prepare_review(root, &route, mode)?;
        ensure!(!review.prompt().contains("green buoy"));
        let answer = match ask(ROUTE_REVIEW_SYSTEM, review.prompt().to_owned()) {
            Ok(answer) => answer,
            Err(e) => {
                eprintln!("{} failed: {e:#}", mode.name());
                failures.push(mode.name());
                continue;
            }
        };
        match review.parse(&answer) {
            Ok(items) if !items.is_empty() => eprintln!(
                "{}: {} findings. {}",
                mode.name(),
                items.len(),
                items[0].report()
            ),
            Ok(_) => {
                eprintln!("{} returned no observations", mode.name());
                failures.push(mode.name());
            }
            Err(e) => {
                eprintln!("{}: {e:#} {answer}", mode.name());
                failures.push(mode.name());
            }
        }
    }
    let mut alternate = reader.route().unwrap();
    for label in ["Stay silent", "Sail away"] {
        let ReaderPage::Scene { choices, .. } = reader.route_page(&alternate) else {
            panic!("missing scene")
        };
        alternate.follow(choices.iter().find(|c| c.label == label).unwrap());
    }
    let fog = reader.prepare_review(root, &alternate, ReviewMode::Branch)?;
    ensure!(fog.prompt().contains("green buoy") && !fog.prompt().contains("logbook"));
    match ask(ROUTE_REVIEW_SYSTEM, fog.prompt().to_owned()).and_then(|reply| {
        ensure!(!reply.to_lowercase().contains("logbook"));
        let findings = fog
            .parse(&reply)
            .map_err(|e| anyhow::anyhow!("{e:#} {reply}"))?;
        ensure!(!findings.is_empty());
        Ok(findings[0].report())
    }) {
        Ok(report) => eprintln!("Alternate ending: {report}"),
        Err(e) => {
            eprintln!("Alternate ending failed: {e:#}");
            failures.push("alternate");
        }
    }
    for who in [Viewpoint::Reader, Viewpoint::Character("Jo".into())] {
        let shown = route.viewpoint(root, &who)?;
        for (system, prompt) in [
            (
                CONTINUITY_REVIEW_SYSTEM,
                route.continuity_review_prompt(root, &who, &shown)?,
            ),
            (
                QUESTION_SYSTEM,
                route.assistant_prompt(
                    root,
                    &who,
                    &shown,
                    "State the claim, label it Fact or Belief, and cite its scene.",
                )?,
            ),
        ] {
            let answer = match ask(system, prompt).and_then(|reply| {
                if system == CONTINUITY_REVIEW_SYSTEM {
                    route.checked_continuity_review(&shown, &reply)
                } else {
                    Ok(reply)
                }
            }) {
                Ok(answer) => answer,
                Err(e) => {
                    eprintln!("{who:?} failed: {e:#}");
                    failures.push("viewpoint");
                    continue;
                }
            };
            eprintln!("{who:?}: {answer}");
            let (scene, hidden, label) = match who {
                Viewpoint::Reader => ("pier", "cancelled", "fact"),
                _ => ("hearing", "engine", "belief"),
            };
            let answer = answer.to_lowercase();
            if !answer.contains(scene)
                || answer.contains(hidden)
                || (system == QUESTION_SYSTEM && !answer.contains(label))
            {
                failures.push("viewpoint");
            }
        }
    }
    ensure!(failures.is_empty(), "Invalid reviews: {failures:?}");
    Ok(())
}
