use super::*;
use crate::workbench::{instagram::tests::image_file, pack};
use qt_core::AgentHome;
use serde_json::{Value, json};

#[tokio::test]
async fn local_progress_validates_campaign_review_and_receipt_without_service_calls() -> Result<()>
{
    tokio::task::spawn_blocking(|| -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path().join("home"));
        let manager = Manager::new(&home);
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        let package = pack::pack(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
        )?;
        let pin = manager.install_pinned(&package, &digest(&package))?;
        manager.enable(&pin, true)?;
        let wb = manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
        let main = wb
            .instagram_binding()
            .context("Missing Instagram surface")?;
        let mut draft = Draft {
            brief: "Design".into(),
            caption: "Colour studies".into(),
            account: "studio".into(),
            disclosure: "none".into(),
            ..Default::default()
        };
        for (i, card) in draft.cards.iter_mut().enumerate() {
            card.source = format!("{i}.jpg");
            card.alt = format!("Study {i}");
            image_file(&root.join(&card.source), i as u8 * 60)?;
        }
        let photos = main.preview(&manager, &root, &draft)?;
        let record = main.save(&manager, &root, &draft, 0, Some(photos.revision()))?;
        let api = mock::Mock::start();
        let account = api.account()?;
        assert!(main.publication_progress(&manager, &root)?.is_none());
        main.approve_publication(
            &manager,
            &root,
            &api,
            Approval {
                version: record.version,
                revision: photos.revision(),
                account: &account,
                staging_origin: &api.base,
            },
        )?;
        let path = main.publication_path(&manager)?;
        let progress = || main.publication_progress(&manager, &root);
        assert_eq!(progress()?.unwrap().phase, "Approved");
        let mut job = read::<Option<Job>>(&path)?.context("Missing publication")?;
        job.children = vec!["child1".into()];
        let expiry = unix_seconds()? + 900;
        job.staged_until = [expiry, expiry, 0];
        let retained_key = job.staging_key(0)?;
        let orphan_key = job.staging_key(1)?;
        write(&path, &job)?;
        let pending = progress()?.unwrap();
        assert_eq!(pending.phase, "Cleanup pending");
        main.cleanup_displayed_publication(&manager, &root, &api, &pending)?;
        let cleaned = read::<Option<Job>>(&path)?.context("Missing publication")?;
        assert_eq!(cleaned.staged_until, [expiry, 0, 0]);
        {
            let state = api.state.lock().unwrap();
            assert_eq!(state.retire_requests, [orphan_key]);
            assert!(!state.retire_requests.contains(&retained_key));
            assert!(
                state.stage_requests.is_empty()
                    && state.children.is_empty()
                    && state.parents.is_empty()
                    && state.posts == 0
            );
        }
        job.staged_until = cleaned.staged_until;
        assert_eq!(progress()?.unwrap().phase, "Preparing");
        job.children = vec!["child1".into(), "child2".into(), "child3".into()];
        job.parent = Some("parent1".into());
        write(&path, &job)?;
        assert_eq!(progress()?.unwrap().phase, "Processing");
        job.attempted = true;
        job.post = Some("post88".into());
        write(&path, &job)?;
        let pending = progress()?.unwrap();
        assert_eq!(pending.phase, "Reconciling");
        assert_eq!(pending.post_id, None);
        let receipt = Receipt {
            id: "post88".into(),
            account: account.id.clone(),
            permalink: "https://example.com/p/post88".into(),
            children: job.children.clone(),
            caption: draft.caption.clone(),
            alt: Some(draft.cards.each_ref().map(|c| c.alt.clone()).to_vec()),
        };
        job.receipt = Some(receipt.clone());
        write(&path, &job)?;
        let complete = progress()?.unwrap();
        assert_eq!(complete.phase, "Published");
        assert_eq!(complete.post_id.as_deref(), Some("post88"));
        assert!(!complete.superseded);
        assert_eq!(main.receipt(&manager, &root)?, Some(receipt.clone()));
        // A legacy completed record remains readable, without rewriting its old origin.
        let origin = job.staging.clone();
        job.staging = "https://legacy.example/stage?old-signature=1".into();
        write(&path, &job)?;
        let legacy_bytes = fs::read(&path)?;
        assert_eq!(
            main.run_publication(&manager, &root, &api)?,
            Outcome::Verified(receipt.clone())
        );
        assert_eq!(fs::read(&path)?, legacy_bytes);
        job.staging = origin;
        for field in ["caption", "account", "order", "alt"] {
            let bad = job.receipt.as_mut().unwrap();
            match field {
                "caption" => bad.caption.push('!'),
                "account" => bad.account.push('!'),
                "order" => bad.children.swap(0, 1),
                "alt" => bad.alt.as_mut().unwrap().swap(0, 1),
                _ => unreachable!(),
            }
            write(&path, &job)?;
            assert!(progress().is_err(), "{field}");
            assert!(main.receipt(&manager, &root).is_err(), "{field}");
            assert!(
                main.run_publication(&manager, &root, &api).is_err(),
                "{field}"
            );
            job.receipt = Some(receipt.clone());
        }
        write(&path, &job)?;
        let named = main.add_campaign(&manager, &root, "Autumn")?.binding;
        let named_path = named.publication_path(&manager)?;
        fs::create_dir_all(named_path.parent().context("Missing campaign directory")?)?;
        fs::copy(&path, &named_path)?;
        assert!(named.publication_progress(&manager, &root).is_err());
        assert!(named.receipt(&manager, &root).is_err());
        assert!(named.run_publication(&manager, &root, &api).is_err());
        let mut wrong_project = serde_json::to_value(&job)?;
        wrong_project["project"] = serde_json::json!("0".repeat(64));
        write(&path, &wrong_project)?;
        assert!(progress().is_err());
        // Pre-queue Main records have neither scope field.
        let mut legacy = serde_json::to_value(&job)?;
        legacy.as_object_mut().unwrap().remove("campaign");
        legacy.as_object_mut().unwrap().remove("project");
        write(&path, &legacy)?;
        assert_eq!(progress()?.unwrap().phase, "Published");
        write(&path, &job)?;
        draft.caption = "New draft".into();
        main.save(&manager, &root, &draft, record.version, None)?;
        assert!(progress()?.unwrap().superseded);
        assert_eq!(main.receipt(&manager, &root)?, Some(receipt));
        write(
            &main
                .0
                .file(&manager, "instagram")?
                .with_extension("campaigns.json"),
            &serde_json::json!([]),
        )?;
        assert!(named.publication_progress(&manager, &root).is_err());
        manager.enable(&pin, false)?;
        assert!(progress().is_err());
        assert_eq!(api.state.lock().unwrap().posts, 0);
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn reviewed_carousel_reconciles_one_post_after_lost_reply() -> Result<()> {
    tokio::task::spawn_blocking(exercise).await?
}
fn exercise() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = AgentHome::new(temp.path().join("home"));
    let m = Manager::new(&home);
    let root = &temp.path().join("project");
    fs::create_dir(root)?;
    let package = pack::pack(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
    )?;
    let pin = m.install_pinned(&package, &digest(&package))?;
    m.enable(&pin, true)?;
    let wb = m.activate(root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
    let b = wb.instagram_binding().unwrap();
    let api = mock::Mock::start();
    let mut draft = Draft {
        brief: "Three colours".into(),
        caption: "Initial caption".into(),
        account: "studio".into(),
        disclosure: "none".into(),
        ..Default::default()
    };
    for (i, card) in draft.cards.iter_mut().enumerate() {
        card.source = format!("{i}.jpg");
        card.alt = format!("Study {i}");
        card.purpose = format!("PRIVATE-PURPOSE-{i}");
        image_file(&root.join(&card.source), i as u8 * 60)?;
    }
    let first = prepare(root, &draft)?;
    let initial = b.save(&m, root, &draft, 0, Some(first.revision()))?;
    assert!(b.run_publication(&m, root, &api).is_err());
    let account = api.account()?;
    let approve = |record: &Record| {
        b.approve_publication(
            &m,
            root,
            &api,
            Approval {
                account: &account,
                staging_origin: &api.base,
                version: record.version,
                revision: record.reviewed.as_deref().unwrap(),
            },
        )
    };
    approve(&initial)?;
    draft.cards.swap(1, 2);
    draft.caption = "Colour studies in contrast".into();
    draft.cards[1].alt = "Gold frame".into();
    let photos = prepare(root, &draft)?;
    let final_cut = b.save(&m, root, &draft, initial.version, Some(photos.revision()))?;
    assert_eq!(
        b.load(&m, root)?
            .draft
            .cards
            .each_ref()
            .map(|c| c.purpose.as_str())
            .map(str::to_owned),
        [
            "PRIVATE-PURPOSE-0",
            "PRIVATE-PURPOSE-2",
            "PRIVATE-PURPOSE-1"
        ]
    );
    let run = || b.run_publication(&m, root, &api);
    assert!(run().is_err());
    approve(&final_cut)?;
    api.state.lock().unwrap().username = "someone-else".into();
    assert!(run().is_err());
    {
        let mut s = api.state.lock().unwrap();
        s.username = "studio".into();
        s.publish = false;
    }
    assert!(run().is_err());
    {
        let mut s = api.state.lock().unwrap();
        assert!(s.stages.is_empty());
        s.publish = true;
        s.reject_card = true;
    }
    assert!(run().is_err());
    {
        let mut s = api.state.lock().unwrap();
        assert_eq!(s.posts, 0);
        s.reject_card = false;
        s.expire_parent = true;
    }
    assert_eq!(run()?, Outcome::Expired);
    Manager::new(&home).enable(&pin, false)?;
    assert!(run().is_err());
    m.enable(&pin, true)?;
    api.state.lock().unwrap().lose_reply = true;
    assert!(run().is_err());
    assert_eq!(api.state.lock().unwrap().posts, 1);
    assert!(b.receipt(&m, root)?.is_none());
    let mut later = draft.clone();
    later.cards.swap(0, 2);
    later.caption = "Edited after publication".into();
    b.save(&m, root, &later, final_cut.version, None)?;
    image_file(&root.join(&later.cards[0].source), 155)?;
    api.state.lock().unwrap().publish = false;
    let restarted = Manager::new(&home);
    let restored = restarted.load(root)?;
    let binding = restored.instagram_binding().unwrap();
    let Outcome::Verified(receipt) = binding.run_publication(&restarted, root, &api)? else {
        anyhow::bail!("Missing receipt")
    };
    assert_eq!(receipt.id, "post88");
    assert_eq!(receipt.caption, draft.caption);
    assert_eq!(
        receipt.alt.as_ref().unwrap(),
        &["Study 0", "Gold frame", "Study 1"]
    );
    assert_eq!(
        b.receipt(&Manager::new(&home), root)?,
        Some(receipt.clone())
    );
    assert_eq!(run()?, Outcome::Verified(receipt));
    assert!(approve(&final_cut).is_err());
    let s = api.state.lock().unwrap();
    assert_eq!(s.posts, 1);
    assert_eq!(s.parents.len(), 2);
    assert_eq!(
        s.parents[1]["children"],
        json!(["child1", "child2", "child3"])
    );
    assert_eq!(s.stages.len(), 4);
    for (bytes, i) in s.stages.iter().zip([0, 0, 1, 2]) {
        assert_eq!(bytes, photos.jpeg(i).unwrap());
    }
    for (i, child) in s.children.iter().enumerate() {
        assert_eq!(child.as_object().unwrap().len(), 3);
        assert_eq!(
            child["image_url"],
            format!("{}/image/{i}?token=fixture-secret", api.base)
        );
        assert_eq!(child["alt_text"], draft.cards[i].alt);
    }
    for payload in s.children.iter().chain(&s.parents) {
        assert!(!payload.to_string().contains("PRIVATE-PURPOSE"));
    }
    Ok(())
}

/// Replay an explicitly supplied local desktop fixture. Only the disposable
/// agent home gets a publication job, so a mock receipt cannot mask a live job.
#[tokio::test]
#[ignore = "requires QT_INSTAGRAM_TEST_PROJECT and QT_INSTAGRAM_TEST_REVIEW from the desktop run"]
async fn replay_reviewed_desktop_export() -> Result<()> {
    tokio::task::spawn_blocking(|| -> Result<()> {
        let root = PathBuf::from(std::env::var("QT_INSTAGRAM_TEST_PROJECT")?).canonicalize()?;
        let file = PathBuf::from(std::env::var("QT_INSTAGRAM_TEST_REVIEW")?);
        let record: Record = serde_json::from_slice(&fs::read(file)?)?;
        let revision = record.reviewed.as_deref().context("Unreviewed draft")?;
        let prepared = prepare(&root, &record.draft)?;
        assert_eq!(revision, prepared.revision());
        let export = root.join(format!("carousel-{revision}"));
        let manifest: Value = serde_json::from_slice(&fs::read(export.join("release.json"))?)?;
        assert_eq!(manifest["revision"], revision);
        let caption = fs::read_to_string(export.join("caption.txt"))?;
        let alt: Vec<String> = serde_json::from_slice(&fs::read(export.join("alt.json"))?)?;
        assert_eq!(alt.len(), 3);

        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path().join("home"));
        let manager = Manager::new(&home);
        let package = pack::pack(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
        )?;
        let pin = manager.install_pinned(&package, &digest(&package))?;
        manager.enable(&pin, true)?;
        let wb = manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
        let binding = wb
            .instagram_binding()
            .context("Missing Instagram surface")?;
        let saved = binding.save(&manager, &root, &record.draft, 0, Some(revision))?;
        let api = mock::Mock::start();
        let account = api.account()?;
        binding.approve_publication(
            &manager,
            &root,
            &api,
            Approval {
                account: &account,
                staging_origin: &api.base,
                version: saved.version,
                revision,
            },
        )?;
        api.state.lock().unwrap().lose_reply = true;
        assert!(binding.run_publication(&manager, &root, &api).is_err());
        assert_eq!(api.state.lock().unwrap().posts, 1);
        assert!(binding.receipt(&manager, &root)?.is_none());

        let restart = Manager::new(&home);
        let restored = restart.load(&root)?;
        let active = restored
            .instagram_binding()
            .context("Missing restored Instagram surface")?;
        let Outcome::Verified(receipt) = active.run_publication(&restart, &root, &api)? else {
            anyhow::bail!("Unresolved mock publication")
        };
        assert_eq!(receipt.account, account.id);
        assert_eq!(receipt.caption, caption);
        assert_eq!(receipt.alt.as_ref(), Some(&alt));
        assert_eq!(receipt.children, ["child1", "child2", "child3"]);
        assert_eq!(
            active.receipt(&Manager::new(&home), &root)?,
            Some(receipt.clone())
        );
        assert_eq!(
            active.run_publication(&restart, &root, &api)?,
            Outcome::Verified(receipt)
        );
        let state = api.state.lock().unwrap();
        assert_eq!(state.posts, 1);
        assert_eq!(state.parents.len(), 1);
        assert_eq!(state.children.len(), 3);
        assert_eq!(state.stages.len(), 3);
        for (i, bytes) in state.stages.iter().enumerate() {
            assert_eq!(bytes, prepared.jpeg(i).unwrap());
            assert_eq!(bytes, &fs::read(export.join(format!("{:02}.jpg", i + 1)))?);
            assert_eq!(manifest["sha256"][i], digest(bytes));
            assert_eq!(state.children[i]["alt_text"], alt[i]);
            assert_eq!(
                state.children[i]["image_url"],
                format!("{}/image/{i}?token=fixture-secret", api.base)
            );
        }
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn campaigns_keep_legacy_and_identical_reviews_exports_and_receipts_separate() -> Result<()> {
    tokio::task::spawn_blocking(|| -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path().join("home"));
        let manager = Manager::new(&home);
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        let package = pack::pack(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
        )?;
        let pin = manager.install_pinned(&package, &digest(&package))?;
        manager.enable(&pin, true)?;
        let wb = manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
        let main = wb
            .instagram_binding()
            .context("Missing Instagram surface")?;
        let mut draft = Draft {
            brief: "Design".into(),
            caption: "Colour studies".into(),
            account: "studio".into(),
            disclosure: "none".into(),
            ..Default::default()
        };
        for (i, card) in draft.cards.iter_mut().enumerate() {
            card.source = format!("{i}.jpg");
            card.alt = format!("Study {i}");
            image_file(&root.join(&card.source), i as u8 * 60)?;
        }
        // The old main record uses the original revision and file locations.
        let legacy = prepare(&root, &draft)?;
        assert_eq!(
            main.preview(&manager, &root, &draft)?.revision(),
            legacy.revision()
        );
        let main_record = main.save(&manager, &root, &draft, 0, Some(legacy.revision()))?;
        let main_file = main.file(&manager)?;
        let original_bytes = fs::read(&main_file)?;
        let main_export = main.export(&manager, &root, main_record.version)?;
        let api = mock::Mock::start();
        let account = api.account()?;
        let approve = |binding: &Binding, record: &Record| {
            binding.approve_publication(
                &manager,
                &root,
                &api,
                Approval {
                    account: &account,
                    staging_origin: &api.base,
                    version: record.version,
                    revision: record.reviewed.as_deref().unwrap(),
                },
            )
        };
        approve(main, &main_record)?;
        let Outcome::Verified(main_receipt) = main.run_publication(&manager, &root, &api)? else {
            anyhow::bail!("Main publication did not resolve")
        };
        let named = main.add_campaign(&manager, &root, "Autumn")?;
        assert_ne!(named.binding.campaign_key(), main.campaign_key());
        assert!(main.add_campaign(&manager, &root, "autumn").is_err());
        assert!(main.add_campaign(&manager, &root, "Main carousel").is_err());
        assert_eq!(fs::read(&main_file)?, original_bytes);
        let second = &named.binding;
        assert_eq!(second.load(&manager, &root)?.version, 0);
        assert!(second.receipt(&manager, &root)?.is_none());
        assert!(second.run_publication(&manager, &root, &api).is_err());
        assert!(
            second
                .save(&manager, &root, &draft, 0, Some(legacy.revision()))
                .is_err()
        );
        let preview = second.preview(&manager, &root, &draft)?;
        assert_ne!(preview.revision(), legacy.revision());
        let record = second.save(&manager, &root, &draft, 0, Some(preview.revision()))?;
        let export = second.export(&manager, &root, record.version)?;
        assert_ne!(export, main_export);
        assert_eq!(
            fs::read(export.join("caption.txt"))?,
            fs::read(main_export.join("caption.txt"))?
        );
        assert_eq!(
            fs::read(export.join("01.jpg"))?,
            fs::read(main_export.join("01.jpg"))?
        );
        assert!(second.receipt(&manager, &root)?.is_none());
        assert!(second.run_publication(&manager, &root, &api).is_err());
        approve(second, &record)?;
        let Outcome::Verified(second_receipt) = second.run_publication(&manager, &root, &api)?
        else {
            anyhow::bail!("Named publication did not resolve")
        };
        assert_ne!(main_receipt.children, second_receipt.children);
        assert_eq!(api.state.lock().unwrap().posts, 2);
        let restarted = Manager::new(&home);
        let restored = restarted.load(&root)?;
        let rows = restored
            .instagram_binding()
            .unwrap()
            .campaigns(&restarted, &root)?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].name, "Autumn");
        assert_eq!(
            rows[0].binding.receipt(&restarted, &root)?,
            Some(main_receipt)
        );
        assert_eq!(
            rows[1].binding.receipt(&restarted, &root)?,
            Some(second_receipt)
        );
        let guide =
            crate::workbench::instagram::guides::Guide::new("studio".into(), "Voice".into());
        let guides = second.save_guide(&manager, &root, guide)?;
        assert_eq!(main.guides(&manager, &root)?, guides);
        // Simulate removal from the on-disk queue while this binding remains open.
        write(
            &main
                .0
                .file(&manager, "instagram")?
                .with_extension("campaigns.json"),
            &serde_json::json!([]),
        )?;
        assert!(second.guides(&manager, &root).is_err());
        assert!(
            second
                .save_guide(&manager, &root, guides[0].clone())
                .is_err()
        );
        assert!(
            second
                .apply_guide(&manager, &root, record.clone(), &guides[0])
                .is_err()
        );
        assert!(second.load(&manager, &root).is_err());
        assert_eq!(main.guides(&manager, &root)?, guides);
        restarted.enable(&pin, false)?;
        assert!(second.load(&manager, &root).is_err());
        assert!(second.export(&manager, &root, record.version).is_err());
        assert!(main.add_campaign(&manager, &root, "Winter").is_err());
        Ok(())
    })
    .await?
}

#[test]
fn staging_origin_is_canonical_and_loopback_only_in_tests() {
    assert!(valid_staging_origin("https://media.example", false));
    assert!(valid_staging_origin("https://media.example:8443", false));
    assert!(valid_staging_origin("http://127.0.0.1:1234", true));
    assert!(!valid_staging_origin("http://127.0.0.1:1234", false));
    for origin in [
        "http://media.example",
        "https://user:pass@media.example",
        "https://media.example/path",
        "https://media.example?signature=secret",
        "https://media.example#fragment",
        "https://MEDIA.example",
        "https://media.example/",
        "https://media.example:443",
        "http://localhost:1234",
        "http://192.168.1.1:1234",
    ] {
        assert!(!valid_staging_origin(origin, true), "{origin}");
    }
}

#[tokio::test]
async fn changed_pending_review_refuses_all_remote_mutations() -> Result<()> {
    tokio::task::spawn_blocking(|| -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path().join("home"));
        let manager = Manager::new(&home);
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        let package = pack::pack(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
        )?;
        let pin = manager.install_pinned(&package, &digest(&package))?;
        manager.enable(&pin, true)?;
        let workbench = manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
        let binding = workbench
            .instagram_binding()
            .context("Missing Instagram surface")?;
        let mut draft = Draft {
            brief: "Design".into(),
            caption: "Colour studies".into(),
            account: "studio".into(),
            disclosure: "none".into(),
            ..Default::default()
        };
        for (i, card) in draft.cards.iter_mut().enumerate() {
            card.source = format!("{i}.jpg");
            card.alt = format!("Study {i}");
            image_file(&root.join(&card.source), i as u8 * 60)?;
        }
        let photos = binding.preview(&manager, &root, &draft)?;
        let record = binding.save(&manager, &root, &draft, 0, Some(photos.revision()))?;
        let api = mock::Mock::start();
        let account = api.account()?;
        binding.approve_publication(
            &manager,
            &root,
            &api,
            Approval {
                version: record.version,
                revision: photos.revision(),
                account: &account,
                staging_origin: &api.base,
            },
        )?;
        let path = binding.publication_path(&manager)?;
        let original: Value = read(&path)?;
        for field in [
            "username", "caption", "alt", "hash0", "hash1", "hash2", "order", "origin",
        ] {
            let mut changed = original.clone();
            match field {
                "username" => changed["account"]["username"] = json!("other"),
                "caption" => changed["caption"] = json!("changed"),
                "alt" => changed["alt"][1] = json!("changed"),
                "hash0" => changed["hashes"][0] = json!("0".repeat(64)),
                "hash1" => changed["hashes"][1] = json!("0".repeat(64)),
                "hash2" => changed["hashes"][2] = json!("0".repeat(64)),
                "order" => changed["hashes"].as_array_mut().unwrap().swap(0, 2),
                "origin" => changed["staging"] = json!(format!("{}/?signed=secret", api.base)),
                _ => unreachable!(),
            }
            for resumed in [false, true] {
                changed["children"] = if resumed {
                    json!(["existing-child"])
                } else {
                    json!([])
                };
                write(&path, &changed)?;
                let before = fs::read(&path)?;
                assert!(
                    binding.run_publication(&manager, &root, &api).is_err(),
                    "{field} resumed={resumed}"
                );
                assert_eq!(fs::read(&path)?, before, "{field}");
                let state = api.state.lock().unwrap();
                assert!(
                    state.stages.is_empty()
                        && state.children.is_empty()
                        && state.parents.is_empty()
                        && state.posts == 0,
                    "{field} resumed={resumed}"
                );
            }
        }
        write(&path, &original)?;
        assert_eq!(
            binding.run_publication(&manager, &root, &api)?,
            Outcome::Verified(
                binding
                    .receipt(&manager, &root)?
                    .context("Missing receipt")?
            )
        );
        Ok(())
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn staged_images_are_bounded_retired_and_recovered_without_duplicate_upload() -> Result<()> {
    tokio::task::spawn_blocking(|| -> Result<()> {
        for mode in [
            "missing",
            "expired",
            "overlong",
            "off-origin",
            "oversized",
            "redirect",
            "rejected",
            "retire",
        ] {
            let temp = tempfile::tempdir()?;
            let home = AgentHome::new(temp.path().join("home"));
            let manager = Manager::new(&home);
            let root = temp.path().join("project");
            fs::create_dir(&root)?;
            let package = pack::pack(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
            )?;
            let pin = manager.install_pinned(&package, &digest(&package))?;
            manager.enable(&pin, true)?;
            let workbench =
                manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
            let binding = workbench
                .instagram_binding()
                .context("Missing Instagram surface")?;
            let mut draft = Draft {
                brief: "Design".into(),
                caption: "Colour studies".into(),
                account: "studio".into(),
                disclosure: "none".into(),
                ..Default::default()
            };
            for (i, card) in draft.cards.iter_mut().enumerate() {
                card.source = format!("{i}.jpg");
                card.alt = format!("Study {i}");
                image_file(&root.join(&card.source), i as u8 * 60)?;
            }
            let photos = binding.preview(&manager, &root, &draft)?;
            let record = binding.save(&manager, &root, &draft, 0, Some(photos.revision()))?;
            let api = mock::Mock::start();
            let account = api.account()?;
            binding.approve_publication(
                &manager,
                &root,
                &api,
                Approval {
                    version: record.version,
                    revision: photos.revision(),
                    account: &account,
                    staging_origin: &api.base,
                },
            )?;
            {
                let mut state = api.state.lock().unwrap();
                if mode == "rejected" {
                    state.reject_card = true;
                } else if mode == "retire" {
                    state.fail_retire = true;
                } else {
                    state.stage_mode = mode.into();
                }
            }
            assert!(
                binding.run_publication(&manager, &root, &api).is_err(),
                "{mode}"
            );
            let before = {
                let state = api.state.lock().unwrap();
                assert!(!state.stage_requests.is_empty(), "{mode}");
                assert!(
                    state.stage_requests.iter().all(|(_, _, ttl)| *ttl == 900),
                    "{mode}"
                );
                assert!(state.parents.is_empty() && state.posts == 0, "{mode}");
                assert!(!state.retire_requests.is_empty(), "{mode}");
                if mode == "redirect" {
                    assert_eq!(state.retire_requests.len(), 1, "redirect followed");
                }
                state.stage_requests.clone()
            };
            let path = binding.publication_path(&manager)?;
            let job = fs::read_to_string(&path)?;
            assert!(
                !job.contains("fixture-secret") && !job.contains("/image/"),
                "{mode}"
            );
            if mode == "retire" {
                let restarted = Manager::new(&home);
                let restored = restarted.load(&root)?;
                let resumed = restored
                    .instagram_binding()
                    .context("Missing resumed surface")?;
                assert_eq!(
                    resumed
                        .publication_progress(&restarted, &root)?
                        .unwrap()
                        .phase,
                    "Cleanup pending"
                );
                api.state.lock().unwrap().fail_retire = false;
                let restarted = Manager::new(&home);
                let restored = restarted.load(&root)?;
                let resumed = restored
                    .instagram_binding()
                    .context("Missing resumed surface")?;
                let pending = resumed.publication_progress(&restarted, &root)?.unwrap();
                resumed.cleanup_displayed_publication(&restarted, &root, &api, &pending)?;
                {
                    let state = api.state.lock().unwrap();
                    assert_eq!(state.stage_requests.len(), 3);
                    assert_eq!(state.children.len(), 3);
                    assert!(state.parents.is_empty() && state.posts == 0);
                }
                assert!(
                    resumed
                        .cleanup_displayed_publication(&restarted, &root, &api, &pending)
                        .is_err()
                );
                assert!(matches!(
                    resumed.run_publication(&restarted, &root, &api)?,
                    Outcome::Verified(_)
                ));
                let fresh = Manager::new(&home);
                let restored = fresh.load(&root)?;
                let resumed = restored
                    .instagram_binding()
                    .context("Missing resumed surface")?;
                assert_eq!(
                    resumed.publication_progress(&fresh, &root)?.unwrap().phase,
                    "Published"
                );
                let saved = read::<Option<Job>>(&path)?.context("Missing saved job")?;
                assert!(!saved.cleanup_pending);
                let state = api.state.lock().unwrap();
                assert_eq!(state.stage_requests.len(), 3);
                assert_eq!(&state.stage_requests[..before.len()], before.as_slice());
                let keys: BTreeSet<_> =
                    state.stage_requests.iter().map(|(key, _, _)| key).collect();
                assert_eq!(keys.len(), 3);
                assert!(keys.iter().all(|key| state.retire_requests.contains(key)));
                assert_eq!(state.parents.len(), 1);
                assert_eq!(state.posts, 1);
                assert!(!fs::read_to_string(&path)?.contains("fixture-secret"));
            }
        }
        Ok(())
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn account_loss_after_stage_retries_retirement_after_superseding_review() -> Result<()> {
    tokio::task::spawn_blocking(|| -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path().join("home"));
        let manager = Manager::new(&home);
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        let package = pack::pack(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
        )?;
        let pin = manager.install_pinned(&package, &digest(&package))?;
        manager.enable(&pin, true)?;
        let workbench = manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
        let binding = workbench
            .instagram_binding()
            .context("Missing Instagram surface")?;
        let mut draft = Draft {
            brief: "Design".into(),
            caption: "Colour studies".into(),
            account: "studio".into(),
            disclosure: "none".into(),
            ..Default::default()
        };
        for (i, card) in draft.cards.iter_mut().enumerate() {
            card.source = format!("{i}.jpg");
            card.alt = format!("Study {i}");
            image_file(&root.join(&card.source), i as u8 * 60)?;
        }
        let photos = binding.preview(&manager, &root, &draft)?;
        let record = binding.save(&manager, &root, &draft, 0, Some(photos.revision()))?;
        let api = mock::Mock::start();
        let account = api.account()?;
        binding.approve_publication(
            &manager,
            &root,
            &api,
            Approval {
                version: record.version,
                revision: photos.revision(),
                account: &account,
                staging_origin: &api.base,
            },
        )?;
        {
            let mut state = api.state.lock().unwrap();
            state.fail_account_after_stage = true;
            state.fail_retire = true;
        }
        assert!(binding.run_publication(&manager, &root, &api).is_err());
        assert_eq!(
            binding
                .publication_progress(&manager, &root)?
                .unwrap()
                .phase,
            "Cleanup pending"
        );
        let key = {
            let state = api.state.lock().unwrap();
            assert_eq!(state.stage_requests.len(), 1);
            assert!(state.children.is_empty() && state.parents.is_empty() && state.posts == 0);
            let key = state.stage_requests[0].0.clone();
            assert_eq!(state.retire_requests, std::slice::from_ref(&key));
            key
        };
        let path = binding.publication_path(&manager)?;
        assert!(!fs::read_to_string(&path)?.contains("fixture-secret"));
        draft.caption = "Changed after interruption".into();
        binding.save(&manager, &root, &draft, record.version, None)?;
        api.state.lock().unwrap().fail_retire = false;
        let restarted = Manager::new(&home);
        let restored = restarted.load(&root)?;
        let resumed = restored
            .instagram_binding()
            .context("Missing resumed surface")?;
        let pending = resumed.publication_progress(&restarted, &root)?.unwrap();
        assert!(pending.superseded);
        assert_eq!(pending.phase, "Cleanup pending");
        resumed.cleanup_displayed_publication(&restarted, &root, &api, &pending)?;
        assert!(
            resumed
                .cleanup_displayed_publication(&restarted, &root, &api, &pending)
                .is_err()
        );
        let progress = resumed.publication_progress(&restarted, &root)?.unwrap();
        assert!(progress.superseded);
        assert_ne!(progress.phase, "Cleanup pending");
        let state = api.state.lock().unwrap();
        assert_eq!(state.stage_requests.len(), 1, "cleanup must not restage");
        assert_eq!(state.retire_requests, [key.clone(), key]);
        assert!(state.children.is_empty() && state.parents.is_empty() && state.posts == 0);
        Ok(())
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn staging_credentials_and_retirement_acknowledgement_are_scoped() -> Result<()> {
    let api = mock::Mock::start();
    let key = "f".repeat(64);
    let denied = staging::StagingClient::new(&api.base, "wrong-fixture-token")?;
    let error = denied.retire(&key).await.unwrap_err();
    let message = format!("{error:#}");
    for secret in ["wrong-fixture-token", "denial-marker", &api.base, &key] {
        assert!(!message.contains(secret));
    }
    let service = staging::StagingClient::new(&api.base, "stage-only-fixture")?;
    api.state.lock().unwrap().stage_mode = "not-retired".into();
    assert!(service.retire(&key).await.is_err());
    assert_eq!(api.state.lock().unwrap().retire_requests, [key]);
    Ok(())
}

#[tokio::test]
async fn displayed_publication_refuses_replacement_before_service_calls() -> Result<()> {
    tokio::task::spawn_blocking(|| -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path().join("home"));
        let manager = Manager::new(&home);
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        let package = pack::pack(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/instagram"),
        )?;
        let pin = manager.install_pinned(&package, &digest(&package))?;
        manager.enable(&pin, true)?;
        let loaded = manager.activate(&root, &pin, BTreeSet::from(["instagram.ui".into()]))?;
        let binding = loaded
            .instagram_binding()
            .context("Missing Instagram surface")?;
        let mut draft = Draft {
            brief: "Design".into(),
            caption: "First".into(),
            account: "studio".into(),
            disclosure: "none".into(),
            ..Default::default()
        };
        for (i, card) in draft.cards.iter_mut().enumerate() {
            card.source = format!("{i}.jpg");
            card.alt = format!("Study {i}");
            image_file(&root.join(&card.source), i as u8 * 60)?;
        }
        let photos = binding.preview(&manager, &root, &draft)?;
        let record = binding.save(&manager, &root, &draft, 0, Some(photos.revision()))?;
        let api = mock::Mock::start();
        let account = api.account()?;
        binding.approve_publication(
            &manager,
            &root,
            &api,
            Approval {
                version: record.version,
                revision: photos.revision(),
                account: &account,
                staging_origin: &api.base,
            },
        )?;
        let displayed = binding
            .publication_progress(&manager, &root)?
            .context("Missing progress")?;

        let second = Manager::new(&home);
        let reloaded = second.load(&root)?;
        let active = reloaded
            .instagram_binding()
            .context("Missing reloaded surface")?;
        draft.caption = "Replacement".into();
        let next_photos = active.preview(&second, &root, &draft)?;
        let next = active.save(
            &second,
            &root,
            &draft,
            record.version,
            Some(next_photos.revision()),
        )?;
        active.approve_publication(
            &second,
            &root,
            &api,
            Approval {
                version: next.version,
                revision: next_photos.revision(),
                account: &account,
                staging_origin: &api.base,
            },
        )?;
        let saved = fs::read(active.publication_path(&second)?)?;
        assert!(
            binding
                .run_displayed_publication(&manager, &root, &api, &displayed)
                .is_err()
        );
        assert_eq!(fs::read(active.publication_path(&second)?)?, saved);
        let state = api.state.lock().unwrap();
        assert!(
            state.stage_requests.is_empty()
                && state.children.is_empty()
                && state.parents.is_empty()
                && state.posts == 0
        );
        Ok(())
    })
    .await??;
    Ok(())
}
