//! Current-user registration with the platform's application launcher.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

#[cfg(target_os = "linux")]
pub use linux::window_icon;
#[cfg(target_os = "macos")]
pub use macos::bundle_for;

#[cfg(target_os = "linux")]
pub const LABEL: &str = "Add to Applications Menu";
#[cfg(target_os = "macos")]
pub const LABEL: &str = "Add to Applications";
#[cfg(windows)]
pub const LABEL: &str = "Add to Start Menu";

static INSTALL_LOCK: Mutex<()> = Mutex::new(());

pub fn install() -> Result<String> {
    let _install = INSTALL_LOCK
        .lock()
        .map_err(|_| anyhow::anyhow!("Launcher registration was interrupted"))?;
    let executable = std::env::current_exe().context("Locate the running qt executable")?;
    let home = std::env::home_dir()
        .filter(|path| path.is_absolute() && path.is_dir())
        .context("Locate your home directory")?;
    platform::install(&executable, &home)
}

fn installed(path: &Path) -> String {
    format!("qt is available at {}", path.display())
}

fn create_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).with_context(|| format!("Create {}", path.display()))
}
