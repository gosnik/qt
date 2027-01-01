use super::*;
use std::{fs, path::Path};

// Exercise the private export helper with a previously prepared preview.
fn export_preview(prepared: &Prepared, root: &Path, reviewed: &str) -> Result<std::path::PathBuf> {
    ensure!(
        prepared.revision() == reviewed,
        "Review this carousel before export"
    );
    Prepared::export(root, prepared.draft(), None, reviewed)
}

pub(super) fn image_file(path: &Path, seed: u8) -> anyhow::Result<()> {
    let image = image::RgbImage::from_fn(640, 320, |x, y| {
        image::Rgb([
            ((x / 3 + u32::from(seed)) % 256) as u8,
            ((y / 2 + u32::from(seed) * 2) % 256) as u8,
            ((x / 7 + y / 3 + u32::from(seed) * 3) % 256) as u8,
        ])
    });
    image.save_with_format(path, image::ImageFormat::Jpeg)?;
    Ok(())
}

#[test]
fn local_release_binds_order_crop_copy_and_exact_assets() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    for (name, seed) in [("one.jpg", 10), ("two.jpg", 50), ("three.jpg", 90)] {
        image_file(&root.join(name), seed)?;
    }
    let draft = Draft {
        brief: "Design notes".into(),
        caption: "Three design observations.".into(),
        disclosure: "Original artwork".into(),
        account: "studio".into(),
        cards: [
            Card {
                source: "one.jpg".into(),
                alt: "First".into(),
                purpose: String::new(),
                x: 0,
                y: 500,
            },
            Card {
                source: "two.jpg".into(),
                alt: "Second".into(),
                purpose: String::new(),
                x: 500,
                y: 500,
            },
            Card {
                source: "three.jpg".into(),
                alt: "Third".into(),
                purpose: String::new(),
                x: 1000,
                y: 500,
            },
        ],
    };
    let prepared = prepare(root, &draft)?;
    let revision = prepared.revision().to_owned();
    let expected: Vec<Vec<u8>> = (0..3).map(|i| prepared.jpeg(i).unwrap().to_vec()).collect();
    assert!(prepared.jpeg(3).is_none());
    assert_ne!(expected[0], expected[1]);
    assert_ne!(expected[1], expected[2]);
    let mut recropped = draft.clone();
    recropped.cards[0].x = 1000;
    let crop = prepare(root, &recropped)?;
    assert_ne!(crop.jpeg(0).unwrap(), prepared.jpeg(0).unwrap());
    assert_ne!(crop.revision(), revision);
    let mut changed = draft.clone();
    changed.caption = "Edited caption".into();
    let changed = prepare(root, &changed)?;
    assert_ne!(changed.revision(), revision);
    assert!(export_preview(&changed, root, &revision).is_err());
    let mut reordered = draft.clone();
    reordered.cards.swap(0, 2);
    assert_ne!(prepare(root, &reordered)?.revision(), revision);
    let folder = export_preview(&prepared, root, &revision)?;
    for (i, name) in ["01.jpg", "02.jpg", "03.jpg"].iter().enumerate() {
        assert_eq!(fs::read(folder.join(name))?, expected[i]);
    }
    assert!(fs::read_to_string(folder.join("caption.txt"))?.contains("Three design observations."));
    let alt: serde_json::Value = serde_json::from_slice(&fs::read(folder.join("alt.json"))?)?;
    assert_eq!(alt, serde_json::json!(["First", "Second", "Third"]));
    assert!(export_preview(&prepared, root, &revision).is_err());
    image_file(&root.join("one.jpg"), 120)?;
    assert!(export_preview(&prepared, root, &revision).is_err());
    assert_ne!(prepare(root, &draft)?.revision(), revision);
    Ok(())
}

#[test]
fn guarded_sources_reject_escape_hidden_and_symlinks() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    image_file(&root.join("ok.jpg"), 10)?;
    image_file(&root.join(".hidden.jpg"), 20)?;
    let card = Card {
        source: "ok.jpg".into(),
        alt: "Image".into(),
        purpose: String::new(),
        x: 500,
        y: 500,
    };
    let mut draft = Draft {
        brief: "Brief".into(),
        caption: "Caption".into(),
        disclosure: "None".into(),
        account: "studio".into(),
        cards: [card.clone(), card.clone(), card],
    };
    prepare(root, &draft)?;
    for path in ["../ok.jpg", ".hidden.jpg", "/etc/passwd", "missing.jpg"] {
        draft.cards[0].source = path.into();
        assert!(prepare(root, &draft).is_err(), "{path}");
    }
    draft.cards[0].source = "ok.jpg".into();
    draft.cards[0].x = 1001;
    assert!(prepare(root, &draft).is_err());
    #[cfg(unix)]
    {
        let _socket = std::os::unix::net::UnixListener::bind(root.join("socket.jpg"))?;
        draft.cards[0].source = "socket.jpg".into();
        draft.cards[0].x = 500;
        assert!(prepare(root, &draft).is_err());
        std::os::unix::fs::symlink(root.join("ok.jpg"), root.join("link.jpg"))?;
        draft.cards[0].source = "link.jpg".into();
        draft.cards[0].x = 500;
        assert!(prepare(root, &draft).is_err());
    }
    Ok(())
}

#[test]
fn reviewed_package_release_survives_restart_and_refuses_stale_or_changed_assets()
-> anyhow::Result<()> {
    use crate::workbench::{Manager, digest, pack};
    use qt_core::AgentHome;
    use std::collections::BTreeSet;
    let tmp = tempfile::tempdir()?;
    let home = AgentHome::new(tmp.path().join("home"));
    let manager = Manager::new(&home);
    let restarted = Manager::new(&home);
    let project = tmp.path().join("project");
    fs::create_dir(&project)?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram");
    let bytes = pack::pack(&source)?;
    let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&hash, true)?;
    let wb = manager.activate(&project, &hash, BTreeSet::from(["instagram.ui".into()]))?;
    let binding = wb.instagram_binding().unwrap().clone();
    for (name, seed) in [("one.jpg", 10), ("two.jpg", 50), ("three.jpg", 90)] {
        image_file(&project.join(name), seed)?;
    }
    let card = Card {
        source: "one.jpg".into(),
        alt: "First".into(),
        purpose: String::new(),
        x: 500,
        y: 500,
    };
    let mut draft = Draft {
        brief: "Design notes".into(),
        caption: "Caption".into(),
        disclosure: "Original".into(),
        account: "studio".into(),
        cards: [
            card.clone(),
            Card {
                source: "two.jpg".into(),
                alt: "Second".into(),
                ..card.clone()
            },
            Card {
                source: "three.jpg".into(),
                alt: "Third".into(),
                ..card
            },
        ],
    };
    let revision = prepare(&project, &draft)?.revision().to_owned();
    let initial = binding.load(&manager, &project)?;
    let saved = binding.save(&manager, &project, &draft, initial.version, Some(&revision))?;
    let restored = binding.load(&restarted, &project)?;
    assert_eq!(restored.version, saved.version);
    assert_eq!(restored.reviewed.as_deref(), Some(revision.as_str()));
    assert!(
        binding
            .save(&restarted, &project, &draft, initial.version, None)
            .is_err()
    );
    draft.caption = "Changed caption".into();
    assert!(
        binding
            .save(
                &restarted,
                &project,
                &draft,
                restored.version,
                Some(&revision)
            )
            .is_err()
    );
    let newer = prepare(&project, &draft)?.revision().to_owned();
    let updated = binding.save(&restarted, &project, &draft, restored.version, Some(&newer))?;
    binding.with_current_draft(&manager, &project, updated.version, || Ok(()))?;
    assert!(
        binding
            .with_current_draft(
                &manager,
                &project,
                saved.version,
                || -> anyhow::Result<()> { panic!("stale draft dispatched") }
            )
            .is_err()
    );
    image_file(&project.join("one.jpg"), 120)?;
    assert!(binding.export(&manager, &project, updated.version).is_err());
    restarted.enable(&hash, false)?;
    assert!(
        binding
            .with_current_draft(
                &manager,
                &project,
                updated.version,
                || -> anyhow::Result<()> { panic!("disabled package dispatched") }
            )
            .is_err()
    );
    assert!(binding.load(&manager, &project).is_err());
    assert!(binding.export(&manager, &project, updated.version).is_err());
    Ok(())
}

#[test]
fn story_preview_and_export_are_cropped_reviewed_and_scoped() -> anyhow::Result<()> {
    use crate::workbench::{Manager, digest, pack};
    use qt_core::AgentHome;
    use std::collections::BTreeSet;
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    fs::create_dir(&project)?;
    let manager = Manager::new(&AgentHome::new(tmp.path().join("home")));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram");
    let bytes = pack::pack(&source)?;
    let pin = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&pin, true)?;
    let wb = manager.activate(&project, &pin, BTreeSet::from(["instagram.ui".into()]))?;
    let binding = wb.instagram_binding().unwrap().clone();
    image_file(&project.join("one.jpg"), 10)?;
    let carousel = Draft {
        brief: "Brief".into(),
        caption: "Carousel".into(),
        disclosure: "none".into(),
        account: "studio".into(),
        cards: std::array::from_fn(|i| Card {
            source: "one.jpg".into(),
            alt: format!("Card {i}"),
            purpose: String::new(),
            x: 500,
            y: 500,
        }),
    };
    let initial = binding.load(&manager, &project)?;
    let prepared = prepare(&project, &carousel)?;
    let reviewed = prepared.revision().to_owned();
    let saved = binding.save(
        &manager,
        &project,
        &carousel,
        initial.version,
        Some(&reviewed),
    )?;
    let mut session = binding.open_story(&manager, &project, saved.version, 0)?;
    let other = Manager::new(&AgentHome::new(tmp.path().join("home")));
    session.draft.x = 270;
    session.draft.description.clear();
    assert!(!session.needs_decision());
    session = binding.save_story(&manager, &project, &session)?;
    assert!(session.saved());
    assert!(binding.preview_story(&manager, &project, &session).is_err());
    let mut resumed = binding.open_story(&other, &project, saved.version, 0)?;
    assert_eq!(resumed.draft, session.draft);
    assert!(resumed.saved());
    let other_card = binding.open_story(&manager, &project, saved.version, 1)?;
    assert!(!other_card.saved());
    assert_eq!(other_card.draft.x, 500);
    let named = binding.add_campaign(&manager, &project, "Summer")?.binding;
    let named_save = named.save(&manager, &project, &carousel, 0, None)?;
    assert_eq!(named_save.version, saved.version);
    assert!(
        !named
            .open_story(&manager, &project, named_save.version, 0)?
            .saved()
    );
    assert!(named.save_story(&manager, &project, &resumed).is_err());
    session.draft.description = "Other window".into();
    session.draft.caption = "Old caption".into();
    let stale = binding.preview_story(&manager, &project, &session)?;
    resumed.draft.caption = "Story caption".into();
    resumed.draft.description = "Story description".into();
    resumed.draft.x = 500;
    let shot = binding.save_story(&other, &project, &resumed)?;
    assert!(binding.save_story(&manager, &project, &session).is_err());
    assert!(
        binding
            .export_story(&manager, &project, &session, &stale.revision)
            .is_err()
    );
    assert_eq!(
        binding
            .open_story(&manager, &project, saved.version, 0)?
            .draft,
        shot.draft
    );
    let preview = binding.preview_story(&manager, &project, &shot)?;
    let reopened = binding.open_story(&other, &project, saved.version, 0)?;
    assert!(
        binding
            .export_story(&other, &project, &reopened, &preview.revision)
            .is_err()
    );
    let own_review = binding.preview_story(&other, &project, &reopened)?;
    assert_eq!(own_review.jpeg, preview.jpeg);
    let jpeg = image::load_from_memory(&preview.jpeg)?.into_rgb8();
    assert_eq!(jpeg.dimensions(), (180, 320));
    let mut left = shot.clone();
    left.draft.x = 0;
    let portrait = binding.preview_story(&manager, &project, &left)?;
    let frame = image::load_from_memory(&portrait.jpeg)?.into_rgb8();
    assert!(frame.get_pixel(5, 5)[0] < 20 && jpeg.get_pixel(5, 5)[0] > 70);
    assert!(
        binding
            .export_story(&manager, &project, &shot, &portrait.revision)
            .is_err()
    );
    let mut changed = shot.clone();
    changed.draft.description.push('!');
    assert!(
        binding
            .export_story(&manager, &project, &changed, &preview.revision)
            .is_err()
    );
    changed.draft.caption.clear();
    assert!(binding.preview_story(&manager, &project, &changed).is_err());
    let output = binding.export_story(&manager, &project, &shot, &preview.revision)?;
    assert!(
        binding
            .export_story(&other, &project, &reopened, &own_review.revision)
            .is_err()
    );
    assert_eq!(fs::read(output.join("story.jpg"))?, preview.jpeg);
    assert_eq!(
        fs::read_to_string(output.join("caption.txt"))?,
        shot.draft.caption
    );
    assert_eq!(
        fs::read_to_string(output.join("description.txt"))?,
        shot.draft.description
    );
    assert_eq!(fs::read_dir(&output)?.count(), 3);
    assert!(
        binding
            .export_story(&manager, &project, &shot, &preview.revision)
            .is_err()
    );
    let current = binding.load(&manager, &project)?;
    assert_eq!(current.draft, saved.draft);
    assert_eq!(current.reviewed, saved.reviewed);
    assert_eq!(current.version, saved.version);
    image_file(&project.join("one.jpg"), 99)?;
    assert!(
        binding
            .export_story(&manager, &project, &left, &portrait.revision)
            .is_err()
    );
    let mut replaced = binding.open_story(&manager, &project, saved.version, 0)?;
    assert!(replaced.needs_decision());
    assert!(binding.save_story(&manager, &project, &replaced).is_err());
    assert!(
        binding
            .preview_story(&manager, &project, &replaced)
            .is_err()
    );
    let mut fresh = replaced.clone();
    fresh.resume(false);
    assert!(fresh.draft.caption.is_empty() && !fresh.saved());
    replaced.resume(true);
    assert_eq!(replaced.draft, shot.draft);
    assert!(!replaced.saved());
    assert_ne!(
        binding
            .preview_story(&manager, &project, &replaced)?
            .revision,
        preview.revision
    );
    let replaced = binding.save_story(&manager, &project, &replaced)?;
    let new = binding.save(&manager, &project, &carousel, saved.version, None)?;
    assert!(
        binding
            .preview_story(&manager, &project, &replaced)
            .is_err()
    );
    let mut left = binding.open_story(&manager, &project, new.version, 0)?;
    assert!(left.needs_decision());
    left.resume(true);
    let portrait = binding.preview_story(&manager, &project, &left)?;
    manager.enable(&pin, false)?;
    assert!(
        binding
            .open_story(&manager, &project, new.version, 0)
            .is_err()
    );
    assert!(binding.save_story(&manager, &project, &left).is_err());
    assert!(binding.preview_story(&manager, &project, &left).is_err());
    assert!(
        binding
            .export_story(&manager, &project, &left, &portrait.revision)
            .is_err()
    );
    Ok(())
}

#[test]
fn finished_reel_review_exports_exact_media_and_rejects_drift() -> anyhow::Result<()> {
    let Some(fixture) = std::env::var_os("QT_REEL_FIXTURE") else {
        return Ok(());
    };
    use crate::workbench::{Manager, digest, pack};
    use qt_core::AgentHome;
    use std::collections::BTreeSet;
    let tmp = tempfile::tempdir()?;
    let project = tmp.path().join("project");
    fs::create_dir(&project)?;
    for name in ["reel.mp4", "reel.srt"] {
        fs::copy(Path::new(&fixture).join(name), project.join(name))?;
    }
    image_file(&project.join("one.jpg"), 10)?;
    let manager = Manager::new(&AgentHome::new(tmp.path().join("home")));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram");
    let bytes = pack::pack(&source)?;
    let pin = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&pin, true)?;
    let wb = manager.activate(&project, &pin, BTreeSet::from(["instagram.ui".into()]))?;
    let binding = wb.instagram_binding().unwrap().clone();
    let draft = Draft {
        brief: "Brief".into(),
        caption: "Carousel".into(),
        disclosure: "none".into(),
        account: "studio".into(),
        cards: std::array::from_fn(|_| Card {
            source: "one.jpg".into(),
            alt: "Card".into(),
            purpose: String::new(),
            x: 500,
            y: 500,
        }),
    };
    let record = binding.load(&manager, &project)?;
    let prepared = prepare(&project, &draft)?;
    let reviewed = prepared.revision().to_owned();
    let saved = binding.save(&manager, &project, &draft, record.version, Some(&reviewed))?;
    let mut finish = finish::Draft {
        video: "reel.mp4".into(),
        subtitles: "reel.srt".into(),
        cover_ms: 2_000,
        caption: "Finished caption".into(),
        description: "Finished description".into(),
    };
    for (file, reason) in [
        ("rotated.mp4", "Rotated reels"),
        ("two-tracks.mp4", "single video"),
        ("landscape.mp4", "unrotated 9:16"),
    ] {
        fs::copy(Path::new(&fixture).join(file), project.join(file))?;
        let mut invalid = finish.clone();
        invalid.video = file.into();
        invalid.cover_ms = 0;
        let Err(error) = binding.review_reel(&manager, &project, saved.version, &invalid) else {
            anyhow::bail!("Unexpectedly accepted {file}");
        };
        assert!(error.to_string().contains(reason), "{file}: {error:#}");
    }
    let review = binding.review_reel(&manager, &project, saved.version, &finish)?;
    assert_eq!(review.duration_ms, 6_000);
    assert!(!review.cover.is_empty());
    let named = binding.add_campaign(&manager, &project, "Coast")?.binding;
    named.save(&manager, &project, &draft, 0, None)?;
    assert!(
        named
            .export_finished_reel(&manager, &project, &review)
            .is_err()
    );
    let video = fs::read(project.join("reel.mp4"))?;
    fs::write(project.join("reel.mp4"), b"changed")?;
    assert!(
        binding
            .export_finished_reel(&manager, &project, &review)
            .is_err()
    );
    fs::write(project.join("reel.mp4"), video)?;
    let output = binding.export_finished_reel(&manager, &project, &review)?;
    assert_eq!(fs::read_dir(&output)?.count(), 5);
    assert_eq!(fs::read(output.join("cover.jpg"))?, review.cover);
    assert_eq!(
        fs::read(output.join("captions.srt"))?,
        fs::read(project.join("reel.srt"))?
    );
    let untouched = binding.load(&manager, &project)?;
    assert_eq!(
        (untouched.version, untouched.reviewed, untouched.draft),
        (saved.version, saved.reviewed, draft.clone())
    );
    for name in [
        "reel.mp4",
        "cover.jpg",
        "captions.srt",
        "caption.txt",
        "description.txt",
    ] {
        assert!(output.join(name).is_file(), "{name}");
    }
    assert_eq!(
        fs::read(output.join("reel.mp4"))?,
        fs::read(project.join("reel.mp4"))?
    );
    assert_eq!(
        fs::read_to_string(output.join("caption.txt"))?,
        "Finished caption"
    );
    assert_eq!(
        fs::read_to_string(output.join("description.txt"))?,
        "Finished description"
    );
    assert!(
        binding
            .export_finished_reel(&manager, &project, &review)
            .is_err()
    );
    finish.cover_ms = 9_000;
    assert!(
        binding
            .review_reel(&manager, &project, saved.version, &finish)
            .is_err()
    );
    let mut changed = finish.clone();
    changed.cover_ms = 2_000;
    changed.caption.push('!');
    let fresh = binding.review_reel(&manager, &project, saved.version, &changed)?;
    fs::write(project.join("reel.srt"), b"changed")?;
    assert!(
        binding
            .export_finished_reel(&manager, &project, &fresh)
            .is_err()
    );
    fs::copy(
        Path::new(&fixture).join("reel.srt"),
        project.join("reel.srt"),
    )?;
    let next = binding.save(&manager, &project, &draft, saved.version, None)?;
    assert!(
        binding
            .export_finished_reel(&manager, &project, &fresh)
            .is_err()
    );
    let fresh = binding.review_reel(&manager, &project, next.version, &changed)?;
    manager.enable(&pin, false)?;
    assert!(
        binding
            .export_finished_reel(&manager, &project, &fresh)
            .is_err()
    );

    assert!(
        binding
            .review_reel(&manager, &project, saved.version, &changed)
            .is_err()
    );
    Ok(())
}

#[test]
fn private_card_purpose_preserves_legacy_revisions_and_stays_out_of_exports() -> Result<()> {
    #[derive(Serialize)]
    struct LegacyCard<'a> {
        source: &'a str,
        alt: &'a str,
        x: u16,
        y: u16,
    }
    #[derive(Serialize)]
    struct LegacyDraft<'a> {
        brief: &'a str,
        account: &'a str,
        caption: &'a str,
        disclosure: &'a str,
        cards: [LegacyCard<'a>; 3],
    }
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    for (name, seed) in [("one.jpg", 10), ("two.jpg", 50), ("three.jpg", 90)] {
        image_file(&root.join(name), seed)?;
    }
    let mut draft = Draft {
        brief: "Design notes".into(),
        account: "studio".into(),
        caption: "Three observations".into(),
        disclosure: "Original".into(),
        cards: ["one.jpg", "two.jpg", "three.jpg"].map(|source| Card {
            source: source.into(),
            alt: format!("Description {source}"),
            ..Default::default()
        }),
    };
    let legacy = LegacyDraft {
        brief: &draft.brief,
        account: &draft.account,
        caption: &draft.caption,
        disclosure: &draft.disclosure,
        cards: draft.cards.each_ref().map(|c| LegacyCard {
            source: &c.source,
            alt: &c.alt,
            x: c.x,
            y: c.y,
        }),
    };
    assert_eq!(serde_json::to_vec(&draft)?, serde_json::to_vec(&legacy)?);
    let prepared = prepare(root, &draft)?;
    let hashes = prepared
        .photos
        .each_ref()
        .map(|p| (&p.source_hash, digest(&p.jpeg)));
    let legacy_revision = digest(&serde_json::to_vec(&(
        "instagram.carousel.v1",
        root.canonicalize()?,
        legacy,
        hashes,
    ))?);
    assert_eq!(prepared.revision(), legacy_revision);
    let legacy_json = serde_json::to_vec(&draft)?;
    let restored: Draft = serde_json::from_slice(&legacy_json)?;
    assert!(restored.cards.iter().all(|c| c.purpose.is_empty()));

    draft.cards[0].purpose = "PRIVATE-PURPOSE-ONE".into();
    draft.cards[1].purpose = "PRIVATE-PURPOSE-TWO".into();
    draft.cards.swap(0, 1);
    assert_eq!(draft.cards[0].purpose, "PRIVATE-PURPOSE-TWO");
    let prepared = prepare(root, &draft)?;
    assert_ne!(prepared.revision(), legacy_revision);
    let export = export_preview(&prepared, root, prepared.revision())?;
    for name in ["caption.txt", "alt.json", "release.json"] {
        let text = fs::read_to_string(export.join(name))?;
        assert!(!text.contains("PRIVATE-PURPOSE"));
    }
    for name in ["01.jpg", "02.jpg", "03.jpg"] {
        let bytes = fs::read(export.join(name))?;
        assert!(
            !bytes
                .windows(b"PRIVATE-PURPOSE".len())
                .any(|s| s == b"PRIVATE-PURPOSE")
        );
    }
    for purpose in ["a\0b".into(), "x".repeat(16 * 1024 + 1)] {
        draft.cards[0].purpose = purpose;
        assert!(prepare(root, &draft).is_err());
    }
    draft.cards[0].purpose = "x".repeat(16 * 1024);
    assert!(prepare(root, &draft).is_ok());
    Ok(())
}

#[test]
fn account_guides_are_private_scoped_and_revision_checked() -> anyhow::Result<()> {
    use super::guides::Guide;
    use crate::workbench::{Manager, digest, pack};
    use qt_core::AgentHome;
    use std::collections::BTreeSet;
    let tmp = tempfile::tempdir()?;
    let home = AgentHome::new(tmp.path().join("home"));
    let manager = Manager::new(&home);
    let restarted = Manager::new(&home);
    let project = tmp.path().join("project");
    let other = tmp.path().join("other");
    fs::create_dir(&project)?;
    fs::create_dir(&other)?;
    let package = pack::pack(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
    )?;
    let hash = manager.install_pinned(&package, &digest(&package))?;
    manager.enable(&hash, true)?;
    let binding = manager
        .activate(&project, &hash, BTreeSet::from(["instagram.ui".into()]))?
        .instagram_binding()
        .unwrap()
        .clone();
    let another = manager
        .activate(&other, &hash, BTreeSet::from(["instagram.ui".into()]))?
        .instagram_binding()
        .unwrap()
        .clone();
    let mut guide = Guide::new("studio".into(), "Launch".into());
    guide.brief = "A new release".into();
    guide.voice = "PRIVATE VOICE".into();
    guide.visual = "PRIVATE VISUAL".into();
    guide.purposes = ["hook".into(), "detail".into(), "invitation".into()];
    let saved = binding
        .save_guide(&manager, &project, guide.clone())?
        .remove(0);
    assert_eq!(saved.version(), 1);
    assert_eq!(binding.guides(&restarted, &project)?, vec![saved.clone()]);
    assert!(another.guides(&manager, &other)?.is_empty());
    assert!(another.save_guide(&manager, &other, saved.clone()).is_err());
    let other_account = Guide::new("other".into(), "Launch".into());
    binding.save_guide(&manager, &project, other_account)?;
    let mut forged = saved.clone();
    forged.account = "other".into();
    assert!(binding.save_guide(&manager, &project, forged).is_err());
    let mut draft = binding.load(&manager, &project)?;
    draft.draft.account = "studio".into();
    draft.draft.cards[1].purpose = "authored".into();
    draft.draft.cards[0].source = "photo.jpg".into();
    draft.draft.cards[0].x = 250;
    draft.draft.caption = "caption".into();
    draft.reviewed = Some("unchanged approval".into());
    let applied = binding.apply_guide(&manager, &project, draft.clone(), &saved)?;
    assert_eq!(applied.draft.brief, "A new release");
    assert_eq!(
        applied.draft.cards.each_ref().map(|c| c.purpose.as_str()),
        ["hook", "authored", "invitation"]
    );
    assert_eq!(applied.draft.cards[0].source, "photo.jpg");
    assert_eq!(applied.draft.cards[0].x, 250);
    assert_eq!(applied.draft.caption, "caption");
    assert_eq!(applied.reviewed, draft.reviewed);
    assert_eq!(binding.load(&manager, &project)?.draft.brief, "");
    assert!(
        another
            .apply_guide(&manager, &other, draft.clone(), &saved)
            .is_err()
    );
    let encoded = serde_json::to_string(&applied.draft)?;
    assert!(!encoded.contains("PRIVATE VOICE") && !encoded.contains("PRIVATE VISUAL"));
    let mut ready = draft.clone();
    ready.draft.brief = "authored brief".into();
    ready.draft.disclosure = "original images".into();
    for (i, card) in ready.draft.cards.iter_mut().enumerate() {
        card.source = format!("card{i}.jpg");
        card.alt = format!("card {i}");
        card.purpose = "authored".into();
        image_file(&project.join(&card.source), i as u8)?;
    }
    let before = prepare(&project, &ready.draft)?;
    let after = binding.apply_guide(&manager, &project, ready.clone(), &saved)?;
    let prepared = prepare(&project, &after.draft)?;
    assert_eq!(before.revision(), prepared.revision());
    let export = export_preview(&prepared, &project, prepared.revision())?;
    for name in ["release.json", "caption.txt", "alt.json"] {
        let text = fs::read_to_string(export.join(name))?;
        assert!(!text.contains("PRIVATE VOICE") && !text.contains("PRIVATE VISUAL"));
    }
    let mut wrong = draft.clone();
    wrong.draft.account = "Studio".into();
    assert!(
        binding
            .apply_guide(&manager, &project, wrong, &saved)
            .is_err()
    );
    // Old records omit the optional layout entirely.
    let old = serde_json::to_value(&saved)?;
    assert!(old.get("layout").is_none());
    let legacy: Guide = serde_json::from_value(old)?;
    assert_eq!(legacy.layout, None);
    assert!(
        binding
            .apply_layout(&manager, &project, draft.clone(), &saved)
            .is_err()
    );
    let mut invalid = saved.clone();
    invalid.layout = Some([(1001, 0), (0, 0), (0, 0)]);
    assert!(binding.save_guide(&manager, &project, invalid).is_err());
    let mut with_layout = saved.clone();
    with_layout.layout = Some([(0, 1000), (250, 750), (1000, 0)]);
    let laid = binding
        .save_guide(&manager, &project, with_layout)?
        .into_iter()
        .find(|g| g.account == "studio")
        .unwrap();
    let applied_layout = binding.apply_layout(&manager, &project, ready.clone(), &laid)?;
    assert_eq!(
        applied_layout.draft.cards.each_ref().map(|c| (c.x, c.y)),
        [(0, 1000), (250, 750), (1000, 0)]
    );
    let mut expected = ready.draft.clone();
    for (card, (x, y)) in expected
        .cards
        .iter_mut()
        .zip([(0, 1000), (250, 750), (1000, 0)])
    {
        card.x = x;
        card.y = y;
    }
    assert_eq!(applied_layout.draft, expected);
    assert_eq!(applied_layout.reviewed, ready.reviewed);
    let mut wrong_layout = ready.clone();
    wrong_layout.draft.account = "other".into();
    assert!(
        binding
            .apply_layout(&manager, &project, wrong_layout, &laid)
            .is_err()
    );
    assert!(
        binding
            .apply_layout(&manager, &project, ready.clone(), &saved)
            .is_err()
    );
    let mut removed = laid.clone();
    removed.layout = None;
    let removed = binding
        .save_guide(&manager, &project, removed)?
        .into_iter()
        .find(|g| g.account == "studio")
        .unwrap();
    assert!(
        binding
            .apply_layout(&manager, &project, ready.clone(), &laid)
            .is_err()
    );
    assert!(
        binding
            .apply_layout(&manager, &project, ready.clone(), &removed)
            .is_err()
    );
    let mut changed = removed;
    changed.voice = "Revised".into();
    binding.save_guide(&restarted, &project, changed)?;
    assert!(
        binding
            .apply_guide(&manager, &project, draft.clone(), &saved)
            .is_err()
    );
    assert!(
        binding
            .save_guide(&manager, &project, saved.clone())
            .is_err()
    );
    let latest = binding
        .guides(&manager, &project)?
        .into_iter()
        .find(|g| g.account == "studio")
        .unwrap();
    binding.save(&manager, &project, &draft.draft, draft.version, None)?;
    assert!(
        binding
            .apply_guide(&manager, &project, draft, &latest)
            .is_err()
    );
    assert!(
        binding
            .apply_layout(&manager, &project, ready.clone(), &laid)
            .is_err()
    );
    restarted.enable(&hash, false)?;
    assert!(binding.guides(&manager, &project).is_err());
    assert!(
        binding
            .apply_layout(&manager, &project, ready, &laid)
            .is_err()
    );
    assert!(binding.save_guide(&manager, &project, guide).is_err());
    Ok(())
}
