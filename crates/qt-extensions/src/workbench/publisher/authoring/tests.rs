use super::super::Sources;
use super::*;
use crate::workbench::{Manager, digest, pack};
use qt_core::AgentHome;
use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn editorial_cut_review_tracks_reordered_beats_and_source_changes() -> anyhow::Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let mut script = Script::from_cut(&prepared);
    assert!(script.beats.len() >= 3);
    script.beats.swap(0, 1);
    script.brief = "Three tips and a comparison".into();
    let first_id = script.beats[0].id.clone();
    let second_id = script.beats[1].id.clone();
    script.beats[2].line = "Repeat two accents.".into();
    script.beats[0].shots[0].status = Status::Captured;
    script.beats[1].shots[0].status = Status::Pickup;
    script.beats[1].shots[0].required = true;
    let initial = binding.authoring(&manager, &root)?;
    let mut mistimed = script.clone();
    let brief = root.join("brief.md");
    fs::write(&brief, "Three tips")?;
    mistimed.beats[0].source = "brief.md".into();
    mistimed.beats[0].cue = 0;
    mistimed.beats[1].cue = 1;
    let before = binding.save_script(&manager, &root, &mistimed, initial.version)?;
    let alignment = binding.align_script(&manager, &root, &prepared, before.version)?;
    assert_eq!(
        alignment.rows(),
        &[
            CueMatch::Found(1, 1, MatchKind::Exact),
            CueMatch::Found(0, 0, MatchKind::Exact),
            CueMatch::Found(2, 2, MatchKind::Title),
        ]
    );
    let apply = |indices: &[usize]| {
        binding.apply_alignment(
            &restarted,
            &root,
            &prepared,
            &alignment,
            &indices.iter().copied().collect(),
        )
    };
    assert!(apply(&[0]).is_err());
    assert!(apply(&[]).is_err());
    assert!(apply(&[999]).is_err());
    let both = &[0, 1];
    let mut corrected = script.clone();
    corrected.beats[0].source = "brief.md".into();
    assert_eq!(apply(both)?, corrected);
    fs::write(&brief, "Different brief")?;
    assert!(apply(both).is_err());
    fs::write(&brief, "Three tips")?;
    let video = root.join("title-cards.mp4");
    let bytes = fs::read(&video)?;
    let mut edited = bytes.clone();
    edited.push(0);
    fs::write(&video, edited)?;
    assert!(apply(both).is_err());
    fs::write(&video, bytes)?;
    assert_eq!(binding.authoring(&manager, &root)?.script, mistimed);
    let srt = root.join("title-cards.srt");
    let original = fs::read_to_string(&srt)?;
    fs::write(&srt, original.replace("single", "second"))?;
    assert!(apply(both).is_err());
    fs::write(&srt, original)?;
    restarted.enable(&hash, false)?;
    assert!(apply(both).is_err());
    restarted.enable(&hash, true)?;
    let saved = binding.save_script(&manager, &root, &script, before.version)?;
    assert!(apply(both).is_err());
    assert!(
        binding
            .save_script(&restarted, &root, &script, initial.version)
            .is_err()
    );
    let restored = binding.authoring(&restarted, &root)?;
    assert_eq!(restored.script.beats[0].id, first_id);
    assert_eq!(restored.script.beats[1].id, second_id);
    let decision = Decision {
        intentional_order: true,
        visual: "Reviewed visual accents".into(),
        wording: "Reviewed wording".into(),
        timing: false,
    };
    assert!(
        binding
            .approve_cut(&manager, &root, &prepared, &decision, saved.version)
            .is_err()
    );
    let decision = Decision {
        timing: true,
        ..decision
    };
    let approved = binding.approve_cut(&manager, &root, &prepared, &decision, saved.version)?;
    let chapters = binding.handoff(&restarted, &root, &prepared, approved.version)?;
    assert_eq!(chapters[0].cue, 0);
    assert_eq!(chapters[0].title, "Grid");
    assert_eq!(chapters[1].cue, 1);
    assert_eq!(chapters[1].title, "Type");
    let release_before = binding.load(&manager, &root)?;
    let filename = binding.export_sheet(&manager, &root, &prepared, approved.version)?;
    let sheet_path = root.join(&filename);
    assert!(sheet_path.starts_with(&root));
    let sheet_bytes = fs::read(&sheet_path)?;
    let sheet: serde_json::Value = serde_json::from_slice(&sheet_bytes)?;
    assert_eq!(sheet["script_revision"], script.revision()?);
    let shots = sheet["shots"].as_array().unwrap();
    assert_eq!(shots[0]["beat_id"], first_id);
    assert_eq!(shots[1]["beat_id"], second_id);
    for shot in shots.iter().chain(sheet["pickups"].as_array().unwrap()) {
        for key in [
            "beat_id",
            "shot_id",
            "planned_start_ms",
            "planned_end_ms",
            "source",
            "status",
            "role",
        ] {
            assert!(shot.get(key).is_some(), "missing {key}: {shot}");
        }
    }
    assert_eq!(sheet["pickups"], serde_json::json!([shots[1]]));
    assert_eq!(shots[1]["shot_id"], script.beats[1].shots[0].id);
    assert_eq!(shots[1]["required"], true);
    assert!(shots[0].get("required").is_none());
    assert_eq!(shots[0]["planned_start_ms"], 0);
    assert_eq!(shots[1]["planned_start_ms"], 12000);
    let markers = sheet["markers"].as_array().unwrap();
    assert_eq!(markers[0]["beat_id"], second_id);
    assert_eq!(markers[0]["start_ms"], 0);
    assert_eq!(markers[0]["title"], "Grid");
    assert_eq!(markers[1]["beat_id"], first_id);
    assert_eq!(markers[1]["title"], "Type");
    assert_eq!(markers[1]["start_ms"], 12000);
    assert_eq!(markers[2]["end_ms"], 36000);
    assert!(
        binding
            .export_sheet(&restarted, &root, &prepared, approved.version)
            .is_err()
    );
    assert_eq!(fs::read(&sheet_path)?, sheet_bytes);
    let feedback_path = root.join("feedback.json");
    let feedback = serde_json::json!({
        "schema": "qt.blender-feedback.v1",
        "sheet_sha256": digest(&sheet_bytes),
        "fps": 24,
        "markers": [
            {"beat_id": second_id, "frame": 1},
            {"beat_id": first_id, "frame": 289},
            {"beat_id": script.beats[2].id, "frame": 577}
        ],
        "notes": [{"frame": 313, "author": "Lee", "text": "Revise"}]
    });
    fs::write(&feedback_path, serde_json::to_vec(&feedback)?)?;
    let notes = binding.preview_blender(
        &manager,
        &root,
        &prepared,
        approved.version,
        "feedback.json",
    )?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].beat_id, first_id);
    assert_eq!(notes[0].at_ms, 13_000);
    assert_eq!(notes[0].author, "Lee");
    assert_eq!(notes[0].text, "Revise");
    for mutation in 0..3 {
        let mut invalid = feedback.clone();
        match mutation {
            0 => invalid["markers"][1]["frame"] = serde_json::json!(290),
            1 => invalid["sheet_sha256"] = serde_json::json!("stale"),
            _ => invalid["notes"][0]["frame"] = serde_json::json!(9999),
        }
        fs::write(&feedback_path, serde_json::to_vec(&invalid)?)?;
        assert!(
            binding
                .preview_blender(
                    &manager,
                    &root,
                    &prepared,
                    approved.version,
                    "feedback.json"
                )
                .is_err()
        );
    }
    fs::write(&feedback_path, serde_json::to_vec(&feedback)?)?;
    for path in ["../feedback.json", "/feedback.json", ".feedback.json"] {
        assert!(
            binding
                .preview_blender(&manager, &root, &prepared, approved.version, path)
                .is_err()
        );
    }
    fs::remove_file(&feedback_path)?;
    fs::remove_file(&sheet_path)?;
    let files = || -> anyhow::Result<Vec<_>> {
        let mut names = fs::read_dir(&root)?
            .map(|e| e.map(|v| v.file_name()))
            .collect::<Result<Vec<_>, _>>()?;
        names.sort();
        Ok(names)
    };
    let original_files = files()?;
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .export_sheet(&manager, &root, &prepared, approved.version)
            .is_err()
    );
    assert_eq!(files()?, original_files);
    restarted.enable(&hash, true)?;
    let release_after = binding.load(&manager, &root)?;
    assert_eq!(release_before.version(), release_after.version());
    assert_eq!(release_before.reviewed(), release_after.reviewed());
    let transcript = root.join("title-cards.srt");
    let original = fs::read(&transcript)?;
    fs::write(
        &transcript,
        String::from_utf8(original.clone())?.replace("Grid", "Grid changed"),
    )?;
    assert!(
        binding
            .handoff(&manager, &root, &prepared, approved.version)
            .is_err()
    );
    assert!(
        binding
            .export_sheet(&manager, &root, &prepared, approved.version)
            .is_err()
    );
    assert_eq!(files()?, original_files);
    fs::write(&transcript, original)?;
    let video = root.join("title-cards.mp4");
    let original = fs::read(&video)?;
    let mut modified = original.clone();
    modified.push(0);
    fs::write(&video, modified)?;
    assert!(
        binding
            .handoff(&manager, &root, &prepared, approved.version)
            .is_err()
    );
    assert!(
        binding
            .export_sheet(&manager, &root, &prepared, approved.version)
            .is_err()
    );
    assert_eq!(files()?, original_files);
    fs::write(&video, original)?;
    // Changing only the requirement is an editorial change, not a capture.
    script.beats[1].shots[0].required = false;
    assert_eq!(script.beats[1].shots[0].status, Status::Pickup);
    let edited = binding.save_script(&manager, &root, &script, approved.version)?;
    assert!(
        binding
            .handoff(&manager, &root, &prepared, edited.version)
            .is_err()
    );
    assert!(
        binding
            .export_sheet(&manager, &root, &prepared, edited.version)
            .is_err()
    );
    assert_eq!(files()?, original_files);
    let approved_again =
        binding.approve_cut(&manager, &root, &prepared, &decision, edited.version)?;
    let note = Note {
        beat_id: second_id.clone(),
        at_ms: 0,
        author: "Editor".into(),
        text: "PRIVATE review: simplify the grid".into(),
    };
    let invalid = Note {
        at_ms: 12_000,
        ..note.clone()
    };
    assert!(
        binding
            .add_note(&manager, &root, &prepared, approved_again.version, &invalid)
            .is_err()
    );
    let mut competing_save = binding.authoring(&restarted, &root)?;
    competing_save.version += 1;
    let noted = binding.add_note(&manager, &root, &prepared, approved_again.version, &note)?;
    assert!(
        binding
            .add_note(&manager, &root, &prepared, approved_again.version, &note)
            .is_err()
    );
    // A script save prepared before the note arrived must not erase it,
    // even though the cut review version has not changed.
    assert!(
        binding
            .commit_plan(&restarted, &root, competing_save, approved_again.version)
            .is_err()
    );
    let restored = binding.authoring(&restarted, &root)?;
    assert_eq!(restored.history.last().unwrap().notes.len(), 1);
    let revision = Revision {
        accepted: vec![0],
        wording: "Shorten the grid wording".into(),
        visual: "Remove the extra accent".into(),
    };
    let unchanged = Revision {
        accepted: vec![0],
        wording: decision.wording.clone(),
        visual: decision.visual.clone(),
    };
    assert!(
        binding
            .revise_cut(&manager, &root, &prepared, noted.version, &unchanged)
            .is_err()
    );
    let invalid_revision = Revision {
        accepted: vec![99],
        ..revision.clone()
    };
    assert!(
        binding
            .revise_cut(&manager, &root, &prepared, noted.version, &invalid_revision)
            .is_err()
    );
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .revise_cut(&manager, &root, &prepared, noted.version, &revision)
            .is_err()
    );
    restarted.enable(&hash, true)?;
    let revised = binding.revise_cut(&manager, &root, &prepared, noted.version, &revision)?;
    assert!(
        binding
            .revise_cut(&manager, &root, &prepared, noted.version, &revision)
            .is_err()
    );
    let restored = binding.authoring(&restarted, &root)?;
    assert_eq!(
        restored
            .history
            .last()
            .unwrap()
            .revision
            .as_ref()
            .unwrap()
            .accepted,
        [0]
    );
    assert!(
        restored
            .history
            .iter()
            .any(|r| r.notes.iter().any(|n| n.text.contains("PRIVATE review")))
    );
    let final_cut = revised;
    let current = final_cut.current(&prepared).unwrap();
    assert_eq!(current.decision.wording, revision.wording);
    assert_eq!(current.decision.visual, revision.visual);
    assert_eq!(current.chapters, chapters);
    assert_eq!(
        binding.load(&manager, &root)?.version(),
        release_before.version()
    );
    let sheet = binding.export_sheet(&manager, &root, &prepared, final_cut.version)?;
    let exported = fs::read_to_string(root.join(sheet))?;
    assert!(!exported.contains("PRIVATE review"));
    exercise_clips(
        &binding,
        &manager,
        &restarted,
        &root,
        &prepared,
        (final_cut.version, &first_id),
        &hash,
    )?;
    exercise_tracks(
        &binding,
        &manager,
        &restarted,
        &root,
        &prepared,
        (final_cut.version, &first_id),
        &hash,
    )?;
    use super::series::{Action, Draft as IdeaDraft, Kind};
    let library = binding.series(&manager, &root)?;
    let idea = IdeaDraft {
        review: final_cut.version,
        beat_id: first_id.clone(),
        kind: Kind::Callback,
        text: "Bring back Type".into(),
    };
    let proposed = binding.save_idea(&manager, &root, &prepared, &idea, library.version)?;
    assert!(
        binding
            .save_idea(&restarted, &root, &prepared, &idea, library.version)
            .is_err()
    );
    let id = proposed.entries.last().unwrap().id.clone();
    assert!(
        binding
            .reuse_idea(&manager, &root, &id, proposed.version)
            .is_err()
    );
    let approved_idea =
        binding.decide_idea(&manager, &root, &id, Action::Approve, proposed.version)?;
    let restored_library = binding.series(&restarted, &root)?;
    assert_eq!(restored_library.version, approved_idea.version);
    let callback = binding.reuse_idea(&restarted, &root, &id, restored_library.version)?;
    assert_eq!(
        callback,
        format!(
            "Bring back Type [title-cards.mp4 · 12000–24000 ms · review v{}]",
            final_cut.version
        )
    );
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .reuse_idea(&manager, &root, &id, restored_library.version)
            .is_err()
    );
    assert!(
        binding
            .decide_idea(
                &manager,
                &root,
                &id,
                Action::Close,
                restored_library.version
            )
            .is_err()
    );
    assert!(
        binding
            .add_note(&manager, &root, &prepared, final_cut.version, &note)
            .is_err()
    );
    restarted.enable(&hash, true)?;
    for name in ["title-cards.srt", "title-cards.mp4"] {
        let path = root.join(name);
        let original = fs::read(&path)?;
        let mut changed = original.clone();
        changed.push(b' ');
        fs::write(&path, changed)?;
        assert!(
            binding
                .reuse_idea(&manager, &root, &id, restored_library.version)
                .is_err()
        );
        fs::write(path, original)?;
    }
    let mut next_script = script.clone();
    next_script.brief.push_str(" next episode");
    binding.save_script(&manager, &root, &next_script, final_cut.version)?;
    assert_eq!(
        binding.reuse_idea(&restarted, &root, &id, restored_library.version)?,
        callback
    );
    assert!(
        binding
            .decide_idea(&manager, &root, &id, Action::Close, library.version)
            .is_err()
    );
    let closed = binding.decide_idea(
        &manager,
        &root,
        &id,
        Action::Close,
        restored_library.version,
    )?;
    assert!(
        binding
            .reuse_idea(&manager, &root, &id, closed.version)
            .is_err()
    );
    assert_eq!(
        binding.load(&manager, &root)?.version(),
        release_before.version()
    );
    Ok(())
}

fn exercise_tracks(
    binding: &Binding,
    manager: &Manager,
    restarted: &Manager,
    root: &Path,
    prepared: &Prepared,
    (review, beat_id): (u64, &str),
    hash: &str,
) -> anyhow::Result<()> {
    use super::series::{Action, Draft, Kind};
    let release_file = binding.file(manager)?;
    let authoring_file = release_file.with_extension("authoring.json");
    let transcript_file = root.join("title-cards.srt");
    let release_bytes = fs::read(&release_file).ok();
    let authoring_bytes = fs::read(&authoring_file)?;
    let transcript_bytes = fs::read(&transcript_file)?;
    let mut library = binding.series(manager, root)?;
    let mut ids = Vec::new();
    for kind in [Kind::Caption, Kind::Localization] {
        library = binding.save_idea(
            manager,
            root,
            prepared,
            &Draft {
                review,
                beat_id: beat_id.into(),
                kind,
                text: "Prepare a track".into(),
            },
            library.version,
        )?;
        let id = library.entries.last().unwrap().id.clone();
        library = binding.decide_idea(manager, root, &id, Action::Approve, library.version)?;
        ids.push(id);
    }
    let mut caption = binding.open_track(manager, root, &ids[0])?;
    let localization = binding.open_track(restarted, root, &ids[1])?;
    assert!(caption.approved.is_none() && localization.approved.is_none());
    caption.language = "en".into();
    caption.text = caption.text.replace("Grid", "Grid layout");
    let saved = binding.save_track(manager, root, &caption, false)?;
    assert!(binding.save_track(restarted, root, &caption, true).is_err());
    let mut timing = saved.clone();
    timing.text = timing.text.replace("00:00:12,000", "00:00:11,000");
    assert!(binding.save_track(manager, root, &timing, true).is_err());
    let approved = binding.save_track(restarted, root, &saved, true)?;
    assert!(approved.approved.is_some());
    assert!(
        binding
            .open_track(manager, root, &ids[1])?
            .approved
            .is_none()
    );
    let restored = binding.open_track(manager, root, &ids[0])?;
    assert_eq!(restored.version, approved.version);
    restarted.enable(hash, false)?;
    assert!(binding.export_track(manager, root, &restored).is_err());
    assert!(binding.save_track(manager, root, &restored, false).is_err());
    restarted.enable(hash, true)?;
    let filename = binding.export_track(manager, root, &restored)?;
    let bytes = fs::read(root.join(&filename))?;
    exercise_derivative(binding, manager, restarted, root, &ids[0], &filename, true)?;
    assert!(binding.export_track(restarted, root, &restored).is_err());
    assert_eq!(fs::read(root.join(&filename))?, bytes);
    assert_eq!(bytes, restored.text.as_bytes());
    let english_derivative = binding
        .project_file(manager)?
        .with_extension(format!("release-{}.json", digest(ids[0].as_bytes())));
    let english_review_bytes = fs::read(&english_derivative)?;
    let english_track = binding.open_track(restarted, root, &ids[0])?;
    assert!(english_track.approved.is_some());
    let english_track_bytes = serde_json::to_vec(&english_track)?;
    let mut localized = localization;
    localized.language = "fr".into();
    localized.text = localized.text.replace("Grid", "Grille");
    let localized = binding.save_track(manager, root, &localized, false)?;
    let localized = binding.save_track(manager, root, &localized, true)?;
    assert!(localized.approved.is_some());
    let french = binding.export_track(restarted, root, &localized)?;
    assert!(french.starts_with("captions-fr-"));
    let french_bytes = fs::read(root.join(&french))?;
    assert_eq!(french_bytes, localized.text.as_bytes());
    let exported = crate::workbench::publisher::Transcript::parse(
        &french_bytes,
        crate::workbench::publisher::Format::Srt,
        prepared.duration_ms(),
    )?;
    assert!(
        exported
            .cues()
            .iter()
            .map(|c| (c.start_ms, c.end_ms))
            .eq(prepared
                .transcript()
                .cues()
                .iter()
                .map(|c| (c.start_ms, c.end_ms)))
    );
    exercise_derivative(binding, manager, restarted, root, &ids[1], &french, true)?;
    assert_eq!(fs::read(root.join(&french))?, french_bytes);
    assert_eq!(fs::read(&english_derivative)?, english_review_bytes);
    assert_eq!(
        serde_json::to_vec(&binding.open_track(restarted, root, &ids[0])?)?,
        english_track_bytes
    );
    let mut changed_track = localized.clone();
    changed_track.language = "fr-CA".into();
    assert!(binding.export_track(manager, root, &changed_track).is_err());
    assert!(
        binding
            .save_track(manager, root, &changed_track, true)
            .is_err()
    );
    let edited = binding.save_track(manager, root, &changed_track, false)?;
    assert!(edited.approved.is_none());
    assert!(binding.export_track(manager, root, &localized).is_err());
    assert!(binding.open_derivative(restarted, root, &ids[1]).is_err());
    assert_eq!(fs::read(&english_derivative)?, english_review_bytes);
    assert_eq!(fs::read(&release_file).ok(), release_bytes);
    assert_eq!(fs::read(&authoring_file)?, authoring_bytes);
    assert_eq!(fs::read(&transcript_file)?, transcript_bytes);
    fs::remove_file(root.join(&filename))?;
    fs::remove_file(root.join(&french))?;
    assert_eq!(
        binding.open_track(manager, root, &ids[0])?.version,
        approved.version
    );
    let transcript = root.join("title-cards.srt");
    let original = fs::read(&transcript)?;
    let mut changed = original.clone();
    changed.push(b' ');
    fs::write(&transcript, changed)?;
    assert!(binding.export_track(manager, root, &restored).is_err());
    fs::write(transcript, original)?;
    let library = binding.series(manager, root)?;
    binding.decide_idea(manager, root, &ids[0], Action::Close, library.version)?;
    assert!(binding.export_track(manager, root, &restored).is_err());
    Ok(())
}

fn exercise_clips(
    binding: &Binding,
    manager: &Manager,
    restarted: &Manager,
    root: &Path,
    prepared: &Prepared,
    (review, beat_id): (u64, &str),
    hash: &str,
) -> anyhow::Result<()> {
    use super::series::{Action, Draft, Kind};
    let mut library = binding.series(manager, root)?;
    let mut ids = Vec::new();
    for kind in [Kind::Short, Kind::Opening] {
        library = binding.save_idea(
            manager,
            root,
            prepared,
            &Draft {
                review,
                beat_id: beat_id.into(),
                kind,
                text: "Cut the Type segment".into(),
            },
            library.version,
        )?;
        let id = library.entries.last().unwrap().id.clone();
        library = binding.decide_idea(manager, root, &id, Action::Approve, library.version)?;
        ids.push(id);
    }
    let mut clip = binding.open_clip(manager, root, &ids[0])?;
    let independent = binding.open_clip(restarted, root, &ids[1])?;
    assert!(!clip.approved && !independent.approved);
    clip.start_ms = 12_000;
    clip.end_ms = 24_000;
    let rendered = binding.render_clip(manager, root, &clip)?;
    assert!(binding.render_clip(restarted, root, &clip).is_err());
    let restored = binding.open_clip(restarted, root, &ids[0])?;
    assert_eq!(restored.version, rendered.version);
    let preview = binding.preview_clip(restarted, root, &restored)?;
    assert!(!preview.frames.is_empty());
    let approved = binding.approve_clip(manager, root, &preview)?;
    assert!(approved.approved);
    assert!(!binding.open_clip(manager, root, &ids[1])?.approved);
    let filename = binding.export_clip(restarted, root, &approved)?;
    let file = fs::read(root.join(&filename))?;
    exercise_derivative(binding, manager, restarted, root, &ids[0], &filename, false)?;
    assert!(binding.export_clip(manager, root, &approved).is_err());
    assert_eq!(fs::read(root.join(&filename))?, file);
    let audio_codec = |path: &Path| -> anyhow::Result<String> {
        let out = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file,pipe",
                "-f",
                "mov",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()?;
        anyhow::ensure!(out.status.success(), "Unable to inspect audio stream");
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    };
    let source_audio = audio_codec(&root.join("title-cards.mp4"))?;
    assert_eq!(
        audio_codec(&root.join(&filename))?,
        if source_audio.is_empty() { "" } else { "aac" }
    );
    let media = super::super::media::probe(root, &filename, None)?;
    assert!(
        media.duration_ms.abs_diff(12000) <= 100,
        "{}",
        media.duration_ms
    );
    fs::remove_file(root.join(&filename))?;
    let mut opening = independent;
    opening.start_ms = 13000;
    opening.end_ms = 17000;
    let opening = binding.render_clip(manager, root, &opening)?;
    assert!(binding.export_clip(manager, root, &opening).is_err());
    let opening = binding.approve_clip(
        manager,
        root,
        &binding.preview_clip(manager, root, &opening)?,
    )?;
    let name = binding.export_clip(manager, root, &opening)?;
    assert!(name.starts_with("opening-"));
    assert!(
        super::super::media::probe(root, &name, None)?
            .duration_ms
            .abs_diff(4000)
            <= 100
    );
    let mut shorter = opening.clone();
    shorter.end_ms = 16000;
    let replaced = binding.render_clip(manager, root, &shorter)?;
    assert!(!replaced.approved);
    assert!(binding.preview_clip(manager, root, &opening).is_err());
    let private_file = fs::read_dir(binding.file(manager)?.parent().unwrap())?
        .filter_map(|f| f.ok())
        .map(|f| f.path())
        .find(|p| {
            p.to_string_lossy()
                .ends_with(&format!("{}.mp4", approved.output_hash()))
        })
        .unwrap();
    let movie = fs::read(&private_file)?;
    fs::write(&private_file, b"not the approved bytes")?;
    assert!(binding.export_clip(manager, root, &approved).is_err());
    assert!(!root.join(&filename).exists());
    fs::write(&private_file, movie)?;
    let video = root.join("title-cards.mp4");
    let original = fs::read(&video)?;
    let mut changed = original.clone();
    changed.push(0);
    fs::write(&video, changed)?;
    assert!(binding.export_clip(manager, root, &approved).is_err());
    assert!(binding.preview_clip(manager, root, &approved).is_err());
    fs::write(video, original)?;
    restarted.enable(hash, false)?;
    assert!(binding.export_clip(manager, root, &approved).is_err());
    assert!(binding.preview_clip(manager, root, &approved).is_err());
    restarted.enable(hash, true)?;
    Ok(())
}

fn exercise_derivative(
    binding: &Binding,
    manager: &Manager,
    restarted: &Manager,
    root: &Path,
    id: &str,
    filename: &str,
    caption: bool,
) -> anyhow::Result<()> {
    let release = binding.load(manager, root)?;
    assert!(binding.upload_progress(manager, root)?.is_none());
    let mut draft = binding.open_derivative(manager, root, id)?;
    assert!(!draft.reviewed());
    draft.metadata.copy.title = "Type study".into();
    draft.metadata.channel = "UCfixture81".into();
    draft.metadata.language = "en".into();
    if caption {
        draft.target_video = "video81".into();
        draft.metadata.language = draft.asset().and_then(|a| a.language.clone()).unwrap();
    } else {
        draft.metadata.made_for_kids = Some(false);
        draft.metadata.altered = Some(false);
    }
    let saved = binding.save_derivative(manager, root, &draft, false)?;
    assert!(
        binding
            .save_derivative(restarted, root, &draft, true)
            .is_err()
    );
    let mut unsaved = saved.clone();
    unsaved.metadata.copy.title = "Unreviewed change".into();
    assert!(
        binding
            .save_derivative(manager, root, &unsaved, true)
            .is_err()
    );
    let approved = binding.save_derivative(restarted, root, &saved, true)?;
    assert!(approved.reviewed());
    let restored = binding.open_derivative(restarted, root, id)?;
    assert_eq!(restored.version(), approved.version());
    assert_eq!(restored.receipts().len(), 1);
    assert_eq!(restored.receipts()[0].asset.file, filename);
    assert_eq!(restored.receipts()[0].revision, approved.revision()?);
    assert!(restored.reviewed());
    let mut changed = restored.clone();
    changed.metadata.copy.title = "New metadata".into();
    assert!(!changed.reviewed());
    let changed = binding.save_derivative(manager, root, &changed, false)?;
    assert!(!changed.reviewed());
    assert!(
        binding
            .save_derivative(manager, root, &restored, true)
            .is_err()
    );
    let asset = root.join(filename);
    let original = fs::read(&asset)?;
    let mut altered = original.clone();
    altered.push(0);
    fs::write(&asset, altered)?;
    assert!(
        binding
            .save_derivative(manager, root, &changed, true)
            .is_err()
    );
    fs::write(asset, original)?;
    assert_eq!(binding.load(manager, root)?.version(), release.version());
    assert_eq!(binding.load(manager, root)?.reviewed(), release.reviewed());
    assert!(binding.upload_progress(restarted, root)?.is_none());
    Ok(())
}

struct Fixture {
    _dir: tempfile::TempDir,
    manager: Manager,
    restarted: Manager,
    root: std::path::PathBuf,
    hash: String,
    binding: Binding,
    prepared: Prepared,
}

#[test]
fn markdown_import_rechecks_source_episode_and_grant() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        ..
    } = fixture_episode(Path::new(&fixture))?;
    let source = root.join("script.md");
    let original = "# Three tips\n\n## Grid\nDraw the grid.\n\n## Type\nSet type.\n";
    fs::write(&source, original)?;
    let preview = binding.preview_script_import(&manager, &root, 0, "script.md")?;
    assert_eq!(preview.source(), "script.md");
    assert_eq!(preview.hash(), digest(original.as_bytes()));
    assert_eq!(preview.script().beats.len(), 2);
    assert_eq!(binding.authoring(&manager, &root)?.version, 0);
    fs::write(&source, original.replace("Draw", "Trace"))?;
    assert!(
        binding
            .save_script_import(&restarted, &root, &preview)
            .is_err()
    );
    fs::write(&source, original)?;
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .save_script_import(&manager, &root, &preview)
            .is_err()
    );
    restarted.enable(&hash, true)?;
    assert!(
        binding
            .save_script_import_if_current(&manager, &root, &preview, || false)
            .is_err_and(|e| e.to_string().contains("Open script changed"))
    );
    assert_eq!(binding.authoring(&manager, &root)?.version, 0);
    let saved = binding.save_script_import(&manager, &root, &preview)?;
    assert!(
        binding
            .save_script_import(&manager, &root, &preview)
            .is_err()
    );
    let first = saved.script.beats[0].id.clone();
    let shot = saved.script.beats[0].shots[0].id.clone();
    fs::write(
        &source,
        "# Three tips\n## Type\nSet type.\n## Grid\nTrace the grid.\n",
    )?;
    let reordered = binding.preview_script_import(&restarted, &root, saved.version, "script.md")?;
    assert_eq!(reordered.script().beats[1].id, first);
    assert_eq!(reordered.script().beats[1].shots[0].id, shot);
    binding.save_script_import(&manager, &root, &reordered)?;
    fs::write(root.join(".hidden.md"), original)?;
    assert!(
        binding
            .preview_script_import(&manager, &root, saved.version + 1, ".hidden.md")
            .is_err()
    );
    Ok(())
}

fn fixture_episode(fixture: &Path) -> Result<Fixture> {
    let dir = tempfile::tempdir()?;
    let home = AgentHome::new(dir.path().join("agent"));
    let manager = Manager::new(&home);
    let restarted = Manager::new(&home);
    let root = dir.path().join("episode");
    fs::create_dir(&root)?;
    for name in ["title-cards.mp4", "title-cards.srt", "thumbnail.png"] {
        fs::copy(fixture.join(name), root.join(name))?;
    }
    let package = pack::pack(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/publisher"),
    )?;
    let hash = manager.install_pinned(&package, &digest(&package))?;
    manager.enable(&hash, true)?;
    let wb = manager.activate(&root, &hash, BTreeSet::from(["publisher.ui".into()]))?;
    let binding = wb.publisher_binding().unwrap();
    let prepared = binding.prepare(
        &manager,
        &root,
        &Sources {
            video: "title-cards.mp4".into(),
            transcript: "title-cards.srt".into(),
            thumbnail: "thumbnail.png".into(),
        },
    )?;

    Ok(Fixture {
        _dir: dir,
        manager,
        restarted,
        root,
        hash,
        binding: binding.clone(),
        prepared,
    })
}

#[test]
fn selected_audience_feedback_is_private_reviewed_and_source_bound() -> Result<()> {
    use super::series::{Action, Draft, Feedback, Kind};
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let mut script = Script::from_cut(&prepared);
    script.brief = "Three design tips".into();
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    let decision = Decision {
        intentional_order: true,
        visual: "Checked".into(),
        wording: "Checked".into(),
        timing: true,
    };
    let cut = binding.approve_cut(&manager, &root, &prepared, &decision, saved.version)?;
    let release = serde_json::to_vec(&binding.load(&manager, &root)?)?;
    let draft = Draft {
        review: cut.version,
        beat_id: script.beats[1].id.clone(),
        kind: Kind::AudienceFeedback,
        text: "Explain the shared baseline earlier".into(),
    };
    let feedback = Feedback {
        source: "Creator-selected comment, 2026-12-01".into(),
        excerpt: "PRIVATE selected comment about the baseline".into(),
    };
    assert!(
        binding
            .save_idea(&manager, &root, &prepared, &draft, 0)
            .is_err()
    );
    for invalid in [
        Feedback {
            source: String::new(),
            ..feedback.clone()
        },
        Feedback {
            excerpt: String::new(),
            ..feedback.clone()
        },
        Feedback {
            source: "bad\nsource".into(),
            ..feedback.clone()
        },
        Feedback {
            excerpt: "x".repeat(8193),
            ..feedback.clone()
        },
    ] {
        assert!(
            binding
                .save_feedback(&manager, &root, &prepared, &draft, &invalid, 0)
                .is_err()
        );
    }
    let proposed = binding.save_feedback(&manager, &root, &prepared, &draft, &feedback, 0)?;
    let id = proposed.entries[0].id.clone();
    assert_eq!(proposed.entries[0].feedback.as_ref(), Some(&feedback));
    assert!(
        binding
            .reuse_idea(&restarted, &root, &id, proposed.version)
            .is_err()
    );
    assert!(
        binding
            .save_feedback(&restarted, &root, &prepared, &draft, &feedback, 0)
            .is_err()
    );
    let approved = binding.decide_idea(&manager, &root, &id, Action::Approve, proposed.version)?;
    let restored = binding.series(&restarted, &root)?;
    assert_eq!(restored.version, approved.version);
    let brief = binding.reuse_idea(&restarted, &root, &id, restored.version)?;
    assert!(brief.contains(&draft.text) && brief.contains("12000–24000 ms"));
    assert!(!brief.contains(&feedback.source) && !brief.contains(&feedback.excerpt));
    assert_eq!(
        serde_json::to_vec(&binding.load(&manager, &root)?)?,
        release
    );
    let video = root.join("title-cards.mp4");
    let original = fs::read(&video)?;
    let mut changed = original.clone();
    changed.push(0);
    fs::write(&video, changed)?;
    assert!(
        binding
            .reuse_idea(&manager, &root, &id, restored.version)
            .is_err()
    );
    fs::write(video, original)?;
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .reuse_idea(&manager, &root, &id, restored.version)
            .is_err()
    );
    restarted.enable(&hash, true)?;
    let closed = binding.decide_idea(&manager, &root, &id, Action::Close, restored.version)?;
    assert!(
        binding
            .reuse_idea(&manager, &root, &id, closed.version)
            .is_err()
    );
    Ok(())
}

#[test]
fn split_caption_alignment_keeps_the_whole_reviewed_range() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        binding,
        prepared: original,
        ..
    } = fixture_episode(Path::new(&fixture))?;
    let mut script = Script::from_cut(&original);
    script.brief = "Design tips".into();
    let old = serde_json::to_string(&script)?;
    assert!(!old.contains("last_cue"));
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    fs::write(
        root.join("split.srt"),
        include_str!("../../../../../../sdk/fixtures/publisher/split-cards.srt"),
    )?;
    let split = binding.prepare(
        &manager,
        &root,
        &Sources {
            transcript: "split.srt".into(),
            ..original.sources().clone()
        },
    )?;
    let alignment = binding.align_script(&manager, &root, &split, saved.version)?;
    assert_eq!(
        alignment.rows(),
        [
            CueMatch::Found(0, 1, MatchKind::Exact),
            CueMatch::Found(2, 3, MatchKind::Exact),
            CueMatch::Found(4, 4, MatchKind::Exact),
        ]
    );
    let all = [0, 1, 2].into();
    assert!(
        binding
            .apply_alignment(&manager, &root, &original, &alignment, &all)
            .is_err()
    );
    assert!(
        binding
            .apply_alignment(&manager, &root, &split, &alignment, &[0].into())
            .is_err()
    );
    let corrected = binding.apply_alignment(&manager, &root, &split, &alignment, &all)?;
    assert_ne!(corrected.revision()?, script.revision()?);
    let decision = Decision {
        timing: true,
        visual: "Checked cards".into(),
        wording: "Matched".into(),
        intentional_order: false,
    };
    let mut invalid = corrected.clone();
    invalid.beats[0].last_cue = Some(2);
    let bad = binding.save_script(&manager, &root, &invalid, saved.version)?;
    assert!(
        binding
            .approve_cut(&manager, &root, &split, &decision, bad.version)
            .is_err()
    );
    let saved = binding.save_script(&manager, &root, &corrected, bad.version)?;
    let approved = binding.approve_cut(&restarted, &root, &split, &decision, saved.version)?;
    let version = approved.version;
    let review = approved.current(&split).unwrap();
    assert!(review.quotes[1].contains("Give the title\nroom to lead."));
    let chapters = binding.handoff(&manager, &root, &split, version)?;
    assert_eq!(
        chapters.iter().map(|c| c.cue).collect::<Vec<_>>(),
        [0, 2, 4]
    );
    let sheet = fs::read(root.join(binding.export_sheet(&manager, &root, &split, version)?))?;
    let json: serde_json::Value = serde_json::from_slice(&sheet)?;
    let marker = &json["markers"][1];
    assert_eq!(marker["cue_index"], 2);
    assert_eq!(marker["last_cue_index"], 3);
    assert_eq!(marker["end_ms"], 24000);
    assert!(json["markers"][2].get("last_cue_index").is_none());
    let id = &corrected.beats[1].id;
    let markers: Vec<_> = corrected
        .beats
        .iter()
        .enumerate()
        .map(|(i, b)| serde_json::json!({"beat_id":b.id,"frame":1+i*288}))
        .collect();
    let data = serde_json::json!({
        "schema":"qt.blender-feedback.v1","fps":24,"sheet_sha256":digest(&sheet),"markers":markers,
        "notes":[{"author":"Lee","text":"Hold","frame":481}]
    });
    fs::write(root.join("return.json"), serde_json::to_vec(&data)?)?;
    let mut notes = binding.preview_blender(&manager, &root, &split, version, "return.json")?;
    let mut note = notes.remove(0);
    assert_eq!(&note.beat_id, id);
    assert_eq!(note.at_ms, 20000);
    binding.add_note(&manager, &root, &split, version, &note)?;
    note.at_ms = 24000;
    assert!(
        binding
            .add_note(&manager, &root, &split, version, &note)
            .is_err()
    );
    let idea = series::Draft {
        review: version,
        beat_id: id.clone(),
        kind: series::Kind::Footage,
        text: "Type".into(),
    };
    let library = binding.save_idea(&restarted, &root, &split, &idea, 0)?;
    assert_eq!(
        (library.entries[0].start_ms, library.entries[0].end_ms),
        (12000, 24000)
    );
    Ok(())
}

#[test]
fn saved_beat_source_requires_current_package_version_and_source() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let source = root.join("brief.md");
    fs::write(&source, "Approved source 🌊\n")?;
    let mut script = Script::from_cut(&prepared);
    script.brief = "Audience promise".into();
    for beat in &mut script.beats {
        beat.source = "brief.md".into();
    }
    fs::write(root.join("other.md"), "Other source")?;
    script.beats[1].source = "other.md".into();
    let beat = script.beats[0].id.clone();
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    let (path, hash_value, lease) = binding.beat_source(&restarted, &root, saved.version, &beat)?;
    assert_eq!(path, "brief.md");
    assert_eq!(hash_value, digest("Approved source 🌊\n".as_bytes()));
    assert!(
        manager.enable(&hash, false).is_err(),
        "disable must not race delivery"
    );
    drop(lease);
    fs::remove_file(root.join("other.md"))?;
    assert_eq!(
        binding
            .beat_source(&manager, &root, saved.version, &beat)?
            .0,
        "brief.md"
    );
    fs::write(root.join("other.md"), "Other source")?;
    assert!(
        binding
            .beat_source(&manager, &root, saved.version + 1, &beat)
            .is_err()
    );
    assert!(
        binding
            .beat_source(&manager, &root, saved.version, "missing")
            .is_err()
    );
    fs::write(&source, "Changed source\n")?;
    assert!(
        binding
            .beat_source(&manager, &root, saved.version, &beat)
            .is_err()
    );
    fs::write(&source, "Approved source 🌊\n")?;
    #[cfg(unix)]
    {
        fs::remove_file(&source)?;
        std::os::unix::fs::symlink(root.join("title-cards.srt"), &source)?;
        assert!(
            binding
                .beat_source(&manager, &root, saved.version, &beat)
                .is_err()
        );
        fs::remove_file(&source)?;
        fs::write(&source, "Approved source 🌊\n")?;
    }
    let mut hidden = script.clone();
    fs::write(root.join(".private"), "private")?;
    hidden.beats[0].source = ".private".into();
    assert!(
        binding
            .save_script(&manager, &root, &hidden, saved.version)
            .is_err()
    );
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .beat_source(&manager, &root, saved.version, &beat)
            .is_err()
    );
    Ok(())
}

#[test]
fn shot_footage_is_revision_bound_and_separate_from_script_sources() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;

    let (footage, frame) =
        binding.preview_footage(&manager, &root, 0, "title-cards.mp4", 0..1000)?;
    assert_eq!(frame.len(), 480 * 270 * 3);
    assert_eq!(footage.hash, prepared.video_hash());
    assert!(
        binding
            .preview_footage(&manager, &root, 1, "title-cards.mp4", 0..1000)
            .is_err()
    );
    for range in [
        1000..1000,
        std::ops::Range {
            start: 1000,
            end: 999,
        },
        0..u64::MAX,
    ] {
        assert!(
            binding
                .preview_footage(&manager, &root, 0, "title-cards.mp4", range)
                .is_err()
        );
    }
    assert!(
        binding
            .preview_footage(&manager, &root, 0, "../title-cards.mp4", 0..1000)
            .is_err()
    );

    restarted.enable(&hash, false)?;
    assert!(
        binding
            .preview_footage(&manager, &root, 0, "title-cards.mp4", 0..1000)
            .is_err()
    );
    restarted.enable(&hash, true)?;

    let mut script = Script::from_cut(&prepared);
    script.brief = "Explain the design".into();
    let old_revision = script.revision()?;
    assert!(
        serde_json::to_value(&script)?["beats"][0]["shots"][0]
            .get("footage")
            .is_none()
    );
    script.beats[0].shots[0].footage = Some(footage.clone());
    assert_ne!(old_revision, script.revision()?);
    // Two ranges can share a single file revision.
    let mut second = script.beats[0].shots[0].clone();
    second.id = id();
    second.footage.as_mut().unwrap().start_ms = 100;
    script.beats[0].shots.push(second);
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    let sheet: serde_json::Value = serde_json::from_slice(&saved.production_sheet(&prepared)?)?;
    assert_eq!(
        sheet["shots"][0]["footage"],
        serde_json::to_value(&footage)?
    );
    assert_eq!(sheet["shots"][1]["footage"]["start_ms"], 100);
    assert!(sheet["source_revisions"].get("title-cards.srt").is_some());
    assert!(sheet["source_revisions"].get("title-cards.mp4").is_none());
    if script.beats.len() > 1 {
        assert!(sheet["shots"][2].get("footage").is_none());
    }

    let mut invalid = script.clone();
    invalid.beats[0].shots[1].footage.as_mut().unwrap().hash = "0".repeat(64);
    assert!(
        binding
            .save_script(&manager, &root, &invalid, saved.version)
            .is_err()
    );
    let video = root.join("title-cards.mp4");
    let original = fs::read(&video)?;
    let mut changed = original.clone();
    changed.push(0);
    fs::write(&video, changed)?;
    assert!(saved.validate(&root, &prepared).is_err());
    assert!(
        binding
            .save_script(&manager, &root, &script, saved.version)
            .is_err()
    );
    fs::write(&video, original)?;
    assert!(saved.validate(&root, &prepared).is_ok());
    Ok(())
}

#[test]
fn claim_evidence_is_exact_private_and_revision_bound() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let source = root.join("brief.md");
    let original = "Été — private source. Repeat one accent. End.\n";
    fs::write(&source, original)?;
    let mut script = Script::from_cut(&prepared);
    script.brief = "Three design tips".into();
    script.beats[2].source = "brief.md".into();
    script.beats[2].line = "Repeat one accent".into();
    let book = binding.save_script(&manager, &root, &script, 0)?;
    let request = ClaimRequest {
        beat_id: script.beats[2].id.clone(),
        claim: "PRIVATE-CLAIM".into(),
        quote: "Repeat one accent".into(),
        finding: "PRIVATE-AUTHOR-FINDING".into(),
    };
    let claim = binding.preview_claim(&manager, &root, &prepared, book.version, &request)?;
    assert_eq!(claim.source_hash, digest(original.as_bytes()));
    assert_eq!(
        claim.start_char,
        original[..original.find(&request.quote).unwrap()]
            .chars()
            .count()
    );
    assert_eq!(
        claim.end_char,
        claim.start_char + request.quote.chars().count()
    );
    assert_eq!(
        claim.cue_text,
        prepared.transcript().cue_text(2, 2).unwrap()
    );
    assert_eq!((claim.start_ms, claim.end_ms), (24000, 36000));
    let delivered = std::cell::Cell::new(false);
    let use_claim = |candidate: &ClaimEvidence| {
        binding.with_current_claim(&manager, &root, &prepared, &book, candidate, || {
            delivered.set(true);
            Ok(())
        })
    };
    use_claim(&claim)?;
    assert!(delivered.replace(false));
    let mut altered = claim.clone();
    altered.cue_text.push('!');
    assert!(use_claim(&altered).is_err());
    assert!(!delivered.get());

    // Same-path changes must expire evidence even when the cut duration is unchanged.
    for name in ["title-cards.mp4", "title-cards.srt"] {
        let path = root.join(name);
        let original = fs::read(&path)?;
        let mut changed = original.clone();
        if name.ends_with(".srt") {
            let text = std::str::from_utf8(&original)?;
            changed = text.replacen("Grid", "Grit", 1).into_bytes();
            assert_ne!(changed, original);
        } else {
            changed.push(0);
        }
        fs::write(&path, changed)?;
        assert!(use_claim(&claim).is_err());
        assert!(!delivered.get());
        fs::write(path, original)?;
    }
    let other = root.join("other.mp4");
    fs::copy(root.join("title-cards.mp4"), &other)?;
    let mut other_sources = prepared.sources().clone();
    other_sources.video = "other.mp4".into();
    let other_cut = binding.prepare(&manager, &root, &other_sources)?;
    assert!(
        binding
            .with_current_claim(&manager, &root, &other_cut, &book, &claim, || {
                delivered.set(true);
                Ok(())
            })
            .is_err()
    );
    assert!(!delivered.get());

    let decision = Decision {
        intentional_order: false,
        visual: "Checked the colour card".into(),
        wording: "Compared the source and caption".into(),
        timing: true,
    };
    let mut forged = claim.clone();
    forged.start_char += 1;
    assert!(
        binding
            .approve_cut_with_claims(
                &manager,
                &root,
                &prepared,
                &decision,
                book.version,
                &[forged]
            )
            .is_err()
    );
    assert!(
        binding
            .approve_cut_with_claims(
                &manager,
                &root,
                &prepared,
                &decision,
                book.version,
                &[claim.clone(), claim.clone()]
            )
            .is_err()
    );
    fs::write(&source, format!("{original}Repeat one accent\n"))?;
    assert!(use_claim(&claim).is_err());
    assert!(!delivered.get());
    assert!(
        binding
            .preview_claim(&manager, &root, &prepared, book.version, &request)
            .is_err()
    );
    assert!(
        binding
            .approve_cut_with_claims(
                &manager,
                &root,
                &prepared,
                &decision,
                book.version,
                std::slice::from_ref(&claim)
            )
            .is_err()
    );
    fs::write(&source, original)?;
    restarted.enable(&hash, false)?;
    assert!(use_claim(&claim).is_err());
    assert!(!delivered.get());
    assert!(
        binding
            .preview_claim(&manager, &root, &prepared, book.version, &request)
            .is_err()
    );
    restarted.enable(&hash, true)?;

    let approved = binding.approve_cut_with_claims(
        &manager,
        &root,
        &prepared,
        &decision,
        book.version,
        std::slice::from_ref(&claim),
    )?;
    assert!(use_claim(&claim).is_err());
    assert!(!delivered.get());
    let reopened = binding.authoring(&restarted, &root)?;
    assert_eq!(reopened.history.last().unwrap().claims, vec![claim.clone()]);
    binding.handoff(&manager, &root, &prepared, approved.version)?;
    let sheet = String::from_utf8(reopened.production_sheet(&prepared)?)?;
    assert!(
        !sheet.contains(&request.claim)
            && !sheet.contains(&request.finding)
            && !sheet.contains(&request.quote)
    );
    fs::write(&source, "Changed source")?;
    assert!(
        binding
            .handoff(&manager, &root, &prepared, approved.version)
            .is_err()
    );
    fs::write(&source, original)?;
    binding.handoff(&manager, &root, &prepared, approved.version)?;
    Ok(())
}

#[test]
fn claim_span_rejects_overlapping_and_missing_quotes() {
    assert!(evidence::unique_span("aaa", "aa").is_err());
    assert!(evidence::unique_span("é abc", "missing").is_err());
    assert_eq!(evidence::unique_span("é 🎨 abc", "🎨").unwrap(), (2, 3));
}

#[test]
fn current_beat_delivery_checks_full_record_source_and_grant() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let source = root.join("brief.md");
    let original = "Été 🎨 unique line. aaa\n";
    fs::write(&source, original)?;
    let mut script = Script::from_cut(&prepared);
    script.brief = "Design".into();
    script.beats[0].source = "brief.md".into();
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    let id = &script.beats[0].id;
    let deliver = |book: &Book, excerpt: &str| {
        binding.with_current_beat(&manager, &root, book, id, excerpt, |beat| {
            Ok(beat.id.clone())
        })
    };
    assert_eq!(deliver(&saved, "🎨 unique line")?, *id);
    assert_eq!(deliver(&saved, "")?, *id);
    assert!(deliver(&saved, "aa").is_err());
    assert!(deliver(&saved, "missing").is_err());
    assert!(deliver(&saved, &"x".repeat(4097)).is_err());
    let mut different = saved.clone();
    different.history.push(Review {
        notes: vec![],
        revision: None,
        version: 0,
        script: String::new(),
        video: String::new(),
        transcript: String::new(),
        episode: String::new(),
        decision: Decision::default(),
        chapters: vec![],
        quotes: vec![],
        video_path: String::new(),
        claims: vec![],
    });
    assert!(deliver(&different, "").is_err());
    fs::write(&source, "Changed source")?;
    assert!(deliver(&saved, "").is_err());
    fs::write(&source, original)?;
    restarted.enable(&hash, false)?;
    assert!(deliver(&saved, "").is_err());
    restarted.enable(&hash, true)?;
    let next = binding.save_script(&manager, &root, &script, saved.version)?;
    assert!(deliver(&saved, "").is_err());
    assert_eq!(deliver(&next, "unique line")?, *id);
    Ok(())
}

#[test]
fn coverage_reports_literal_words_and_timing_without_changing_the_plan() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let mut script = Script::from_cut(&prepared);
    script.brief = "Grid Type Colour comparison".into();
    script.beats.swap(0, 1);
    script.beats[2].assign(1, 1);
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    let chapters = vec![
        Chapter {
            cue: 0,
            title: "Grid".into(),
        },
        Chapter {
            cue: 0,
            title: "Type".into(),
        },
        Chapter {
            cue: 2,
            title: "Colour".into(),
        },
    ];
    let before = fs::read(binding.file(&manager)?.with_extension("authoring.json"))?;
    let coverage = binding.coverage(&manager, &root, &prepared, saved.version, &chapters)?;
    assert_eq!(coverage.beats.len(), 3);
    assert!(coverage.beats[0].moved && coverage.beats[1].moved);
    assert!(coverage.beats[0].conflict && coverage.beats[2].conflict);
    assert_eq!(coverage.beats[0].actual, Some(12000..24000));
    assert_eq!(coverage.unassigned, vec![2]);
    assert!(
        coverage
            .chapters
            .iter()
            .any(|i| i.beat == Some(0) && i.chapter == Some(1))
    );
    assert!(coverage.chapters.iter().any(|i| i.beat == Some(2)));
    let comparison = coverage
        .terms
        .iter()
        .find(|t| t.word == "comparison")
        .unwrap();
    assert!(comparison.beats.is_empty() && comparison.cues.is_empty());
    let grid = coverage.terms.iter().find(|t| t.word == "grid").unwrap();
    assert_eq!(grid.beats, vec![1]);
    assert_eq!(grid.cues, vec![0]);
    let stray = vec![
        Chapter {
            cue: 2,
            title: "Colour".into(),
        },
        Chapter {
            cue: 1,
            title: "Grid".into(),
        },
        Chapter {
            cue: 0,
            title: "Grid".into(),
        },
    ];
    let issues = binding
        .coverage(&manager, &root, &prepared, saved.version, &stray)?
        .chapters;
    assert!(
        issues
            .iter()
            .any(|i| i.beat.is_none() && i.chapter == Some(1))
    );
    assert!(
        issues
            .iter()
            .any(|i| i.chapter == Some(2) && i.reason.contains("chronological"))
    );
    assert_eq!(
        fs::read(binding.file(&manager)?.with_extension("authoring.json"))?,
        before
    );

    script.beats[2].assign(99, 99);
    let next = binding.save_script(&manager, &root, &script, saved.version)?;
    assert!(
        binding
            .coverage(&manager, &root, &prepared, saved.version, &chapters)
            .is_err()
    );
    let missing = binding.coverage(&manager, &root, &prepared, next.version, &chapters)?;
    assert!(missing.beats[2].actual.is_none());
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .coverage(&manager, &root, &prepared, next.version, &chapters)
            .is_err()
    );
    restarted.enable(&hash, true)?;
    let transcript = root.join("title-cards.srt");
    let original = fs::read(&transcript)?;
    fs::write(&transcript, "Changed transcript")?;
    assert!(
        binding
            .coverage(&manager, &root, &prepared, next.version, &chapters)
            .is_err()
    );
    fs::write(&transcript, original)?;
    Ok(())
}

#[test]
fn script_history_preserves_edits_imports_and_private_episode_scope() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
    } = fixture_episode(Path::new(&fixture))?;
    let path = root.join("script.md");
    let first = "# Three tips\n\n## Grid\nDraw a grid.\n\n## Type\nSet type.\n";
    fs::write(&path, first)?;
    let preview = binding.preview_script_import(&manager, &root, 0, "script.md")?;
    let v1 = binding.save_script_import(&manager, &root, &preview)?;
    assert!(v1.previous_script.is_none());
    assert!(binding.previous_script(&manager, &root, &v1, None).is_err());

    let (footage, _) =
        binding.preview_footage(&manager, &root, v1.version, "title-cards.mp4", 0..1000)?;
    let mut edited = v1.script.clone();
    edited.beats[0].shots[0].footage = Some(footage);
    edited.beats[0].shots[0].status = Status::Captured;
    let v2 = binding.save_script(&manager, &root, &edited, v1.version)?;
    let snapshot1 = binding.previous_script(&restarted, &root, &v2, None)?;
    assert_eq!(snapshot1.version, v1.version);
    assert_eq!(snapshot1.script, v1.script);
    assert_eq!(snapshot1.sources, v1.sources);

    fs::write(
        &path,
        "# Three tips\n\n## Type\nSet type clearly.\n\n## Grid\nDraw a grid.\n",
    )?;
    let preview = binding.preview_script_import(&manager, &root, v2.version, "script.md")?;
    let v3 = binding.save_script_import(&manager, &root, &preview)?;
    let snapshot2 = binding.previous_script(&restarted, &root, &v3, None)?;
    assert_eq!(snapshot2.script, v2.script);
    assert_eq!(snapshot2.script.beats[0].shots[0].status, Status::Captured);
    assert!(snapshot2.script.beats[0].shots[0].footage.is_some());
    let older = binding.previous_script(&restarted, &root, &v3, Some(&snapshot2))?;
    assert_eq!(older, snapshot1);
    assert!(
        binding
            .previous_script(&restarted, &root, &v3, Some(&older))
            .is_err()
    );
    assert!(
        binding
            .previous_script(&restarted, &root, &v2, None)
            .is_err()
    );
    let mut forged = snapshot2.clone();
    forged.script.brief.push('!');
    assert!(
        binding
            .previous_script(&restarted, &root, &v3, Some(&forged))
            .is_err()
    );

    let other = binding.add_episode(&manager, &root, "Other")?.binding;
    let other_book = other.authoring(&manager, &root)?;
    assert!(
        other
            .previous_script(&manager, &root, &other_book, Some(&snapshot2))
            .is_err()
    );

    // A source-only revision also preserves its preceding digest.
    let mut bytes = fs::read(&path)?;
    bytes.push(b'\n');
    fs::write(&path, bytes)?;
    let preview = binding.preview_script_import(&manager, &root, v3.version, "script.md")?;
    let v4 = binding.save_script_import(&manager, &root, &preview)?;
    let snapshot3 = binding.previous_script(&restarted, &root, &v4, None)?;
    assert_eq!(snapshot3.script, v3.script);
    assert_eq!(snapshot3.sources, v3.sources);
    assert_ne!(v4.sources, v3.sources);

    // Browsing never opens old source or footage paths.
    fs::remove_file(&path)?;
    fs::remove_file(root.join("title-cards.mp4"))?;
    assert_eq!(
        binding.previous_script(&restarted, &root, &v4, Some(&snapshot3))?,
        snapshot2
    );
    let file = binding.file(&manager)?.with_extension("authoring.json");
    let snapshot_file = file
        .with_extension("script-history")
        .join(format!("{}.json", v4.previous_script.as_ref().unwrap()));
    let original = fs::read(&snapshot_file)?;
    fs::write(&snapshot_file, b"corrupt")?;
    assert!(
        binding
            .previous_script(&restarted, &root, &v4, None)
            .is_err()
    );
    fs::write(&snapshot_file, original)?;
    restarted.enable(&hash, false)?;
    assert!(binding.previous_script(&manager, &root, &v4, None).is_err());
    let _ = prepared;
    Ok(())
}

#[test]
fn planned_claims_keep_private_quotes_and_validate_exact_sources() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        binding,
        prepared,
        ..
    } = fixture_episode(Path::new(&fixture))?;
    let source = root.join("brief.md");
    fs::write(
        &source,
        "Été. PRIVATE-FIRST-QUOTE. PRIVATE-SECOND-QUOTE. aaa.",
    )?;
    let mut script = Script::from_cut(&prepared);
    script.brief = "Design".into();
    script.beats[0].source = "brief.md".into();
    script.beats[0].claims = vec![
        PlannedClaim {
            claim: "First claim".into(),
            quote: "PRIVATE-FIRST-QUOTE".into(),
        },
        PlannedClaim {
            claim: "Second claim".into(),
            quote: "PRIVATE-SECOND-QUOTE".into(),
        },
        PlannedClaim {
            claim: "Track without evidence".into(),
            quote: String::new(),
        },
    ];
    let saved = binding.save_script(&manager, &root, &script, 0)?;
    assert_eq!(
        binding.authoring(&restarted, &root)?.script.beats[0].claims,
        script.beats[0].claims
    );
    let sheet = String::from_utf8(saved.production_sheet(&prepared)?)?;
    for private in [
        "PRIVATE-FIRST-QUOTE",
        "PRIVATE-SECOND-QUOTE",
        "Track without evidence",
    ] {
        assert!(!sheet.contains(private));
    }
    for quote in ["aa", "not present"] {
        let mut invalid = script.clone();
        invalid.beats[0].claims[0].quote = quote.into();
        assert!(
            binding
                .save_script(&manager, &root, &invalid, saved.version)
                .is_err()
        );
    }
    let mut duplicate = script.clone();
    let repeated = duplicate.beats[0].claims[0].clone();
    duplicate.beats[0].claims.push(repeated);
    assert!(
        binding
            .save_script(&manager, &root, &duplicate, saved.version)
            .is_err()
    );
    assert_eq!(binding.authoring(&manager, &root)?.version, saved.version);
    Ok(())
}

#[test]
fn thumbnail_candidates_are_episode_scoped_and_revision_checked() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    let Fixture {
        _dir,
        manager,
        restarted,
        root,
        hash,
        binding,
        prepared,
        ..
    } = fixture_episode(Path::new(&fixture))?;
    assert!(
        binding
            .thumbnail_draft(&manager, &root, &prepared)?
            .is_none()
    );
    for (cue, time) in [(0, 0), (1, 12_000), (2, 24_000)] {
        let candidate = binding.thumbnail_preview(&manager, &root, &prepared, cue)?;
        assert_eq!((candidate.cue(), candidate.time_ms()), (cue, time));
        assert_eq!(candidate.video_hash(), prepared.video_hash());
        assert_eq!(candidate.size(), [480, 270]);
        assert_eq!(candidate.rgb().len(), 480 * 270 * 3);
    }
    assert!(
        binding
            .thumbnail_preview(&manager, &root, &prepared, 3)
            .is_err()
    );
    let first = binding.thumbnail_preview(&manager, &root, &prepared, 1)?;
    let other = binding.add_episode(&manager, &root, "Other")?.binding;
    let other_cut = other.prepare(&manager, &root, prepared.sources())?;
    assert!(
        other
            .thumbnail_draft(&manager, &root, &other_cut)?
            .is_none()
    );
    assert!(
        other
            .thumbnail_select(&manager, &root, &other_cut, &first, "cross.png", 0)
            .is_err()
    );
    assert!(
        binding
            .thumbnail_select(&manager, &root, &prepared, &first, "../bad.png", 0)
            .is_err()
    );
    fs::write(root.join("occupied.png"), b"unchanged")?;
    assert!(
        binding
            .thumbnail_select(&manager, &root, &prepared, &first, "occupied.png", 0)
            .is_err()
    );
    assert_eq!(fs::read(root.join("occupied.png"))?, b"unchanged");
    let selected =
        binding.thumbnail_select(&manager, &root, &prepared, &first, "selected.png", 0)?;
    assert_eq!(
        (selected.version, selected.cue, selected.time_ms),
        (1, 1, 12_000)
    );
    assert!(selected.current);
    let selected_image = image::open(root.join("selected.png"))?
        .thumbnail(480, 270)
        .to_rgb8();
    assert_eq!(selected_image.as_raw(), first.rgb());
    assert!(
        binding
            .thumbnail_select(&manager, &root, &prepared, &first, "stale.png", 0)
            .is_err()
    );
    let restored = binding
        .thumbnail_draft(&restarted, &root, &prepared)?
        .unwrap();
    assert!(restored.current);
    assert_eq!(restored.path, "selected.png");
    let portrait = root.join("square.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(root.join("title-cards.mp4"))
        .args([
            "-vf",
            "crop=720:720",
            "-an",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-y",
        ])
        .arg(&portrait)
        .status()?;
    assert!(status.success());
    let square = binding.prepare(
        &manager,
        &root,
        &Sources {
            video: "square.mp4".into(),
            ..prepared.sources().clone()
        },
    )?;
    let square_candidate = binding.thumbnail_preview(&manager, &root, &square, 1)?;
    assert_eq!(square_candidate.size(), [270, 270]);
    assert_eq!(square_candidate.rgb().len(), 270 * 270 * 3);
    let file = root.join("title-cards.mp4");
    let original = fs::read(&file)?;
    let mut changed = original.clone();
    changed.push(0);
    fs::write(&file, changed)?;
    assert!(
        !binding
            .thumbnail_draft(&manager, &root, &prepared)?
            .unwrap()
            .current
    );
    assert!(
        binding
            .thumbnail_select(&manager, &root, &prepared, &first, "changed.png", 1)
            .is_err()
    );
    fs::write(&file, original)?;
    fs::write(root.join("selected.png"), b"changed")?;
    let stale = binding
        .thumbnail_draft(&manager, &root, &prepared)?
        .unwrap();
    assert!(!stale.current);
    let replacement = binding.thumbnail_select(
        &manager,
        &root,
        &prepared,
        &first,
        "replacement.png",
        stale.version,
    )?;
    assert_eq!(replacement.version, 2);
    restarted.enable(&hash, false)?;
    assert!(binding.thumbnail_draft(&manager, &root, &prepared).is_err());
    assert!(
        binding
            .thumbnail_select(&manager, &root, &prepared, &first, "revoked.png", 2)
            .is_err()
    );
    Ok(())
}
