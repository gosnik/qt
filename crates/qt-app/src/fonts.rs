//! Optional platform fonts supplement egui's built-in Latin fonts. Only
//! system locations are considered, never files from an untrusted project.
pub(crate) mod appearance;
use egui::{FontData, FontDefinitions, FontFamily};

pub fn system_fallbacks() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    #[cfg(target_os = "linux")]
    let files = &[
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto/NotoSansCJK-Regular.ttc",
    ];
    #[cfg(target_os = "windows")]
    let files = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msyh.ttc",
    ];
    #[cfg(target_os = "macos")]
    let files = &[
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    ];
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let files: &[&str] = &[];
    for file in files {
        let Ok(bytes) = std::fs::read(file) else {
            continue;
        };
        if skrifa::FontRef::from_index(&bytes, 0).is_err() {
            continue;
        }
        fonts
            .font_data
            .insert(file.to_string(), FontData::from_owned(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(file.to_string());
        }
    }
    let mut stack = fonts.families[&FontFamily::Proportional].clone();
    for file in [
        "/usr/share/fonts/truetype/liberation2/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/liberation-fonts/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/dejavu/DejaVuSerif.ttf",
        "/System/Library/Fonts/Supplemental/Georgia.ttf",
        r"C:\Windows\Fonts\georgia.ttf",
    ] {
        if !std::path::Path::new(file).is_absolute() {
            continue;
        }
        if let Ok(bytes) = std::fs::read(file)
            && skrifa::FontRef::from_index(&bytes, 0).is_ok()
        {
            fonts
                .font_data
                .insert(file.into(), FontData::from_owned(bytes).into());
            stack.insert(0, file.into());
            break;
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("Manuscript".into()), stack);
    for (name, candidates) in [
        (
            "ManuscriptBold",
            &[
                "/usr/share/fonts/truetype/liberation2/LiberationSerif-Bold.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf",
                "/usr/share/fonts/liberation-fonts/LiberationSerif-Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
                "/usr/share/fonts/dejavu/DejaVuSerif-Bold.ttf",
                "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
                r"C:\Windows\Fonts\georgiab.ttf",
            ],
        ),
        (
            "SansBold",
            &[
                "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
                "/usr/share/fonts/liberation-fonts/LiberationSans-Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
                "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
                r"C:\Windows\Fonts\segoeuib.ttf",
            ],
        ),
    ] {
        let mut bold = fonts.families[&FontFamily::Proportional].clone();
        for &file in candidates {
            if std::path::Path::new(file).is_absolute()
                && let Ok(bytes) = std::fs::read(file)
                && skrifa::FontRef::from_index(&bytes, 0).is_ok()
            {
                fonts
                    .font_data
                    .insert(file.into(), FontData::from_owned(bytes).into());
                bold.insert(0, file.into());
                break;
            }
        }
        fonts.families.insert(FontFamily::Name(name.into()), bold);
    }
    fonts
}
