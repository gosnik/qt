use anyhow::Result;
use qt_novel::TwineSource;
use std::{collections::BTreeMap, fs};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");
const CSS: &str = r#":: Theme [stylesheet]
body .passage { color: #eecc88; background-image: url("art/sky.png"); }
"#;

fn fixture(root: &std::path::Path) -> Result<std::path::PathBuf> {
    fs::create_dir(root.join("art"))?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([40, 80, 120])).save(root.join("art/sky.png"))?;
    let source = root.join("source.twee");
    fs::write(&source, format!("{ORIGINAL}\n{CSS}"))?;
    Ok(source)
}

#[test]
fn reviewed_local_theme_embeds_exact_asset_and_reimports() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    fs::write(root.join("private.txt"), "PRIVATE NEIGHBOR")?;
    let original = fs::read(&path)?;
    let source = TwineSource::open(&path)?;
    let quay = &source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body;
    let edits = BTreeMap::from([("Quay".into(), quay.replace("lantern", "lantern 🗝"))]);
    assert!(
        source
            .export_sugarcube_html(&path, &root.join("unreviewed.html"), &edits)
            .is_err()
    );
    let theme = source.review_theme(&path, &edits)?;
    let dest = root.join("published.html");
    source.export_themed_html(&path, &dest, &edits, &theme)?;
    let html = fs::read_to_string(&dest)?;
    assert!(html.contains("data:image/png;base64,"));
    assert!(!html.contains("PRIVATE NEIGHBOR"));
    assert_eq!(fs::read(&path)?, original);
    let published = TwineSource::open(&dest)?;
    assert_eq!(published.metadata()["ifid"], source.metadata()["ifid"]);
    assert_eq!(published.metadata()["zoom"], source.metadata()["zoom"]);
    let story = published.sugarcube()?;
    let mut player = story.player();
    assert!(player.page().prose.contains("lantern 🗝"));
    player.choose(0)?;
    assert_eq!(player.page().passage, "Gate");
    assert!(
        source
            .export_themed_html(&path, &dest, &edits, &theme)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&dest)?, html);
    image::RgbImage::from_pixel(4, 4, image::Rgb([100, 20, 30])).save(root.join("art/sky.png"))?;
    assert!(
        source
            .export_themed_html(&path, &root.join("stale-asset.html"), &edits, &theme)
            .is_err()
    );
    fs::write(
        &path,
        format!("{ORIGINAL}\n{}", CSS.replace("#eecc88", "#ffffff")),
    )?;
    assert!(
        source
            .export_themed_html(&path, &root.join("stale-css.html"), &edits, &theme)
            .is_err()
    );
    Ok(())
}

#[test]
fn theme_rejects_unsafe_paths_css_scripts_and_invalid_images() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    for css in [
        CSS.replace("art/sky.png", "../sky.png"),
        CSS.replace("art/sky.png", ".qt/sky.png"),
        CSS.replace("art/sky.png", "art/.hidden/sky.png"),
        CSS.replace("art/sky.png", "art/../sky.png"),
        CSS.replace("art/sky.png", "art/sky.png</style><script>"),
        CSS.replace("art/sky.png", "https://example.test/sky.png"),
        CSS.replace("art/sky.png", "data:text/html;base64,AAAA"),
        CSS.replace(
            "body .passage",
            "@import url(https://example.test/x.css); body .passage",
        ),
        CSS.replace("color: #eecc88", "color: expression(evil())"),
    ] {
        fs::write(&path, format!("{ORIGINAL}\n{css}"))?;
        let source = TwineSource::open(&path)?;
        assert!(
            source.review_theme(&path, &BTreeMap::new()).is_err(),
            "{css}"
        );
    }
    fs::write(
        &path,
        format!("{ORIGINAL}\n{CSS}\n:: Evil [script]\nalert(1);\n"),
    )?;
    let source = TwineSource::open(&path)?;
    assert!(source.review_theme(&path, &BTreeMap::new()).is_err());
    fs::write(&path, format!("{ORIGINAL}\n{CSS}"))?;
    fs::write(root.join("art/sky.png"), b"not a PNG")?;
    let source = TwineSource::open(&path)?;
    assert!(source.review_theme(&path, &BTreeMap::new()).is_err());
    #[cfg(unix)]
    {
        fs::remove_file(root.join("art/sky.png"))?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(root.join("outside.png"))?;
        std::os::unix::fs::symlink(root.join("outside.png"), root.join("art/sky.png"))?;
        assert!(source.review_theme(&path, &BTreeMap::new()).is_err());
    }
    Ok(())
}

#[test]
fn embedded_background_survives_reediting_and_requires_fresh_review() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = fixture(root)?;
    let image_path = root.join("art/sky.png");
    let source = TwineSource::open(&path)?;
    let none = BTreeMap::new();
    image::RgbImage::new(2049, 1).save(&image_path)?;
    assert!(source.review_theme(&path, &none).is_err());
    let mut seed = 7_u32;
    image::RgbImage::from_fn(192, 192, |_, _| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let [_, r, g, b] = seed.to_le_bytes();
        image::Rgb([r, g, b])
    })
    .save(&image_path)?;
    let theme = source.review_theme(&path, &none)?;
    assert_eq!(theme.files().collect::<Vec<_>>(), ["art/sky.png"]);
    let first = root.join("first.html");
    source.export_themed_html(&path, &first, &none, &theme)?;
    fs::remove_file(&image_path)?;
    let published = TwineSource::open(&first)?;
    let sheet = published
        .passages()
        .iter()
        .find(|p| p.is_stylesheet())
        .unwrap();
    assert!(!sheet.is_playable() && sheet.body.len() > 65536);
    let previous = published.review_theme(&first, &none)?;
    let edits = BTreeMap::from([(sheet.name.clone(), sheet.body.replace("#eecc88", "#cc8866"))]);
    let new = root.join("updated.html");
    assert!(
        published
            .export_sugarcube_html(&first, &new, &edits)
            .is_err()
    );
    assert!(
        published
            .export_themed_html(&first, &new, &edits, &previous)
            .is_err()
    );
    let updated = published.review_theme(&first, &edits)?;
    assert_eq!(updated.files().count(), 0);
    assert_eq!(updated.previews().len(), 1);
    published.export_themed_html(&first, &new, &edits, &updated)?;
    let final_story = TwineSource::open(&new)?;
    assert!(final_story.styles()[0].contains("#cc8866"));
    assert_eq!(final_story.sugarcube()?.player().page().passage, "Quay");
    Ok(())
}

#[test]
fn multipart_review_binds_png_beside_the_stylesheet() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let first = root.join("story.twee");
    fs::write(&first, ORIGINAL)?;
    let dir = root.join("look");
    fs::create_dir(&dir)?;
    let sheet = fixture(&dir)?;
    fs::write(&sheet, CSS)?;
    let source = TwineSource::open_parts(&[first.clone(), sheet.clone()])?;
    let edits = BTreeMap::new();
    let theme = source.review_theme(&first, &edits)?;
    assert_eq!(theme.files().collect::<Vec<_>>(), ["art/sky.png"]);
    let output = root.join("story.html");
    let png = dir.join("art/sky.png");
    let original = fs::read(&png)?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([12, 31, 60])).save(&png)?;
    assert!(
        source
            .export_themed_html(&first, &output, &edits, &theme)
            .is_err()
    );
    assert!(!output.exists());
    fs::write(&png, original)?;
    source.export_themed_html(&first, &output, &edits, &theme)?;
    assert!(fs::read_to_string(output)?.contains("data:image/png;base64,"));
    fs::write(sheet, format!("{CSS}\n"))?;
    assert!(source.review_theme(&first, &edits).is_err());
    Ok(())
}
