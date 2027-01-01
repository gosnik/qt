//! Installed system faces only. Project settings cannot provide font paths.
use super::*;
use qt_core::config::GuiAppearance;
use skrifa::{MetadataProvider, string::StringId};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Once, OnceLock},
};

type Families = BTreeMap<String, PathBuf>;
static FAMILIES: OnceLock<Families> = OnceLock::new();

fn visit(dir: &Path, families: &mut Families, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = dir.read_dir() else { return };
    for item in entries.flatten() {
        let Ok(kind) = item.file_type() else { continue };
        let path = item.path();
        if kind.is_dir() {
            visit(&path, families, depth + 1);
            continue;
        }
        if !kind.is_file()
            || !path
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|ext| {
                    ["ttf", "otf", "ttc"]
                        .iter()
                        .any(|e| ext.eq_ignore_ascii_case(e))
                })
        {
            continue;
        }
        let Some(bytes) = read_font(&path) else {
            continue;
        };
        let Ok(font) = skrifa::FontRef::from_index(&bytes, 0) else {
            continue;
        };
        let Some(family) = font
            .localized_strings(StringId::FAMILY_NAME)
            .english_or_first()
        else {
            continue;
        };
        let regular = font
            .localized_strings(StringId::SUBFAMILY_NAME)
            .english_or_first()
            .is_some_and(|s| {
                matches!(
                    s.to_string().as_str(),
                    "Regular" | "Normal" | "Book" | "Roman"
                )
            });
        let entry = families.entry(family.to_string());
        if regular {
            entry.insert_entry(path);
        } else {
            entry.or_insert(path);
        }
    }
}

fn read_font(path: &Path) -> Option<Vec<u8>> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return None;
    }
    std::fs::read(path).ok()
}

fn discover() -> &'static Families {
    FAMILIES.get_or_init(|| {
        let mut fonts = Families::new();
        for dir in [
            "/usr/share/fonts",
            "/usr/local/share/fonts",
            "/System/Library/Fonts",
            "/Library/Fonts",
            r"C:\Windows\Fonts",
        ] {
            let dir = Path::new(dir);
            if dir.is_absolute() {
                visit(dir, &mut fonts, 0);
            }
        }
        fonts
    })
}

pub(crate) fn choices(
    ctx: &egui::Context,
) -> Option<impl Iterator<Item = &'static String> + use<>> {
    static START: Once = Once::new();
    if FAMILIES.get().is_none() {
        START.call_once(|| {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                discover();
                ctx.request_repaint();
            });
        });
    }
    FAMILIES.get().map(|map| map.keys())
}

pub(crate) fn definitions(appearance: &GuiAppearance) -> FontDefinitions {
    let mut fonts = system_fallbacks();
    for (family, name) in [
        (FontFamily::Proportional, &appearance.font_family),
        (FontFamily::Monospace, &appearance.mono_font_family),
    ] {
        let Some(name) = name else { continue };
        let Some(bytes) = discover().get(name).and_then(|p| read_font(p)) else {
            continue;
        };
        if skrifa::FontRef::from_index(&bytes, 0).is_err() {
            continue;
        }
        let key = format!("System · {name}");
        fonts
            .font_data
            .insert(key.clone(), FontData::from_owned(bytes).into());
        fonts.families.entry(family).or_default().insert(0, key);
    }
    fonts
}
