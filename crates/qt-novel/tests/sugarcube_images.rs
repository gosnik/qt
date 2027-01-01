use anyhow::Result;
use qt_novel::TwineSource;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");
const IMAGE: &str = "[img[art/lantern.png]]";

fn fixture(root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root.join("art"))?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([37, 91, 142]))
        .save(root.join("art/lantern.png"))?;
    let source = root.join("story.twee");
    fs::write(&source, ORIGINAL)?;
    Ok(source)
}
fn edits(source: &TwineSource, image: &str) -> BTreeMap<String, String> {
    let quay = &source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body;
    BTreeMap::from([("Quay".into(), format!("{image}\n{quay}"))])
}

#[test]
fn inline_png_requires_review_embeds_and_reimports_without_changing_twee() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    let source = TwineSource::open(&path)?;
    let original = fs::read(&path)?;
    assert!(source.matches_disk(&path)?);
    fs::write(
        &path,
        ORIGINAL.replace("A lantern shines", "A light shines"),
    )?;
    assert!(!source.matches_disk(&path)?);
    fs::write(&path, &original)?;
    let changes = edits(&source, IMAGE);
    let draft = source.edited_twee(&changes)?;
    assert!(draft.original().contains(IMAGE));
    let story = draft.sugarcube()?;
    let mut player = story.player();
    let page = player.page();
    assert!(page.prose.contains("A lantern shines"));
    assert!(!page.prose.contains("art/lantern.png"));
    assert!(page.choices.iter().any(|c| c == "Search the wreck"));
    player.choose(
        page.choices
            .iter()
            .position(|c| c == "Search the wreck")
            .unwrap(),
    )?;
    assert_eq!(player.page().passage, "Gate");
    assert!(source.sugarcube_player_html(&path, &changes, None).is_err());
    assert!(
        source
            .export_sugarcube_html(&path, &root.join("unreviewed.html"), &changes)
            .is_err()
    );
    let review = source.review_theme(&path, &changes)?;
    assert!(review.files().any(|file| file == "art/lantern.png"));
    assert!(
        review
            .previews()
            .iter()
            .any(|(name, image)| name == "art/lantern.png"
                && image.width() > 0
                && image.width() <= 164
                && image.height() > 0
                && image.height() <= 92)
    );
    let html = source.sugarcube_player_html(&path, &changes, Some(&review))?;
    assert!(html.contains("data:image/png;base64,"));
    let dest = root.join("published.html");
    source.export_themed_html(&path, &dest, &changes, &review)?;
    assert_eq!(fs::read_to_string(&dest)?, html);
    assert_eq!(fs::read(&path)?, original);
    let reopened = TwineSource::open(&dest)?;
    assert_eq!(reopened.metadata()["ifid"], source.metadata()["ifid"]);
    let quay = &reopened
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body;
    assert!(quay.contains("data:image/png;base64,"));
    assert!(!quay.contains("art/lantern.png"));
    let story = reopened.sugarcube()?;
    let mut replay = story.player();
    assert!(replay.page().prose.contains("A lantern shines"));
    replay.choose(0)?;
    assert_eq!(replay.page().passage, "Gate");
    Ok(())
}

#[test]
fn inline_image_source_and_asset_drift_refuse_reviewed_publication() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    let source = TwineSource::open(&path)?;
    let changes = edits(&source, IMAGE);
    let review = source.review_theme(&path, &changes)?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(root.join("art/lantern.png"))?;
    assert!(
        source
            .sugarcube_player_html(&path, &changes, Some(&review))
            .is_err()
    );
    assert!(
        source
            .export_themed_html(&path, &root.join("asset-drift.html"), &changes, &review)
            .is_err()
    );
    let fresh = source.review_theme(&path, &changes)?;
    fs::write(
        &path,
        ORIGINAL.replace("A lantern shines", "A lantern flickers"),
    )?;
    assert!(
        source
            .sugarcube_player_html(&path, &changes, Some(&fresh))
            .is_err()
    );
    assert!(!root.join("asset-drift.html").exists());
    Ok(())
}

#[test]
fn opening_and_native_preview_do_not_read_inline_asset() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    let source = TwineSource::open(&path)?;
    let changes = edits(&source, IMAGE);
    fs::remove_file(root.join("art/lantern.png"))?;
    let draft = source.edited_twee(&changes)?;
    assert!(
        draft
            .sugarcube()?
            .player()
            .page()
            .prose
            .contains("A lantern shines")
    );
    assert!(source.review_theme(&path, &changes).is_err());
    Ok(())
}

#[test]
fn playback_rechecks_each_multipart_source_and_same_named_asset() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let first = fixture(root)?;
    let source_text = ORIGINAL.replace(
        "A lantern shines from the far side of the harbour.",
        "[img[art/lantern.png]]\nA lantern shines from the far side of the harbour.",
    );
    fs::write(&first, &source_text)?;
    let other = root.join("other");
    fs::create_dir_all(other.join("art"))?;
    let second = other.join("extra.twee");
    let second_text = ":: Other passage\n[img[art/lantern.png]]\nAn image on another passage.\n";
    fs::write(&second, second_text)?;
    let first_png = root.join("art/lantern.png");
    let second_png = other.join("art/lantern.png");
    let bytes = fs::read(&first_png)?;
    fs::write(&second_png, &bytes)?;
    let source = TwineSource::open_parts(&[first.clone(), second.clone()])?;
    let review = source.review_theme(&first, &BTreeMap::new())?;
    review.check_playback_files(&source, &first)?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([8, 9, 10])).save(&second_png)?;
    assert!(review.check_playback_files(&source, &first).is_err());
    assert_eq!(fs::read(&first_png)?, bytes);
    fs::write(&second_png, &bytes)?;
    review.check_playback_files(&source, &first)?;
    fs::write(&second, format!("{second_text}\n"))?;
    assert!(review.check_playback_files(&source, &first).is_err());
    fs::write(&second, second_text)?;
    review.check_playback_files(&source, &first)?;
    Ok(())
}

#[test]
fn inline_image_unsafe_markup_sources_and_oversized_bodies_are_refused() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    let source = TwineSource::open(&path)?;
    for bad in [
        "[img[../lantern.png]]",
        "[img[.qt/hidden.png]]",
        "[img[art/.hidden/lantern.png]]",
        "[img[art/../lantern.png]]",
        "[img[https://example.test/image.png]]",
        "[img[data:text/html;base64,AAAA]]",
        "[img[$dynamic]]",
        "[img[art/lantern.png][Gate]]",
        "[img[art/lantern.png]",
        "[img[art/lantern.jpg]]",
        "[img[art/lantern.png]]<<script>>evil()<</script>>",
    ] {
        let changes = edits(&source, bad);
        assert!(
            source.review_theme(&path, &changes).is_err(),
            "accepted {bad}"
        );
        assert!(
            source.sugarcube_player_html(&path, &changes, None).is_err(),
            "unreviewed {bad}"
        );
    }
    fs::write(root.join("art/lantern.png"), b"not a PNG")?;
    assert!(source.review_theme(&path, &edits(&source, IMAGE)).is_err());
    #[cfg(unix)]
    {
        fs::remove_file(root.join("art/lantern.png"))?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(root.join("outside.png"))?;
        std::os::unix::fs::symlink(root.join("outside.png"), root.join("art/lantern.png"))?;
        assert!(source.review_theme(&path, &edits(&source, IMAGE)).is_err());
        fs::remove_file(root.join("art/lantern.png"))?;
    }
    let mut seed = 0x1234_5678_u32;
    let image = image::RgbImage::from_fn(300, 300, |_, _| {
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        };
        image::Rgb([next(), next(), next()])
    });
    image.save(root.join("art/lantern.png"))?;
    let changes = edits(&source, IMAGE);
    let result = source.review_theme(&path, &changes).and_then(|r| {
        source
            .sugarcube_player_html(&path, &changes, Some(&r))
            .map(drop)
    });
    assert!(
        result.is_err(),
        "embedded image must fit the passage output limit"
    );
    Ok(())
}
