use super::*;

const SRT: &[u8] = include_bytes!("../../../../../sdk/fixtures/publisher/title-cards.srt");

fn chapters() -> Vec<Chapter> {
    vec![
        Chapter {
            cue: 0,
            title: "Grid".into(),
        },
        Chapter {
            cue: 1,
            title: "Type".into(),
        },
        Chapter {
            cue: 2,
            title: "Colour".into(),
        },
    ]
}

#[test]
fn transcript_revision_and_chapters_bind_the_exact_cut() -> anyhow::Result<()> {
    let transcript = Transcript::parse(SRT, Format::Srt, 36_000)?;
    assert_eq!(transcript.cues().len(), 3);
    assert_eq!(transcript.cues()[1].start_ms, 12_000);
    assert_eq!(transcript.cues()[2].end_ms, 36_000);
    assert!(
        transcript.cues()[0]
            .text
            .contains("Start with a shared left edge.")
    );
    let output = transcript.chapters(&chapters())?;
    for title in ["Grid", "Type", "Colour"] {
        assert!(output.contains(title));
    }
    assert_ne!(
        transcript.revision(),
        Transcript::parse(SRT, Format::Srt, 37_000)?.revision()
    );
    let crlf = format!(
        "\u{feff}{}",
        std::str::from_utf8(SRT)?.replace('\n', "\r\n")
    );
    let normalized = Transcript::parse(crlf.as_bytes(), Format::Srt, 36_000)?;
    assert_eq!(normalized.cues()[1].start_ms, 12_000);
    assert_ne!(transcript.revision(), normalized.revision());
    Ok(())
}

#[test]
fn invalid_cues_and_chapter_boundaries_are_rejected() -> anyhow::Result<()> {
    assert!(Transcript::parse(SRT, Format::Srt, 35_999).is_err());
    assert!(
        Transcript::parse(
            b"1\n00:00:12,000 --> 00:00:01,000\nBad\n",
            Format::Srt,
            36_000
        )
        .is_err()
    );
    assert!(Transcript::parse(b"not a transcript", Format::Srt, 36_000).is_err());
    let transcript = Transcript::parse(SRT, Format::Srt, 36_000)?;
    assert!(transcript.chapters(&chapters()[..2]).is_err());
    let mut bad = chapters();
    bad[0].cue = 1;
    assert!(transcript.chapters(&bad).is_err());
    let mut bad = chapters();
    bad[2].cue = 1;
    assert!(transcript.chapters(&bad).is_err());
    let mut bad = chapters();
    bad[2].cue = 99;
    assert!(transcript.chapters(&bad).is_err());
    let short = b"1\n00:00:00,000 --> 00:00:10,000\nA\n\n2\n00:00:10,000 --> 00:00:20,000\nB\n\n3\n00:00:20,000 --> 00:00:29,999\nC\n";
    assert!(
        Transcript::parse(short, Format::Srt, 29_999)?
            .chapters(&chapters())
            .is_err()
    );
    let mut injected = chapters();
    injected[1].title = "Type\n00:00 Fake".into();
    assert!(transcript.chapters(&injected).is_err());
    injected[1].title = "<script>alert(1)</script>".into();
    assert!(transcript.chapters(&injected).is_err());
    Ok(())
}

#[test]
fn vtt_captions_can_overlap_but_cannot_start_out_of_order() -> anyhow::Result<()> {
    let vtt = b"WEBVTT\n\nintro\n00:00:00.000 --> 00:00:12.500\nPlain words.\n\nnext\n00:00:12.500 --> 00:00:24.500\nMore words.\n\n00:00:24.500 --> 00:00:36.000\nFinal words.\n";
    let transcript = Transcript::parse(vtt, Format::Vtt, 36_000)?;
    assert_eq!(transcript.cues()[0].text, "Plain words.");
    assert_eq!(transcript.cues()[1].start_ms, 12_500);
    let output = transcript.chapters(&chapters())?;
    assert!(!output.contains("12.500"));
    let overlap = std::str::from_utf8(vtt)?.replace("00:00:12.500 -->", "00:00:11.500 -->");
    let parsed = Transcript::parse(overlap.as_bytes(), Format::Vtt, 36_000)?;
    assert_eq!(parsed.cues()[1].start_ms, 11500);
    let reversed = overlap.replace("00:00:24.500 -->", "00:00:10.500 -->");
    assert!(Transcript::parse(reversed.as_bytes(), Format::Vtt, 36000).is_err());
    for bad in [
        "12:60.500",
        "18446744073709551615:00:00.000",
        "00:11.5",
        "00:11,500",
    ] {
        let invalid = overlap.replace("00:00:11.500", bad);
        assert!(Transcript::parse(invalid.as_bytes(), Format::Vtt, 36000).is_err());
    }
    Ok(())
}

#[test]
fn release_review_is_bound_to_project_cut_and_metadata() -> anyhow::Result<()> {
    use crate::workbench::{Manager, digest, pack};
    use qt_core::AgentHome;
    use std::{collections::BTreeSet, fs, path::Path};

    let tmp = tempfile::tempdir()?;
    let home = AgentHome::new(tmp.path().join("home"));
    let manager = Manager::new(&home);
    let other = Manager::new(&home);
    let project = tmp.path().join("project");
    let second = tmp.path().join("second");
    fs::create_dir(&project)?;
    fs::create_dir(&second)?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/publisher");
    let bytes = pack::pack(&source)?;
    let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&hash, true)?;
    let denied = manager.activate(&second, &hash, BTreeSet::new());
    assert!(denied.is_err() || denied.unwrap().publisher_binding().is_none());
    let wb = manager.activate(&project, &hash, BTreeSet::from(["publisher.ui".into()]))?;
    let binding = wb.publisher_binding().unwrap().clone();
    assert_eq!(binding.load(&other, &project)?.version(), 0);
    assert!(binding.load(&other, &second).is_err());

    let mut defaults = Template::new("channel_1".into(), "Field Notes".into());
    defaults.language = "en-GB".into();
    defaults.description = "A recurring description.".into();
    defaults.credits = "QT contributors".into();
    defaults.tone = "Plain and useful".into();
    defaults.example = "Keep the opening concrete".into();
    defaults.checks = "Verify the final frame".into();
    assert!(
        binding
            .save_template(&manager, &second, defaults.clone())
            .is_err()
    );
    let template = binding
        .save_template(&manager, &project, defaults.clone())?
        .remove(0);
    defaults.series = "field notes".into();
    assert!(binding.save_template(&other, &project, defaults).is_err());
    let mut wrong = binding.load(&manager, &project)?;
    wrong.metadata.channel = "other".into();
    assert!(
        binding
            .apply_template(&manager, &project, wrong, &template)
            .is_err()
    );
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        other.enable(&hash, false)?;
        assert!(binding.load(&manager, &project).is_err());
        return Ok(());
    };
    let fixture = Path::new(&fixture);
    for file in ["title-cards.mp4", "thumbnail.png", "title-cards.srt"] {
        fs::copy(fixture.join(file), project.join(file))?;
    }
    let sources = Sources {
        video: "title-cards.mp4".into(),
        transcript: "title-cards.srt".into(),
        thumbnail: "thumbnail.png".into(),
    };
    let prepared = binding.prepare(&manager, &project, &sources)?;
    let mut draft = binding.load(&manager, &project)?;
    draft.metadata = Metadata {
        copy: prepared.suggest(),
        channel: "channel_1".into(),
        language: "en".into(),
        caption_language: "en".into(),
        captions: true,
        made_for_kids: Some(false),
        altered: Some(false),
        credits: String::new(),
    };
    let approval = prepared.revision(&draft.metadata)?;
    let saved = binding.save(
        &manager,
        &project,
        &prepared,
        draft.clone(),
        Some(&approval),
    )?;
    let restored = binding.load(&other, &project)?;
    assert_eq!(restored.version(), saved.version());
    assert_eq!(restored.reviewed(), Some(approval.as_str()));
    assert!(
        binding
            .save(&other, &project, &prepared, draft, None)
            .is_err()
    );
    let mut filled = binding.apply_template(&manager, &project, restored.clone(), &template)?;
    assert!(filled.reviewed().is_none());
    assert_eq!(filled.metadata.credits, template.credits);
    filled.metadata.credits.clear();
    assert_eq!(filled.metadata, restored.metadata);
    assert_eq!(
        binding.load(&other, &project)?.reviewed(),
        Some(approval.as_str())
    );

    let next = binding
        .add_episode(&manager, &project, "New episode")?
        .binding;
    let cut = next.prepare(&manager, &project, &sources)?;
    let mut fresh = next.load(&manager, &project)?;
    fresh.metadata.credits = "Author credits".into();
    let applied = next.apply_template(&manager, &project, fresh.clone(), &template)?;
    assert_eq!(applied.metadata.copy.description, template.description);
    assert_eq!(applied.metadata.channel, template.channel);
    assert_eq!(applied.metadata.language, template.language);
    assert_eq!(applied.metadata.credits, "Author credits");
    assert!(applied.metadata.made_for_kids.is_none() && !applied.metadata.captions);
    let public = cut.description(&applied.metadata)?;
    for private in [&template.tone, &template.example, &template.checks] {
        assert!(!public.contains(private));
    }
    next.save(&manager, &project, &cut, applied, None)?;
    assert!(
        next.apply_template(&manager, &project, fresh, &template)
            .is_err()
    );
    let mut revised = template.clone();
    revised.checks = "New check".into();
    assert_eq!(
        binding.save_template(&other, &project, revised)?[0].version(),
        2
    );
    assert!(
        binding
            .save_template(&manager, &project, template.clone())
            .is_err()
    );
    let reopened = next.load(&Manager::new(&home), &project)?;
    assert_eq!(reopened.template(), Some(&template));
    assert!(reopened.reviewed().is_none());
    assert!(
        next.apply_template(&manager, &project, reopened, &template)
            .is_err()
    );
    let mut changed = restored;
    changed.metadata.copy.title = "New title".into();
    assert!(
        binding
            .save(
                &other,
                &project,
                &prepared,
                changed.clone(),
                Some(&approval)
            )
            .is_err()
    );
    let renewed = prepared.revision(&changed.metadata)?;
    let changed = binding.save(&other, &project, &prepared, changed, Some(&renewed))?;
    assert_eq!(changed.reviewed(), Some(renewed.as_str()));

    let video = project.join(&sources.video);
    let mut bytes = fs::read(&video)?;
    bytes.push(0);
    fs::write(&video, &bytes)?;
    assert!(
        binding
            .save(&manager, &project, &prepared, changed, Some(&renewed))
            .is_err()
    );
    bytes.pop();
    fs::write(&video, bytes)?;
    let transcript = project.join(&sources.transcript);
    let text = fs::read_to_string(&transcript)?.replace("00:00:36,000", "00:01:36,000");
    fs::write(&transcript, text)?;
    assert!(binding.prepare(&manager, &project, &sources).is_err());
    other.enable(&hash, false)?;
    assert!(
        binding
            .save_template(
                &manager,
                &project,
                Template::new("test".into(), String::new())
            )
            .is_err()
    );
    assert!(binding.load(&manager, &project).is_err());
    Ok(())
}
