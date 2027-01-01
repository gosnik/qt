//! Local desktop dialogs only. No project text is evaluated as shell code.
//! Results belong to the form that launched the picker and never auto-open a project.
use std::{path::PathBuf, process::Command};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Folder,
    Files,
}

#[derive(Default, Clone)]
pub(crate) struct Picker {
    pending: Option<async_channel::Receiver<anyhow::Result<Vec<String>>>>,
    error: Option<String>,
}

impl Picker {
    pub(crate) fn button(&mut self, ui: &mut egui::Ui, kind: Kind) -> Vec<String> {
        let label = match kind {
            Kind::Folder => "Browse…",
            Kind::Files => "Browse files…",
        };
        if ui
            .add_enabled(self.pending.is_none(), egui::Button::new(label))
            .clicked()
        {
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some(rx);
            self.error = None;
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send_blocking(pick(kind));
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(async_channel::TryRecvError::Empty) => return vec![],
                Err(_) => Err(anyhow::anyhow!("Dialog closed unexpectedly")),
            };
            self.pending = None;
            match result {
                Ok(paths) => return paths,
                Err(e) => {
                    self.error = Some(format!("Picker unavailable ({e}). Type a path instead."))
                }
            }
        }
        if let Some(error) = &self.error {
            ui.weak(error);
        }
        vec![]
    }
}

fn pick(kind: Kind) -> anyhow::Result<Vec<String>> {
    let mut command = dialog(kind);
    let output = command.stdin(std::process::Stdio::null()).output()?;
    if output.status.code() == Some(1) && output.stderr.is_empty() {
        return Ok(vec![]);
    }
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let value = String::from_utf8(output.stdout)?;
    let value = value
        .strip_suffix('\n')
        .unwrap_or(&value)
        .trim_end_matches('\r');
    if value.is_empty() {
        return Ok(vec![]);
    }
    let mut paths = Vec::new();
    for raw in value.split('\u{1f}') {
        let path = PathBuf::from(raw);
        anyhow::ensure!(
            path.is_absolute()
                && !raw.contains(['\r', '\n'])
                && if kind == Kind::Folder {
                    path.is_dir()
                } else {
                    path.is_file()
                },
            "Invalid or unavailable selection"
        );
        paths.push(raw.to_owned());
    }
    anyhow::ensure!(kind == Kind::Files || paths.len() == 1, "Choose one folder");
    Ok(paths)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn dialog(kind: Kind) -> Command {
    let mut cmd = Command::new("/usr/bin/zenity");
    cmd.arg("--file-selection");
    match kind {
        Kind::Folder => cmd.args(["--directory", "--title=Project folder"]),
        Kind::Files => cmd.args([
            "--multiple",
            "--separator=\u{1f}",
            "--title=Add project files",
        ]),
    };
    cmd
}

#[cfg(target_os = "macos")]
fn dialog(kind: Kind) -> Command {
    let mut cmd = Command::new("/usr/bin/osascript");
    let script = match kind {
        Kind::Folder => "return POSIX path of (choose folder with prompt \"Project folder\")",
        Kind::Files => {
            r#"set chosen to choose file with prompt "Add project files" with multiple selections allowed
set names to {}
repeat with f in chosen
    set end of names to POSIX path of f
end repeat
set AppleScript's text item delimiters to ASCII character 31
return names as text"#
        }
    };
    cmd.args([
        "-e",
        &format!("try\n{script}\non error number -128\nreturn \"\"\nend try"),
    ]);
    cmd
}

#[cfg(windows)]
fn dialog(kind: Kind) -> Command {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut cmd =
        Command::new(PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    let script = match kind {
        Kind::Folder => {
            "$d=New-Object System.Windows.Forms.FolderBrowserDialog; if($d.ShowDialog() -eq 'OK'){[Console]::Write($d.SelectedPath)}"
        }
        Kind::Files => {
            "$d=New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect=$true; if($d.ShowDialog() -eq 'OK'){[Console]::Write($d.FileNames -join [char]31)}"
        }
    };
    cmd.creation_flags(0x08000000).args(["-NoProfile","-STA","-NonInteractive","-Command",
        &format!("[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); Add-Type -AssemblyName System.Windows.Forms; {script}")]);
    cmd
}
