use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};

use super::{create_dir, installed};

const DESKTOP_ENTRY: &str = include_str!("../../../../packaging/linux/qt.desktop");
const ICON_SVG: &[u8] = include_bytes!("../../../../packaging/icons/qt.svg");
const ICON_PNG: &[u8] = include_bytes!("../../../../packaging/icons/png/qt-128.png");

pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    static ICON: OnceLock<Option<Arc<image::RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
            .ok()
            .map(|image| Arc::new(image.into_rgba8()))
    })
    .clone()
}

pub(super) fn install(executable: &Path, home: &Path) -> Result<String> {
    let data = absolute_env_path("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let target = appimage(executable).unwrap_or_else(|| executable.to_owned());
    let entry = desktop_entry(&target, home)?;

    write(&data.join("icons/hicolor/scalable/apps/qt.svg"), ICON_SVG)?;
    write(&data.join("icons/hicolor/128x128/apps/qt.png"), ICON_PNG)?;
    let launcher = data.join("applications/qt.desktop");
    write(&launcher, entry.as_bytes())?;
    Ok(installed(&launcher))
}

fn absolute_env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn appimage(executable: &Path) -> Option<PathBuf> {
    // APPIMAGE also reaches child processes. Use it only for qt in this mount.
    let mount = absolute_env_path("APPDIR")?;
    absolute_env_path("APPIMAGE").filter(|image| executable.starts_with(mount) && image.is_file())
}

fn desktop_entry(executable: &Path, home: &Path) -> Result<String> {
    let executable = executable
        .to_str()
        .context("The executable path must be UTF-8")?;
    let home = home
        .to_str()
        .context("The home directory path must be UTF-8")?;
    // The path is a positional shell argument. A desktop parser can reject
    // names containing '=' or check the executable before expanding '%%'.
    let command = format!(
        "/bin/sh -c {} {}",
        exec_argument("exec \"$0\""),
        exec_argument(executable)
    );
    Ok(DESKTOP_ENTRY.replacen(
        "Exec=qt\n",
        &format!(
            "Exec={command}\nPath={}\n",
            escape_value(home).replace(' ', "\\s")
        ),
        1,
    ))
}

fn exec_argument(argument: &str) -> String {
    let quoted = argument
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('%', "%%");
    format!("\"{}\"", escape_value(&quoted))
}

fn escape_value(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn write(path: &Path, data: &[u8]) -> Result<()> {
    let directory = path.parent().context("Locate the launcher directory")?;
    create_dir(directory)?;
    let result = (|| -> Result<()> {
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(data)?;
        temporary.persist(path).map_err(|err| err.error)?;
        Ok(())
    })();
    result.with_context(|| format!("Write {}", path.display()))
}
