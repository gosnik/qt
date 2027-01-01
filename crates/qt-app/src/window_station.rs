//! Windows services and SSH jobs may create HWNDs without a usable display.
//! Check the process station before opening a project or starting the renderer.
use anyhow::{Context, Result, ensure};
use windows::Win32::{
    Foundation::HANDLE,
    System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
    },
    UI::WindowsAndMessaging::WSF_VISIBLE,
};

pub(super) fn require_interactive() -> Result<()> {
    let mut flags = USEROBJECTFLAGS::default();
    // SAFETY: Windows owns the current process station. Borrow it for this
    // synchronous query and supply a writable buffer of the requested type.
    unsafe {
        let station =
            GetProcessWindowStation().context("Cannot access the Windows window station")?;
        GetUserObjectInformationW(
            HANDLE(station.0),
            UOI_FLAGS,
            Some(std::ptr::from_mut(&mut flags).cast()),
            size_of::<USEROBJECTFLAGS>() as u32,
            None,
        )
        .context("Cannot check Windows desktop availability")?;
    }
    ensure!(
        flags.dwFlags & WSF_VISIBLE as u32 != 0,
        "QT needs an interactive Windows desktop. Open QT from a signed-in desktop, use qt-cli in a terminal, or run qt serve for headless access."
    );
    Ok(())
}
