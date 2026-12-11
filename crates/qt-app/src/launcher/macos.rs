use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use super::{create_dir, installed};

const BUNDLE_ID: &str = "dev.qt-agent.qt";
const BUNDLE_ICON: &[u8] = include_bytes!("../../../../packaging/icons/qt.icns");

pub fn bundle_for(executable: &Path) -> Option<&Path> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.ends_with("MacOS")
        && contents.ends_with("Contents")
        && bundle
            .extension()
            .is_some_and(|extension| extension == "app")
        && contents.join("Info.plist").is_file())
    .then_some(bundle)
}

pub(super) fn install(executable: &Path, home: &Path) -> Result<String> {
    let applications = home.join("Applications");
    let source = bundle_for(executable);
    if let Some(bundle) = source
        && (bundle.starts_with("/Applications") || bundle.starts_with(&applications))
    {
        return Ok(installed(bundle));
    }

    let destination = applications.join("qt.app");
    match destination.symlink_metadata() {
        Ok(_) if is_qt_bundle(&destination) => return Ok(installed(&destination)),
        Ok(_) => bail!("{} already exists", destination.display()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).with_context(|| format!("Inspect {}", destination.display())),
    }

    create_dir(&applications)?;
    let staging = tempfile::tempdir_in(&applications).context("Stage the qt application bundle")?;
    let bundle = staging.path().join("qt.app");
    if let Some(source) = source {
        let output = Command::new("/usr/bin/ditto")
            .arg(source)
            .arg(&bundle)
            .output()
            .context("Copy the qt application bundle")?;
        ensure!(
            output.status.success(),
            "Could not copy the qt application bundle: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    } else {
        build_bundle(executable, &bundle)?;
    }
    fs::rename(&bundle, &destination)
        .with_context(|| format!("Install {}", destination.display()))?;
    Ok(installed(&destination))
}

fn is_qt_bundle(bundle: &Path) -> bool {
    bundle.join("Contents/MacOS/qt").is_file()
        && Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", "Print :CFBundleIdentifier"])
            .arg(bundle.join("Contents/Info.plist"))
            .output()
            .is_ok_and(|output| {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).trim() == BUNDLE_ID
            })
}

fn build_bundle(executable: &Path, bundle: &Path) -> Result<()> {
    let helper = executable.with_file_name("qt-cli");
    ensure!(
        helper.is_file(),
        "Build qt-cli alongside qt (cargo build -p qt-app -p qt-cli) before adding qt to Applications"
    );
    let contents = bundle.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    create_dir(&macos)?;
    create_dir(&resources)?;
    fs::copy(executable, macos.join("qt")).context("Copy the qt executable")?;
    fs::copy(helper, macos.join("qt-cli")).context("Copy the qt-cli executable")?;
    fs::write(resources.join("qt.icns"), BUNDLE_ICON).context("Write the qt icon")?;
    let version = env!("CARGO_PKG_VERSION");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>
    <key>CFBundleName</key><string>qt</string>
    <key>CFBundleExecutable</key><string>qt</string>
    <key>CFBundleIconFile</key><string>qt.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>{version}</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
    );
    fs::write(contents.join("Info.plist"), plist).context("Write the qt bundle metadata")
}
