use super::super::{Metadata, Sources};
use super::*;
use crate::workbench::pack;
use qt_core::AgentHome;
use std::{collections::BTreeSet, fs};

#[tokio::test]
async fn restart_and_reconcile_one_private_video() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    tokio::task::spawn_blocking(move || exercise(Path::new(&fixture), Loss::FinalChunk)).await?
}

#[tokio::test]
async fn lost_initiation_reply_cannot_be_withdrawn_or_restarted() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    tokio::task::spawn_blocking(move || exercise(Path::new(&fixture), Loss::Initiation)).await?
}

#[tokio::test]
async fn lost_caption_receipt_requires_one_exact_serving_track() -> Result<()> {
    let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
        return Ok(());
    };
    tokio::task::spawn_blocking(move || exercise(Path::new(&fixture), Loss::Caption)).await?
}

enum Loss {
    FinalChunk,
    Initiation,
    Caption,
}

fn exercise(fixture: &Path, loss: Loss) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = AgentHome::new(dir.path().join("agent"));
    let m = Manager::new(&home);
    let project = dir.path().join("episode");
    let root = &project;
    fs::create_dir(root)?;
    for name in ["title-cards.mp4", "title-cards.srt", "thumbnail.png"] {
        fs::copy(fixture.join(name), root.join(name))?;
    }
    let package = pack::pack(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/publisher"),
    )?;
    let hash = m.install_pinned(&package, &digest(&package))?;
    m.enable(&hash, true)?;
    let wb = m.activate(root, &hash, BTreeSet::from(["publisher.ui".to_owned()]))?;
    let b = wb.publisher_binding().unwrap();
    let service = mock::Mock::start();
    let api = YouTube::fixture(&service.base);
    let prepared = b.prepare(
        &m,
        root,
        &Sources {
            video: "title-cards.mp4".into(),
            transcript: "title-cards.srt".into(),
            thumbnail: "thumbnail.png".into(),
        },
    )?;
    let mut draft = b.load(&m, root)?;
    draft.metadata = Metadata {
        copy: prepared.suggest(),
        channel: "UCfixture81".into(),
        language: "en".into(),
        caption_language: "en".into(),
        captions: true,
        made_for_kids: Some(false),
        altered: Some(false),
        credits: String::new(),
    };
    draft.metadata.copy.title = "Field notes on design".into();
    draft.metadata.copy.chapters[1].title = "Type hierarchy".into();
    let revision = prepared.revision(&draft.metadata)?;
    let saved = b.save(&m, root, &prepared, draft, Some(&revision))?;
    assert!(b.upload_progress(&m, root)?.is_none());
    assert_eq!(service.state.lock().unwrap().starts, 0);
    let channel = api.channel()?;
    let approve = || {
        b.approve_private(
            &m,
            root,
            &api,
            Approval {
                channel: &channel,
                version: saved.version(),
                revision: &revision,
            },
        )
    };
    service.state.lock().unwrap().channel = "another".into();
    assert!(approve().is_err());
    service.state.lock().unwrap().channel = "UCfixture81".into();
    let first = approve()?;
    assert_eq!(first.phase, Phase::Approved);
    assert!(
        b.locate_private(&m, root, &first, prepared.sources())
            .is_err()
    );
    assert!(approve().is_err());
    assert_eq!(service.state.lock().unwrap().starts, 0);

    if matches!(loss, Loss::Initiation) {
        service.state.lock().unwrap().lose_start = true;
        assert!(b.run_private(&m, root, &api, &first, |_| {}).is_err());
        let other = Manager::new(&home);
        let pending = b.upload_progress(&other, root)?.unwrap();
        assert_eq!(pending.phase, Phase::Starting);
        assert!(b.withdraw_private(&other, root, &pending).is_err());
        assert!(b.run_private(&other, root, &api, &pending, |_| {}).is_err());
        assert!(approve().is_err());
        assert_eq!(b.upload_progress(&other, root)?, Some(pending));
        assert_eq!(service.state.lock().unwrap().starts, 1);
        return Ok(());
    }

    let caption = root.join("title-cards.srt");
    let original = fs::read_to_string(&caption)?;
    fs::write(&caption, original.replace("Grid", "Changed"))?;
    assert!(b.run_private(&m, root, &api, &first, |_| {}).is_err());
    m.enable(&hash, false)?;
    assert!(b.withdraw_private(&m, root, &first).is_err());
    assert!(b.run_private(&m, root, &api, &first, |_| {}).is_err());
    m.enable(&hash, true)?;
    // Withdrawal is local and still works with missing media. A competing
    // writer, stale review or stale action must not replace the new approval.
    fs::remove_file(&caption)?;
    let other = Manager::new(&home);
    {
        let _busy = Binding::job_writer(&m, &b.job_path(&m)?)?;
        assert!(b.withdraw_private(&other, root, &first).is_err());
    }
    let withdrawn = b.withdraw_private(&other, root, &first)?;
    assert_eq!(withdrawn.phase, Phase::Withdrawn);
    assert_eq!(
        b.upload_progress(&Manager::new(&home), root)?,
        Some(withdrawn.clone())
    );
    assert!(b.run_private(&m, root, &api, &withdrawn, |_| {}).is_err());
    assert_eq!(
        b.load(&m, root)?.metadata.copy.title,
        "Field notes on design"
    );
    fs::write(&caption, &original)?;
    assert!(approve().is_err());
    let saved = b.save(&m, root, &prepared, saved.clone(), Some(&revision))?;
    let second = b.approve_private(
        &m,
        root,
        &api,
        Approval {
            channel: &channel,
            version: saved.version(),
            revision: &revision,
        },
    )?;
    assert_ne!(first.review_version, second.review_version);
    assert!(b.withdraw_private(&other, root, &first).is_err());
    assert!(b.run_private(&other, root, &api, &first, |_| {}).is_err());
    assert!(
        b.save(&other, root, &prepared, saved.clone(), None)
            .is_err()
    );
    assert_eq!(b.upload_progress(&m, root)?, Some(second.clone()));
    service.state.lock().unwrap().revoked = true;
    assert!(b.run_private(&m, root, &api, &second, |_| {}).is_err());
    {
        let mut s = service.state.lock().unwrap();
        assert_eq!(s.starts, 0);
        s.revoked = false;
        s.interrupt = true;
    }
    assert!(b.run_private(&m, root, &api, &second, |_| {}).is_err());
    assert_eq!(service.state.lock().unwrap().data.len(), 4096);
    let restarted = Manager::new(&home);
    let wb = restarted.load(root)?;
    let b = wb.publisher_binding().unwrap();
    let api = YouTube::fixture(&service.base);
    let interrupted = b.upload_progress(&restarted, root)?.unwrap();
    assert!(b.withdraw_private(&restarted, root, &interrupted).is_err());
    let moved = Sources {
        video: "archive/episode.mp4".into(),
        transcript: "archive/words.srt".into(),
        thumbnail: "archive/image.png".into(),
    };
    let files = [
        ("title-cards.mp4", &moved.video),
        ("title-cards.srt", &moved.transcript),
        ("thumbnail.png", &moved.thumbnail),
    ];
    let release_before = fs::read(b.file(&restarted)?)?;
    if matches!(loss, Loss::FinalChunk) {
        fs::create_dir(root.join("archive"))?;
        for (old, new) in files {
            fs::rename(root.join(old), root.join(new))?;
        }
        let before = fs::read(b.job_path(&restarted)?)?;
        assert!(
            b.run_private(&restarted, root, &api, &interrupted, |_| {})
                .is_err()
        );
        for (_, name) in files {
            let path = root.join(name);
            let original = fs::read(&path)?;
            let mut changed = original.clone();
            changed.extend(b"extra");
            fs::write(&path, changed)?;
            assert!(
                b.locate_private(&restarted, root, &interrupted, &moved)
                    .is_err()
            );
            fs::write(&path, original)?;
        }
        for candidate in [
            Sources {
                thumbnail: String::new(),
                ..moved.clone()
            },
            Sources {
                video: "../episode.mp4".into(),
                ..moved.clone()
            },
            Sources {
                video: "renamed.mov".into(),
                ..moved.clone()
            },
        ] {
            fs::copy(root.join(&moved.video), root.join("renamed.mov"))?;
            assert!(
                b.locate_private(&restarted, root, &interrupted, &candidate)
                    .is_err()
            );
        }
        m.enable(&hash, false)?;
        assert!(
            b.locate_private(&restarted, root, &interrupted, &moved)
                .is_err()
        );
        m.enable(&hash, true)?;
        assert_eq!(fs::read(b.job_path(&restarted)?)?, before);
        let (linked, actual) = b.locate_private(&restarted, root, &interrupted, &moved)?;
        assert!(!actual.matches(&saved));
        assert!(linked.matches_relocated(&actual, &saved));
        assert_eq!(linked.bytes, interrupted.bytes);
        assert_eq!(linked.revision, interrupted.revision);
        assert_eq!(linked.relocated.as_deref(), Some(&moved));
        assert_eq!(fs::read(b.file(&restarted)?)?, release_before);
        assert!(b.run_private(&m, root, &api, &interrupted, |_| {}).is_err());
        assert!(b.locate_private(&m, root, &interrupted, &moved).is_err());
        fs::write(
            root.join(&moved.transcript),
            original.replace("Grid", "Edited"),
        )?;
        assert!(
            b.run_private(&restarted, root, &api, &linked, |_| {})
                .is_err()
        );
        fs::write(root.join(&moved.transcript), &original)?;
        assert_eq!(service.state.lock().unwrap().queries, 0);
        assert_eq!(service.state.lock().unwrap().data.len(), 4096);
    }
    let restarted = Manager::new(&home);
    let wb = restarted.load(root)?;
    let b = wb.publisher_binding().unwrap();
    let run = || {
        let current = b.upload_progress(&restarted, root)?.unwrap();
        b.run_private(&restarted, root, &api, &current, |_| {})
    };
    service.state.lock().unwrap().ambiguous = true;
    assert!(run().is_err());
    assert_eq!(
        b.upload_progress(&restarted, root)?.unwrap().phase,
        Phase::Reconciling
    );
    {
        let mut s = service.state.lock().unwrap();
        assert_eq!(s.data, fs::read(fixture.join("title-cards.mp4"))?);
        assert_eq!(s.starts, 1);
        assert_eq!(s.metadata["status"]["privacyStatus"], "private");
        assert!(s.metadata["status"].get("publishAt").is_none());
        assert_eq!(s.metadata["snippet"]["title"], "Field notes on design");
        assert!(
            s.metadata["snippet"]["description"]
                .as_str()
                .unwrap()
                .contains("00:12 Type hierarchy")
        );
        s.owner = "wrong".into();
    }
    assert!(run().is_err());
    let snapshot = b.upload_progress(&restarted, root)?.unwrap();
    assert_eq!(snapshot.video_id.as_deref(), Some("video81"));
    assert_eq!(snapshot.phase, Phase::Verifying);
    {
        let mut s = service.state.lock().unwrap();
        s.owner = "UCfixture81".into();
        s.privacy = "public".into();
    }
    assert!(run().is_err());
    {
        let mut s = service.state.lock().unwrap();
        s.privacy = "private".into();
        s.processing = "processing".into();
    }
    assert_eq!(run()?.phase, Phase::Processing);
    for status in ["failed", "terminated"] {
        service.state.lock().unwrap().processing = status.into();
        let failed = run()?;
        assert_eq!(failed.phase, Phase::Failed);
        assert_eq!(failed.video_id.as_deref(), Some("video81"));
    }
    {
        let mut s = service.state.lock().unwrap();
        assert!(s.thumbnail_ids.is_empty() && s.caption_ids.is_empty());
        s.processing = "succeeded".into();
        s.fail_thumbnail = true;
    }
    assert!(run().is_err());
    assert_eq!(
        b.upload_progress(&restarted, root)?.unwrap().phase,
        Phase::Assets
    );
    service.state.lock().unwrap().fail_thumbnail = false;
    service.state.lock().unwrap().reject_caption = true;
    assert!(run().is_err());
    let pending = b.upload_progress(&restarted, root)?.unwrap();
    assert!(!pending.thumbnail_pending && pending.captions_pending);
    service.state.lock().unwrap().reject_caption = false;
    if matches!(loss, Loss::Caption) {
        service.state.lock().unwrap().lose_caption = true;
        assert!(run().is_err());
        let reopened = Manager::new(&home);
        let wb = reopened.load(root)?;
        let binding = wb.publisher_binding().unwrap();
        let pending = binding.upload_progress(&reopened, root)?.unwrap();
        assert_eq!(pending.phase, Phase::CheckingCaptions);
        assert!(pending.caption_id.is_none() && pending.captions_pending);
        let check = || binding.run_private(&reopened, root, &api, &pending, |_| {});
        let list = service.state.lock().unwrap().caption_list.clone();
        let item = &list["items"][0];
        for bad in [
            json!({"items":[]}),
            json!({"items":[item,item]}),
            json!({"items":[item],"nextPageToken":"more"}),
        ] {
            service.state.lock().unwrap().caption_list = bad;
            assert!(check().is_err());
        }
        for (key, value) in [
            ("status", json!("syncing")),
            ("status", json!("failed")),
            ("isDraft", json!(true)),
            ("videoId", json!("other")),
            ("language", json!("de")),
            ("name", json!("Other")),
            ("trackKind", json!("ASR")),
        ] {
            let mut bad = list.clone();
            bad["items"][0]["snippet"][key] = value;
            service.state.lock().unwrap().caption_list = bad;
            assert!(check().is_err());
        }
        {
            let mut state = service.state.lock().unwrap();
            assert_eq!(state.downloads, 0);
            state.caption_list = list;
        }
        for changed in [
            original.replace("Grid", "Wrong"),
            original.replace("00:00:12,000", "00:00:11,999"),
            "private invalid body".into(),
        ] {
            service.state.lock().unwrap().downloaded = Some(changed);
            let err = check().unwrap_err();
            assert!(!format!("{err:#}").contains("private invalid body"));
            assert_eq!(binding.upload_progress(&reopened, root)?.unwrap(), pending);
        }
        service.state.lock().unwrap().downloaded = Some(original.replace('\n', "\r\n"));
        let recovered = check()?;
        assert_eq!(recovered.caption_id.as_deref(), Some("caption81"));
        assert_eq!(recovered.phase, Phase::Verified);
        assert_eq!(service.state.lock().unwrap().caption_ids.len(), 1);
    }
    assert_eq!(run()?.phase, Phase::Verified);
    {
        let mut state = service.state.lock().unwrap();
        assert!(state.downloads > 0);
        state.caption_list["items"][0]["id"] = json!("replacement");
    }
    assert!(run().is_err());
    let stale = b.upload_progress(&restarted, root)?.unwrap();
    assert_eq!(stale.phase, Phase::CheckingCaptions);
    assert_eq!(stale.caption_id.as_deref(), Some("caption81"));
    service.state.lock().unwrap().caption_list["items"][0]["id"] = json!("caption81");
    assert_eq!(run()?.phase, Phase::Verified);
    let receipt = b.upload_progress(&Manager::new(&home), root)?.unwrap();
    assert_eq!(receipt.revision, revision);
    assert_eq!(receipt.privacy.as_deref(), Some("private"));
    assert_eq!(receipt.caption_id.as_deref(), Some("caption81"));
    let s = service.state.lock().unwrap();
    assert_eq!(s.starts, 1);
    assert_eq!(s.queries, 2);
    assert_eq!(s.thumbnail_ids, ["video81"]);
    assert_eq!(s.caption_ids, ["video81"]);
    assert_eq!(
        s.thumbnail_bytes,
        [fs::read(fixture.join("thumbnail.png"))?]
    );
    assert_eq!(s.caption_languages, ["en"]);
    assert_eq!(s.caption_texts, [original]);
    drop(s);
    if matches!(loss, Loss::FinalChunk) {
        for (old, new) in files {
            fs::rename(root.join(new), root.join(old))?;
        }
        let (restored, _) = b.locate_private(&restarted, root, &receipt, prepared.sources())?;
        assert!(restored.relocated.is_none());
        assert_eq!(restored.video_id, receipt.video_id);
        assert_eq!(fs::read(b.file(&restarted)?)?, release_before);
        assert_eq!(run()?.phase, Phase::Verified);
    }
    let job_bytes = fs::read(b.job_path(&m)?)?;
    let episode_bytes = fs::read(b.file(&m)?)?;
    let local = review_correction(b, &restarted, root, &prepared)?;
    assert_ne!(revision, local);
    assert!(
        b.approve_private(
            &m,
            root,
            &api,
            Approval {
                channel: &channel,
                version: saved.version(),
                revision: &local
            }
        )
        .is_err()
    );
    assert_eq!(job_bytes, fs::read(b.job_path(&m)?)?);
    assert_eq!(episode_bytes, fs::read(b.file(&m)?)?);
    assert_eq!(
        b.upload_progress(&Manager::new(&home), root)?
            .unwrap()
            .video_id
            .as_deref(),
        Some("video81")
    );
    assert_eq!(run()?.phase, Phase::Verified);
    assert_eq!(service.state.lock().unwrap().caption_ids, ["video81"]);
    let receipt = b.upload_progress(&restarted, root)?.unwrap();
    if matches!(loss, Loss::FinalChunk) {
        queue_check(b, &restarted, root, &api, &receipt)?;
    }
    let mut edited = saved;
    edited.metadata.channel = "changed".into();
    assert!(b.withdraw_private(&restarted, root, &receipt).is_err());
    assert!(b.save(&restarted, root, &prepared, edited, None).is_err());
    assert_eq!(run()?.phase, Phase::Verified);
    assert_eq!(service.state.lock().unwrap().starts, 1);
    Ok(())
}

fn review_correction(b: &Binding, m: &Manager, root: &Path, p: &Prepared) -> Result<String> {
    use super::super::authoring::{
        Decision, Script,
        series::{Action, Draft, Kind},
    };
    let mut script = Script::from_cut(p);
    script.brief = "Field notes".into();
    let saved = b.save_script(m, root, &script, 0)?;
    let cut = b.approve_cut(
        m,
        root,
        p,
        &Decision {
            timing: true,
            visual: "Checked".into(),
            wording: "Checked".into(),
            ..Default::default()
        },
        saved.version,
    )?;
    let series = b.save_idea(
        m,
        root,
        p,
        &Draft {
            kind: Kind::Caption,
            review: cut.version,
            beat_id: script.beats[0].id.clone(),
            text: "Clarify grid".into(),
        },
        0,
    )?;
    let id = &series.entries[0].id;
    b.decide_idea(m, root, id, Action::Approve, series.version)?;
    let mut track = b.open_track(m, root, id)?;
    track.text = track.text.replace("Grid", "Grid layout");
    track.language = "en".into();
    let track = b.save_track(m, root, &track, false)?;
    let track = b.save_track(m, root, &track, true)?;
    b.export_track(m, root, &track)?;
    let mut draft = b.open_derivative(m, root, id)?;
    draft.metadata.channel = "UCfixture81".into();
    draft.metadata.copy.title = "Corrected English captions".into();
    draft.target_video = "video81".into();
    let saved = b.save_derivative(m, root, &draft, false)?;
    let reviewed = b.save_derivative(m, root, &saved, true)?;
    assert_eq!(reviewed.receipts().len(), 1);
    reviewed.revision()
}

fn queue_check(
    main: &Binding,
    m: &Manager,
    root: &Path,
    api: &YouTube,
    receipt: &Progress,
) -> Result<()> {
    use super::super::authoring::{
        Decision, Script,
        series::{Action, Draft, Kind},
    };
    let release = fs::read(main.file(m)?)?;
    let job = fs::read(main.job_path(m)?)?;
    let original = main.load(m, root)?;
    let template = main
        .save_template(
            m,
            root,
            super::super::Template::new(original.metadata.channel.clone(), String::new()),
        )?
        .remove(0);
    assert!(
        main.apply_template(m, root, original.clone(), &template)
            .is_err()
    );
    let first = original.sources().unwrap();
    let episode = main.add_episode(m, root, "Type study")?;
    let second = &episode.binding;
    assert!(main.add_episode(m, root, " type STUDY ").is_err());
    assert!(second.upload_progress(m, root)?.is_none());
    assert!(second.load(m, root)?.reviewed().is_none());
    assert!(second.authoring(m, root)?.history.is_empty());
    assert_ne!(
        second.episode_id(&first.video)?,
        main.episode_id(&first.video)?
    );
    let next = Sources {
        video: "type.mp4".into(),
        transcript: first.transcript.clone(),
        thumbnail: String::new(),
    };
    let status = std::process::Command::new("ffmpeg")
        .current_dir(root)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-i",
            &first.video,
            "-vf",
            "scale=320:180,hue=s=0",
            "-threads",
            "2",
            "-c:v",
            "libx264",
            &next.video,
        ])
        .status()?;
    assert!(status.success());
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| main.prepare(m, root, first));
        let b = scope.spawn(|| second.prepare(m, root, &next));
        (a.join().unwrap().unwrap(), b.join().unwrap().unwrap())
    });
    assert_ne!(a.video_hash(), b.video_hash());
    let mut draft = second.load(m, root)?;
    draft.metadata = original.metadata.clone();
    draft.metadata.channel = "UCsecond".into();
    draft.metadata.copy.title = "Type study".into();
    let revision = b.revision(&draft.metadata)?;
    assert!(
        second
            .save(m, root, &a, draft.clone(), Some(&revision))
            .is_err()
    );
    let saved = second.save(m, root, &b, draft, Some(&revision))?;
    let service = mock::Mock::start();
    service.state.lock().unwrap().channel = "UCsecond".into();
    let other = YouTube::fixture(&service.base);
    let channel = other.channel()?;
    let approval = second.approve_private(
        m,
        root,
        &other,
        Approval {
            channel: &channel,
            version: saved.version(),
            revision: &revision,
        },
    )?;
    assert!(main.run_private(m, root, api, &approval, |_| {}).is_err());
    assert!(
        second
            .run_private(m, root, &other, receipt, |_| {})
            .is_err()
    );
    assert!(second.withdraw_private(m, root, receipt).is_err());
    let restored = main.episodes(m, root)?;
    assert_eq!(restored.len(), 2);
    let named = &restored[1].binding;
    assert_eq!(restored[1].name, "Type study");
    assert_eq!(named.upload_progress(m, root)?.as_ref(), Some(&approval));
    assert_eq!(named.load(m, root)?.metadata.channel, "UCsecond");
    let shared = named.series(m, root)?;
    assert!(
        named
            .reuse_idea(m, root, &shared.entries[0].id, shared.version)?
            .contains("Clarify grid")
    );
    let derivative = named.open_derivative(m, root, &shared.entries[0].id)?;
    assert_eq!(derivative.receipts().len(), 1);
    let mut script = Script::from_cut(&b);
    script.brief = "Study typography in grayscale".into();
    let plan = named.save_script(m, root, &script, 0)?;
    let cut = named.approve_cut(
        m,
        root,
        &b,
        &Decision {
            timing: true,
            visual: "Monochrome".into(),
            wording: "Checked".into(),
            ..Default::default()
        },
        plan.version,
    )?;
    let library = named.save_idea(
        m,
        root,
        &b,
        &Draft {
            kind: Kind::Callback,
            review: cut.version,
            beat_id: script.beats[0].id.clone(),
            text: "Return to type".into(),
        },
        shared.version,
    )?;
    let id = &library.entries.last().unwrap().id;
    let approved = main.decide_idea(m, root, id, Action::Approve, library.version)?;
    assert!(
        main.reuse_idea(m, root, id, approved.version)?
            .contains("Return to type")
    );
    named.withdraw_private(m, root, &approval)?;
    let mut changed = saved;
    changed.metadata.channel = "UCdifferent".into();
    named.save(m, root, &b, changed, None)?;
    assert_eq!(service.state.lock().unwrap().starts, 0);
    assert_eq!(fs::read(main.file(m)?)?, release);
    assert_eq!(fs::read(main.job_path(m)?)?, job);
    assert_eq!(main.authoring(m, root)?.script.brief, "Field notes");

    let alternate = main.add_episode(m, root, "Field notes alternate")?;
    let alternate = &alternate.binding;
    let same_cut = alternate.prepare(m, root, first)?;
    let candidate = alternate.thumbnail_preview(m, root, &same_cut, 1)?;
    assert_eq!(candidate.cue(), 1);
    let thumbnail =
        alternate.thumbnail_select(m, root, &same_cut, &candidate, "alternate-type.png", 0)?;
    let alternate_sources = Sources {
        thumbnail: thumbnail.path.clone(),
        ..first.clone()
    };
    let same_cut = alternate.prepare(m, root, &alternate_sources)?;
    let original_cut = main.prepare(m, root, first)?;
    assert_eq!(same_cut.video_hash(), original_cut.video_hash());
    assert_eq!(
        same_cut.transcript().revision(),
        original_cut.transcript().revision()
    );
    assert_ne!(same_cut.episode(), original_cut.episode());
    let mut copy = alternate.load(m, root)?;
    copy.metadata = original.metadata.clone();
    copy.metadata.copy.title = "Field notes on type".into();
    copy.metadata.copy.description = "A closer look at type hierarchy.".into();
    let revision = same_cut.revision(&copy.metadata)?;
    let reviewed = alternate.save(m, root, &same_cut, copy, Some(&revision))?;
    let restored = alternate.load(m, root)?;
    assert_eq!(restored.reviewed(), reviewed.reviewed());
    assert_eq!(restored.metadata.copy.title, "Field notes on type");
    assert_eq!(
        restored.metadata.copy.description,
        "A closer look at type hierarchy."
    );
    assert!(
        alternate
            .thumbnail_draft(m, root, &same_cut)?
            .is_some_and(|d| d.current)
    );
    assert!(alternate.upload_progress(m, root)?.is_none());
    assert!(
        alternate
            .run_private(m, root, api, receipt, |_| {})
            .is_err()
    );
    assert_eq!(fs::read(main.file(m)?)?, release);
    assert_eq!(fs::read(main.job_path(m)?)?, job);
    Ok(())
}
