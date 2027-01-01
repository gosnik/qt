use std::fs;
use std::os::unix::fs::PermissionsExt;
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
        ensure!(
            is_qt_bundle(bundle),
            "Incomplete QT application at {}",
            bundle.display()
        );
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
        // The linker signs individual Mach-O files. A newly assembled
        // bundle needs a resource seal covering its own plist and icon.
        let output = Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(&bundle)
            .output()
            .context("Seal the local QT application bundle")?;
        ensure!(
            output.status.success(),
            "Cannot seal the local QT application: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    ensure!(
        is_qt_bundle(&bundle),
        "Cannot install an incomplete QT application"
    );
    fs::rename(&bundle, &destination)
        .with_context(|| format!("Install {}", destination.display()))?;
    Ok(installed(&destination))
}

fn is_qt_bundle(bundle: &Path) -> bool {
    let contents = bundle.join("Contents");
    // Do not run an existing application's binaries to identify it.
    for name in ["qt", "qt-cli"] {
        let path = contents.join("MacOS").join(name);
        if !path.symlink_metadata().is_ok_and(|meta| {
            meta.is_file() && meta.len() > 0 && meta.permissions().mode() & 0o111 != 0
        }) {
            return false;
        }
    }
    [
        ("CFBundleIdentifier", BUNDLE_ID),
        ("CFBundleExecutable", "qt"),
    ]
    .into_iter()
    .all(|(key, expected)| {
        Command::new("/usr/libexec/PlistBuddy")
            .arg("-c")
            .arg(format!("Print :{key}"))
            .arg(contents.join("Info.plist"))
            .output()
            .is_ok_and(|output| {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).trim() == expected
            })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn required(name: &str) -> std::path::PathBuf {
        env::var_os(name)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| panic!("set {name}"))
    }

    fn verify_seal(bundle: &Path) {
        assert!(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(bundle)
                .status()
                .unwrap()
                .success()
        );
    }

    fn same_pair(source: &Path, destination: &Path) {
        for name in ["qt", "qt-cli"] {
            assert!(
                Command::new("/usr/bin/cmp")
                    .arg(source.join(name))
                    .arg(destination.join(name))
                    .status()
                    .unwrap()
                    .success(),
                "{name} differs after installation"
            );
        }
    }

    #[test]
    fn missing_helper_leaves_no_application() {
        let home = tempfile::tempdir().unwrap();
        let executable = home.path().join("qt");
        fs::write(&executable, b"fixture").unwrap();
        assert!(
            install(&executable, home.path())
                .unwrap_err()
                .to_string()
                .contains("qt-cli")
        );
        assert!(!home.path().join("Applications/qt.app").exists());
    }

    #[test]
    fn never_reports_or_replaces_an_incomplete_installation() {
        let home = tempfile::tempdir().unwrap();
        let source = home.path().join("source");
        fs::create_dir(&source).unwrap();
        for name in ["qt", "qt-cli"] {
            let path = source.join(name);
            fs::write(&path, b"#!/bin/sh\nexit 1\n").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let exe = source.join("qt");
        build_bundle(&exe, &home.path().join("Applications/qt.app")).unwrap();
        let installed = home.path().join("Applications/qt.app/Contents/MacOS");
        let helper = installed.join("qt-cli");
        fs::remove_file(&helper).unwrap();
        assert!(install(&exe, home.path()).is_err());
        assert!(install(&installed.join("qt"), home.path()).is_err());
        assert!(!helper.exists());
        fs::write(&helper, b"preserve me").unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(install(&exe, home.path()).is_err());
        assert_eq!(fs::read(&helper).unwrap(), b"preserve me");
        fs::write(&helper, b"").unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(install(&exe, home.path()).is_err());
        let other = tempfile::tempdir().unwrap();
        assert!(install(&installed.join("qt"), other.path()).is_err());
        assert!(!other.path().join("Applications/qt.app").exists());
    }

    #[test]
    #[ignore = "requires an extracted macOS bundle"]
    fn extracted_bundle_install_is_idempotent_and_collision_safe() {
        let executable = required("QT_TEST_MAC_BUNDLE").join("Contents/MacOS/qt");
        assert!(executable.is_file());
        let home = tempfile::tempdir().unwrap();
        let home = home.path().join("home with spaces");
        fs::create_dir_all(&home).unwrap();
        install(&executable, &home).unwrap();
        let destination = home.join("Applications/qt.app");
        same_pair(
            executable.parent().unwrap(),
            &destination.join("Contents/MacOS"),
        );
        assert!(is_qt_bundle(&destination));
        verify_seal(&destination);
        install(&executable, &home).unwrap();
        let other = tempfile::tempdir().unwrap();
        let applications = other.path().join("Applications");
        fs::create_dir_all(&applications).unwrap();
        fs::write(applications.join("qt.app"), b"unrelated").unwrap();
        let error = install(&executable, other.path()).unwrap_err();
        assert!(error.to_string().contains("already exists"));
        assert_eq!(fs::read(applications.join("qt.app")).unwrap(), b"unrelated");
    }

    #[test]
    #[ignore = "requires native macOS release binaries"]
    fn release_pair_installs_in_a_disposable_home() {
        let bin = required("QT_TEST_MAC_BIN_DIR");
        let executable = bin.join("qt");
        let helper = bin.join("qt-cli");
        assert!(executable.is_file() && helper.is_file());
        let home = tempfile::tempdir().unwrap();
        let home = home.path().join("portable home with spaces");
        fs::create_dir_all(&home).unwrap();
        install(&executable, &home).unwrap();
        let macos = home.join("Applications/qt.app/Contents/MacOS");
        assert!(
            Command::new("/usr/bin/cmp")
                .arg(&helper)
                .arg(macos.join("qt-cli"))
                .status()
                .unwrap()
                .success()
        );
        let version = Command::new(macos.join("qt"))
            .arg("--version")
            .output()
            .unwrap();
        assert!(version.status.success());
        assert_eq!(
            String::from_utf8_lossy(&version.stdout).trim(),
            env!("CARGO_PKG_VERSION")
        );
        assert!(is_qt_bundle(&home.join("Applications/qt.app")));
        verify_seal(&home.join("Applications/qt.app"));
        assert!(macos.parent().unwrap().join("Resources/qt.icns").is_file());
        install(&executable, &home).unwrap();
    }
}
