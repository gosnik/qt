//! Chromium's null-delimited browser pipe. No debugging port, HTTP server,
//! file URL, project path or user profile is exposed to the renderer.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
#[cfg(any(test, unix))]
use std::path::Path;
use std::{
    io::{BufRead, BufReader, Write},
    sync::Weak,
    time::{Duration, Instant},
};

#[cfg(all(test, unix))]
mod shutdown_tests;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use crate::story_profile::Profile;
#[cfg(windows)]
use windows::{Pipe, Process};

#[cfg(unix)]
use std::{os::unix::net::UnixStream as Pipe, process::Child as Process};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Insertion {
    NoField,
    Unconfirmed,
    Inserted,
}

const FLAGS: &[&str] = &[
    "--headless=new",
    "--remote-debugging-pipe",
    "--no-first-run",
    "--disable-gpu",
    "--disable-background-networking",
    "--disable-component-extensions-with-background-pages",
    "--disable-features=MediaRouter,CastMediaRouteProvider,GlobalMediaControlsCastStartStop,OptimizationHints,Translate",
    "--disable-sync",
    "--disable-extensions",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-breakpad",
    "--disable-crash-reporter",
    "--no-proxy-server",
    "--host-resolver-rules=MAP * ~NOTFOUND",
    "--password-store=basic",
    #[cfg(target_os = "macos")]
    "--use-mock-keychain",
    "--mute-audio",
    "--no-startup-window",
];

#[cfg(windows)]
fn launch() -> Result<(Process, Pipe, Profile)> {
    let home = Profile::new()?;
    let (child, host) = windows::launch(&home.path().join("player"))?;
    Ok((child, host, home))
}

#[cfg(unix)]
type Profile = tempfile::TempDir;

#[cfg(unix)]
fn launch() -> Result<(Process, Pipe, tempfile::TempDir)> {
    #[cfg(target_os = "linux")]
    let browsers = [
        "/opt/google/chrome/chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ];
    #[cfg(target_os = "macos")]
    let browsers = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ];
    launch_unix(&browsers)
}

// Chromium can start under a saturated /tmp user quota, then lose its GPU
// process on the first cache write. Prefer the OS-managed session filesystem.
// Never forward an arbitrary project or environment path to the browser.
#[cfg(target_os = "linux")]
fn runtime_home(parent: &Path, uid: u32) -> Option<tempfile::TempDir> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = parent.symlink_metadata().ok()?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o777 != 0o700 {
        return None;
    }
    tempfile::Builder::new()
        .prefix("qt-story-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .ok()
}

#[cfg(unix)]
fn private_home() -> std::io::Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    #[cfg(target_os = "linux")]
    {
        let uid = rustix::process::geteuid().as_raw();
        if let Some(home) = runtime_home(Path::new(&format!("/run/user/{uid}")), uid) {
            return Ok(home);
        }
    }
    let temp = if cfg!(target_os = "macos") {
        "/private/tmp"
    } else {
        "/tmp"
    };
    tempfile::Builder::new()
        .prefix("qt-story-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(temp)
}

#[cfg(target_os = "linux")]
#[test]
fn runtime_profile_requires_private_owned_directory() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let uid = rustix::process::geteuid().as_raw();
    let fixture = tempfile::tempdir()?;
    let parent = fixture.path().join("session");
    let link = fixture.path().join("redirect");
    std::fs::create_dir(&parent)?;
    symlink(&parent, &link)?;
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o750))?;
    assert!(runtime_home(&parent, uid).is_none());
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700))?;
    assert!(runtime_home(&link, uid).is_none());
    assert!(runtime_home(&parent, uid.wrapping_add(1)).is_none());
    let home = runtime_home(&parent, uid).context("missing private home")?;
    assert_eq!(home.path().parent(), Some(parent.as_path()));
    assert_eq!(home.path().metadata()?.permissions().mode() & 0o777, 0o700);
    home.close()?;
    assert_eq!(parent.read_dir()?.count(), 0);
    Ok(())
}

#[cfg(unix)]
fn launch_unix(browsers: &[&str]) -> Result<(Process, Pipe, tempfile::TempDir)> {
    use std::{
        os::{fd::OwnedFd, unix::process::CommandExt},
        process::{Command, Stdio},
    };
    let exe = browsers
        .iter()
        .map(Path::new)
        .find(|path| path.is_absolute() && path.is_file())
        .context(if cfg!(target_os = "macos") {
            "Install Google Chrome or Chromium in /Applications for Twine playback."
        } else {
            "Install Chrome or Chromium for Twine playback."
        })?;
    let home = private_home()?;
    let profile = home.path().join("profile");
    let (host, child) = Pipe::pair()?;
    let timeout = Some(Duration::from_secs(8));
    host.set_read_timeout(timeout)?;
    host.set_write_timeout(timeout)?;
    // Move the same full-duplex socket to descriptors 3 and 4, then
    // detach stdio. Only constant flags and a system executable are passed.
    let child = Command::new("/bin/sh")
        .env_clear()
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .env("PATH", "/usr/bin:/bin")
        .current_dir(home.path())
        .args(["-c", r#"exec "$@" 3<&0 4<&0 </dev/null"#, "qt-story"])
        .arg(exe)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(FLAGS)
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;

    Ok((child, host, home))
}

// Opening a fresh, sandboxed Chrome profile can involve several slow
// process launches. One deadline covers the whole sequence, including
// intercepted navigation and readiness probes.
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
const RELOAD_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_INTERVAL: Duration = Duration::from_millis(100);
const REPLY_TIMEOUT: Duration = Duration::from_secs(12);
const INPUT_INTERVAL: Duration = Duration::from_millis(4);
const URL: &str = "https://qt-story.invalid/";
const POLICY: &str = "sandbox allow-scripts allow-same-origin; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src data:; font-src data:; media-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; connect-src 'none'; worker-src 'none'";

pub(super) type DuringCapture<'a> = &'a mut dyn FnMut(&mut Browser) -> Result<()>;

pub(super) struct Browser {
    owner: Option<Weak<()>>,
    navigation_deadline: Option<Instant>,
    pending_bytes: Vec<u8>,
    // A pointer command may finish after the pending screenshot. Retain just
    // that reply so the nested command cannot swallow the outer response.
    capture_reply: Option<(u64, Instant, Option<Value>)>,
    child: Process,
    stream: BufReader<Pipe>,
    // Struct fields drop in declaration order. Close the process job and
    // browser pipe before removing the private profile.
    _home: Profile,
    session: Option<String>,
    id: u64,
    html: String,
    harlowe: bool,
    held_width: Option<u32>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Let Chromium finish writing its disposable profile before TempDir
        // removes it. A hung browser must not leave its renderer group behind.
        self.owner = None;
        self.navigation_deadline = None;
        self.session = None;
        #[cfg(windows)]
        {
            self.child.observe_members();
            self.stream.get_mut().close(|| self.child.exited());
        }
        #[cfg(unix)]
        {
            let _ = self.send("Browser.close", json!({}));
            use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
            // A successful Browser.close can still leave a renderer holding
            // the pipe. Observe exit without reaping: the leader's PID must
            // remain reserved until the private process group is signalled.
            let leader = Pid::from_child(&self.child);
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            let deadline = Instant::now() + Duration::from_secs(1);
            loop {
                match waitid(WaitId::Pid(leader), options) {
                    Ok(Some(_)) => break,
                    Err(rustix::io::Errno::CHILD) => return,
                    Ok(None) | Err(rustix::io::Errno::INTR) => {}
                    Err(_) => break,
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(20)));
            }
            let _ = kill_process_group(leader, Signal::KILL);
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Browser {
    #[cfg(test)]
    pub(super) fn profile(&self) -> &Path {
        self._home.path()
    }

    pub(super) fn open(
        html: String,
        width: u32,
        harlowe: bool,
        owner: Option<Weak<()>>,
    ) -> Result<Self> {
        let deadline = Instant::now() + OPEN_TIMEOUT;
        Self::check_owner(&owner)?;
        let (child, host, home) = launch()?;
        let mut b = Self {
            owner,
            navigation_deadline: Some(deadline),
            child,
            _home: home,
            stream: BufReader::new(host),
            session: None,
            id: 0,
            html: STANDARD.encode(html),
            harlowe,
            held_width: None,
            capture_reply: None,
            pending_bytes: Vec::new(),
        };
        b.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))?;
        // A temporary user-data directory alone still stores story saves in
        // LevelDB. Keep the story in a separate, off-the-record context even
        // when the OS delays removal of the surrounding browser profile.
        let context = b.call(
            "Target.createBrowserContext",
            json!({"disposeOnDetach":true}),
        )?;
        let context_id = context["browserContextId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("No private browser context")?;
        b.call(
            "Browser.setDownloadBehavior",
            json!({"behavior":"deny", "browserContextId":context_id}),
        )?;
        let target = b.call(
            "Target.createTarget",
            json!({"url":"about:blank", "browserContextId":context_id}),
        )?;
        let info = b.call(
            "Target.getTargetInfo",
            json!({"targetId":target["targetId"]}),
        )?;
        ensure!(
            info["targetInfo"]["browserContextId"] == context_id,
            "Story opened outside the private browser context"
        );
        let session = b.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
        )?;
        b.session = Some(
            session["sessionId"]
                .as_str()
                .context("No browser session")?
                .into(),
        );
        b.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":width,"height":640,"mobile":false,"deviceScaleFactor":1}),
        )?;
        b.call("Fetch.enable", json!({}))?;
        b.call("Page.navigate", json!({"url":URL}))?;
        b.ready()?;
        b.navigation_deadline = None;
        Ok(b)
    }

    fn check_owner(owner: &Option<Weak<()>>) -> Result<()> {
        if owner.as_ref().is_some_and(|w| w.strong_count() == 0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Twine player closed",
            )
            .into());
        }
        Ok(())
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        Self::check_owner(&self.owner)?;
        if self
            .navigation_deadline
            .is_some_and(|limit| Instant::now() >= limit)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Twine player navigation timed out",
            )
            .into());
        }
        self.id += 1;
        let mut msg = json!({"id":self.id,"method":method,"params":params});
        if let Some(session) = &self.session {
            msg["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&msg)?;
        bytes.push(0);
        self.stream
            .get_mut()
            .write_all(&bytes)
            .with_context(|| format!("Could not send {method} to the Twine player"))?;
        Ok(self.id)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        self.reply(id, method, None)
    }

    fn readable(&mut self, wait: Duration) -> Result<bool> {
        if !self.stream.buffer().is_empty() {
            return Ok(true);
        }
        #[cfg(unix)]
        {
            use rustix::event::{PollFd, PollFlags, Timespec, poll};
            let mut fds = [PollFd::new(self.stream.get_ref(), PollFlags::IN)];
            let timeout = Timespec {
                tv_sec: wait.as_secs() as _,
                tv_nsec: wait.subsec_nanos() as _,
            };
            match poll(&mut fds, Some(&timeout)) {
                Ok(count) => Ok(count != 0),
                Err(rustix::io::Errno::INTR) => Ok(false),
                Err(e) => Err(e.into()),
            }
        }
        #[cfg(windows)]
        Ok(self.stream.get_mut().wait_readable(wait)?)
    }

    fn reply(
        &mut self,
        id: u64,
        method: &str,
        mut input: Option<DuringCapture<'_>>,
    ) -> Result<Value> {
        // Pointer commands dispatched while capturing must finish within
        // the screenshot's remaining budget, even across fragmented frames.
        let deadline = self.capture_reply.as_ref().map_or_else(
            || {
                self.navigation_deadline
                    .unwrap_or_else(|| Instant::now() + REPLY_TIMEOUT)
            },
            |(_, deadline, _)| *deadline,
        );
        let mut last_check = Instant::now();
        loop {
            Self::check_owner(&self.owner)?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("Twine player timed out waiting for {method}"),
                )
                .into());
            }
            if let Some(dispatch) = input.as_mut() {
                if let Some((_, _, Some(value))) = self.capture_reply.as_mut() {
                    return Ok(value.take());
                }
                // A nested pointer wait may finish reading this same frame.
                // Never keep a partial reply on the outer call's stack.
                if last_check.elapsed() >= INPUT_INTERVAL
                    || !self.readable(remaining.min(INPUT_INTERVAL))?
                {
                    if Instant::now() < deadline {
                        dispatch(self)?;
                    }
                    last_check = Instant::now();
                    continue;
                }
            } else if !self
                .readable(remaining.min(CANCEL_INTERVAL))
                .with_context(|| format!("Twine player connection failed waiting for {method}"))?
            {
                // Poll may be interrupted. Never renew the deadline or resend
                // a command that may have already changed the story.
                continue;
            }
            let chunk = self
                .stream
                .fill_buf()
                .with_context(|| format!("Could not read Twine player reply to {method}"))?;
            if chunk.is_empty() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    format!("Twine player closed while waiting for {method}"),
                )
                .into());
            }
            let end = chunk.iter().position(|byte| *byte == 0);
            let len = end.unwrap_or(chunk.len());
            ensure!(
                self.pending_bytes.len() + len < 16 * 1024 * 1024,
                "Browser stopped or exceeded response limit"
            );
            self.pending_bytes.extend_from_slice(&chunk[..len]);
            self.stream.consume(len + usize::from(end.is_some()));
            if end.is_none() {
                continue;
            }
            let mut msg: Value = serde_json::from_slice(&self.pending_bytes)?;
            self.pending_bytes.clear();
            if msg["id"] == id {
                ensure!(msg.get("error").is_none(), "Browser could not run {method}");
                return Ok(msg["result"].take());
            }
            if let Some((capture_id, _, slot)) = &mut self.capture_reply
                && msg["id"] == *capture_id
            {
                ensure!(
                    slot.is_none() && msg.get("error").is_none(),
                    "Browser screenshot failed"
                );
                *slot = Some(msg["result"].take());
                continue;
            }
            if msg["method"] == "Fetch.requestPaused" {
                let p = &msg["params"];
                if p["request"]["url"] == URL
                    && p["resourceType"] == "Document"
                    && p["request"]["method"] == "GET"
                {
                    self.send("Fetch.fulfillRequest",json!({"requestId":p["requestId"],"responseCode":200,"responseHeaders":[{"name":"Content-Type","value":"text/html; charset=utf-8"},{"name":"Content-Security-Policy","value":POLICY},{"name":"Cache-Control","value":"no-store"}],"body":self.html}))?;
                } else {
                    self.send(
                        "Fetch.failRequest",
                        json!({"requestId":p["requestId"],"errorReason":"BlockedByClient"}),
                    )?;
                }
            }
        }
    }

    pub(super) fn eval(&mut self, script: &str) -> Result<Value> {
        let mut result = self.call(
            "Runtime.evaluate",
            json!({"expression":script,"awaitPromise":true,"returnByValue":true,"timeout":4000}),
        )?;
        ensure!(
            result["exceptionDetails"].is_null(),
            "Story could not perform this action"
        );
        Ok(result["result"]["value"].take())
    }

    pub(super) fn type_text(&mut self, index: usize, text: &str) -> Result<()> {
        self.eval(&format!("(()=>{{const e=window.__qtFields[{index}]; if(!e?.isConnected || e.disabled || e.readOnly || e.options) throw Error(); e.focus(); e.select(); if(document.activeElement!==e)throw Error()}})()"))?;
        self.call("Input.insertText", json!({"text":text}))?;
        Ok(())
    }

    pub(super) fn insert(&mut self, text: &str) -> Result<Insertion> {
        ensure!(text.len() <= 16384, "Text too long");
        // CDP accepts insertText even with no target or cancelled beforeinput.
        // Keep a one-use observer in a remote closure, not on the story window.
        // Only the length of a trusted edit returns to the host.
        let observer = self.call(
            "Runtime.evaluate",
            json!({
                "expression": include_str!("observe-insertion.js"), "timeout":4000
            }),
        )?;
        let Some(handle) = observer["result"]["objectId"]
            .as_str()
            .filter(|_| observer["result"]["type"] == "function")
        else {
            return Ok(Insertion::NoField);
        };
        self.call("Input.insertText", json!({"text":text}))?;
        let result = self.call(
            "Runtime.callFunctionOn",
            json!({
                "objectId":handle, "functionDeclaration":"function(){return this()}",
                "returnByValue":true, "timeout":4000
            }),
        )?;
        self.call("Runtime.releaseObject", json!({"objectId":handle}))?;
        Ok(
            if result["result"]["value"].as_u64() == Some(text.encode_utf16().count() as u64) {
                Insertion::Inserted
            } else {
                Insertion::Unconfirmed
            },
        )
    }
    pub(super) fn pointer(&mut self, width: u32, path: &[[f32; 2]], press: bool) -> Result<()> {
        ensure!(self.held_width.is_none(), "Release the held pointer first");
        ensure!(
            (1..=64).contains(&path.len())
                && path
                    .iter()
                    .all(|[x, y]| (0.0..width as f32).contains(x) && (0.0..640.).contains(y)),
            "Gesture outside the story viewport"
        );
        let [x, y] = path[0];
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type":"mouseMoved","x":x,"y":y}),
        )?;
        if press {
            self.call("Input.dispatchMouseEvent",json!({"type":"mousePressed","button":"left","buttons":1,"clickCount":1,"x":x,"y":y}))?;
            for [x, y] in &path[1..] {
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseMoved","button":"left","buttons":1,"x":x,"y":y}),
                )?;
            }
            let [x, y] = path[path.len() - 1];
            self.call("Input.dispatchMouseEvent",json!({"type":"mouseReleased","button":"left","buttons":0,"clickCount":1,"x":x,"y":y}))?;
        }
        Ok(())
    }
    /// A real pointer press can span visible frames until explicitly released.
    pub(super) fn hold(&mut self, width: u32, point: [f32; 2], phase: super::Hold) -> Result<()> {
        let [x, y] = point;
        ensure!(
            (0.0..width as f32).contains(&x) && (0.0..640.).contains(&y),
            "Gesture outside the story viewport"
        );
        match phase {
            super::Hold::Start => {
                ensure!(self.held_width.is_none(), "Pointer is already held");
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseMoved","x":x,"y":y,"buttons":0}),
                )?;
                self.call("Input.dispatchMouseEvent", json!({"type":"mousePressed","button":"left","buttons":1,"clickCount":1,"x":x,"y":y}))?;
                self.held_width = Some(width);
            }
            super::Hold::Move => {
                ensure!(
                    self.held_width == Some(width),
                    "No held pointer in this viewport"
                );
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseMoved","button":"left","buttons":1,"x":x,"y":y}),
                )?;
            }
            super::Hold::End => {
                ensure!(
                    self.held_width == Some(width),
                    "No held pointer in this viewport"
                );
                self.call("Input.dispatchMouseEvent", json!({"type":"mouseReleased","button":"left","buttons":0,"clickCount":1,"x":x,"y":y}))?;
                self.held_width = None;
            }
        }
        Ok(())
    }
    pub(super) fn leave(&mut self) -> Result<()> {
        ensure!(self.held_width.is_none(), "Release the held pointer first");
        // Only this constant, button-free move may leave the page viewport.
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type":"mouseMoved","x":-1,"y":-1,"buttons":0}),
        )?;
        Ok(())
    }
    pub(super) fn scroll(&mut self, width: u32, [x, y]: [f32; 2], delta: i32) -> Result<()> {
        ensure!(self.held_width.is_none(), "Release the held pointer first");
        ensure!(
            (0.0..width as f32).contains(&x)
                && (0.0..640.).contains(&y)
                && (-super::MAX_WHEEL_PIXELS..=super::MAX_WHEEL_PIXELS).contains(&delta),
            "Invalid story scroll"
        );
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type":"mouseWheel","x":x,"y":y,"deltaX":0,"deltaY":delta}),
        )?;
        Ok(())
    }

    pub(super) fn key(&mut self, key: &str, code: u8) -> Result<()> {
        let physical = if code == 32 { "Space" } else { key };
        for event in ["keyDown", "keyUp"] {
            self.call("Input.dispatchKeyEvent", json!({"type":event,"text":if event=="keyDown"{match code{13=>"\r",32=>" ",_=>""}}else{""},"key":key,"code":physical,"windowsVirtualKeyCode":code,"nativeVirtualKeyCode":code}))?;
        }
        Ok(())
    }

    pub(super) fn reload(&mut self) -> Result<()> {
        self.navigation_deadline = Some(Instant::now() + RELOAD_TIMEOUT);
        let result = self
            .call("Page.navigate", json!({"url":URL}))
            .and_then(|_| {
                self.held_width = None;
                self.ready()
            });
        self.navigation_deadline = None;
        result
    }
    pub(super) fn ready(&mut self) -> Result<()> {
        let ready = if self.harlowe {
            "typeof window.__qtVisit==='function' && !!document.querySelector('tw-passage')"
        } else {
            "window.SugarCube?.version.toString()==='2.37.3+10338' && document.querySelector('.passage')?.getClientRects().length > 0"
        };
        for _ in 0..80 {
            match self.eval(ready) {
                Ok(value) if value == true => return Ok(()),
                // Navigation may replace the JS execution context. Transport
                // failure, though, cannot be fixed by evaluating more code.
                Err(error) if error.is::<std::io::Error>() => return Err(error),
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        bail!(
            "{} did not start",
            if self.harlowe {
                "Harlowe 3.3.9"
            } else {
                "SugarCube 2.37.3"
            }
        )
    }

    pub(super) fn capture(
        &mut self,
        height: u32,
        width: u32,
        viewport: bool,
        input: Option<DuringCapture<'_>>,
    ) -> Result<egui::ColorImage> {
        let options = if viewport {
            json!({"format":"png","captureBeyondViewport":false})
        } else {
            json!({"format":"png","captureBeyondViewport":true,"clip":{"x":0,"y":0,"height":height,"width":width,"scale":1}})
        };
        let method = "Page.captureScreenshot";
        let value = if let Some(dispatch) = input {
            let id = self.send(method, options)?;
            self.capture_reply = Some((id, Instant::now() + REPLY_TIMEOUT, None));
            let result = self.reply(id, method, Some(dispatch));
            self.capture_reply = None;
            result?
        } else {
            self.call(method, options)?
        };
        let png = STANDARD.decode(value["data"].as_str().context("No player frame")?)?;
        let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.to_rgba8();
        ensure!(
            !viewport || pixels.dimensions() == (width, 640),
            "Unexpected story viewport dimensions"
        );
        Ok(egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.as_raw(),
        ))
    }
}

#[cfg(all(test, unix))]
#[test]
fn private_pipe_handles_bundle_paths_and_an_unresponsive_child() -> Result<()> {
    use std::{fs, os::unix::fs::PermissionsExt};

    let apps = tempfile::tempdir()?;
    let missing = apps.path().join("Missing Browser");
    let exe = apps
        .path()
        .join("Test Browser.app/Contents/MacOS/Test Browser");
    assert!(launch_unix(&[missing.to_str().unwrap()]).is_err());
    fs::create_dir_all(exe.parent().unwrap())?;
    // Act as a browser which exchanges data on the pipe, then ignores close.
    fs::write(
        &exe,
        r#"#!/bin/sh
set -eu
test "$HOME" = "$TMPDIR"
test "$HOME" = "$PWD"
test "$1" = "--user-data-dir=$HOME/profile"
test "$PATH" = "/usr/bin:/bin"
test -z "${QT_CODING_AGENT_DIR-}"
read -r request <&3
printf '%s\n' "$request" "$@" >&4
printf 'end\n' >&4
exec /bin/sleep 30
"#,
    )?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    let (child, mut host, home) = launch_unix(&[missing.to_str().unwrap(), exe.to_str().unwrap()])?;
    let private = home.path().to_owned();
    host.write_all(b"hello\n")?;
    let mut stream = BufReader::new(host);
    let mut lines = (&mut stream).lines();
    assert_eq!(lines.next().transpose()?.as_deref(), Some("hello"));
    let mut flags = Vec::new();
    for line in lines {
        let line = line?;
        if line == "end" {
            break;
        }
        flags.push(line);
    }
    assert!(flags.iter().any(|flag| flag == "--remote-debugging-pipe"));
    assert!(
        !flags
            .iter()
            .any(|flag| flag == "--no-sandbox" || flag.starts_with("--remote-debugging-port"))
    );
    let browser = Browser {
        child,
        _home: home,
        stream,
        session: None,
        id: 0,
        html: String::new(),
        harlowe: false,
        held_width: None,
        pending_bytes: Vec::new(),
        owner: None,
        navigation_deadline: None,
        capture_reply: None,
    };
    let start = Instant::now();
    drop(browser);
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!private.exists());
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn pointer_reply_does_not_consume_an_earlier_screenshot() -> Result<()> {
    check_screenshot_order(false)
}

#[cfg(all(test, unix))]
#[test]
fn held_move_reaches_browser_during_fragmented_screenshot() -> Result<()> {
    check_screenshot_order(true)
}

#[cfg(all(test, unix))]
fn test_browser(host: Pipe) -> Result<Browser> {
    use std::os::unix::process::CommandExt;
    Ok(Browser {
        child: std::process::Command::new("/usr/bin/true")
            .process_group(0)
            .spawn()?,
        _home: tempfile::tempdir()?,
        stream: BufReader::new(host),
        session: None,
        id: 0,
        html: String::new(),
        harlowe: true,
        held_width: None,
        pending_bytes: Vec::new(),
        owner: None,
        navigation_deadline: None,
        capture_reply: None,
    })
}

#[cfg(all(test, unix))]
fn check_screenshot_order(fragmented: bool) -> Result<()> {
    use std::io::Cursor;
    // A deterministic peer withholds the screenshot until the pointer
    // request arrives, then writes both replies in the opposite order to
    // the two active waits. No browser installation or display is needed.
    let (host, peer) = Pipe::pair()?;
    for socket in [&host, &peer] {
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    }
    let mut browser = test_browser(host)?;
    browser.held_width = Some(1);
    let peer = std::thread::spawn(move || -> Result<()> {
        let mut stream = BufReader::new(peer);
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(1, 640).write_to(&mut bytes, image::ImageFormat::Png)?;
        let screenshot =
            json!({"id":1,"result":{"data": STANDARD.encode(bytes.into_inner())}}).to_string();
        let (prefix, tail) = screenshot.split_at(if fragmented { 17 } else { 0 });
        for method in ["Page.captureScreenshot", "Input.dispatchMouseEvent"] {
            let mut request = Vec::new();
            stream.read_until(0, &mut request)?;
            assert_eq!(request.pop(), Some(0));
            let message: Value = serde_json::from_slice(&request)?;
            assert_eq!(message["method"], method);
            if method == "Page.captureScreenshot" {
                stream.get_mut().write_all(prefix.as_bytes())?;
            }
        }
        let motion = json!({"id":2,"result":{}});
        write!(stream.get_mut(), "{tail}\0{motion}\0")?;
        Ok(())
    });
    let mut dispatched = 0;
    let frame = browser.capture(
        640,
        1,
        true,
        Some(&mut |browser| {
            // Make the dependency deterministic even if the peer starts late.
            if fragmented && browser.pending_bytes.len() < 17 {
                return Ok(());
            }
            dispatched += 1;
            browser.hold(1, [0., 12.], super::Hold::Move)
        }),
    )?;
    peer.join().unwrap()?;
    assert_eq!(frame.size, [1, 640]);
    assert_eq!(dispatched, 1);
    assert!(browser.capture_reply.is_none());
    assert!(browser.pending_bytes.is_empty());
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn nested_pointer_wait_obeys_capture_deadline_and_does_not_replay() -> Result<()> {
    use std::io::Read;
    let (host, mut peer) = Pipe::pair()?;
    // Simulate the start of a screenshot, then stall mid-message while
    // handling a nested pointer command. The peer remains connected.
    peer.write_all(br#"{"id":1,"result":"#)?;
    let mut browser = test_browser(host)?;
    browser.id = 1;
    browser.capture_reply = Some((1, Instant::now() + Duration::from_millis(100), None));
    let start = Instant::now();
    let error = browser
        .call("Input.dispatchMouseEvent", json!({}))
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::TimedOut
    );
    assert!(error.to_string().contains("Input.dispatchMouseEvent"));
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(browser.pending_bytes, br#"{"id":1,"result":"#);
    drop(browser);
    let mut requests = Vec::new();
    peer.read_to_end(&mut requests)?;
    assert_eq!(
        String::from_utf8(requests)?
            .matches("Input.dispatchMouseEvent")
            .count(),
        1
    );
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn closed_browser_ends_readiness_check_without_retrying() -> Result<()> {
    let (host, peer) = Pipe::pair()?;
    peer.shutdown(std::net::Shutdown::Write)?;
    let mut browser = test_browser(host)?;
    let error = browser.ready().unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
    assert_eq!(browser.id, 1);
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn closing_tab_interrupts_inflight_reload_before_readiness_probe() -> Result<()> {
    use std::sync::Arc;
    let (host, peer) = Pipe::pair()?;
    let mut browser = test_browser(host)?;
    let lifetime = Arc::new(());
    browser.owner = Some(Arc::downgrade(&lifetime));
    let close = std::thread::spawn(move || {
        let mut peer = BufReader::new(peer);
        let mut request = Vec::new();
        peer.read_until(0, &mut request).unwrap();
        drop(lifetime);
        (request, peer)
    });
    let start = Instant::now();
    let err = browser.reload().unwrap_err();
    assert_eq!(
        err.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::Interrupted
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    let (mut request, _peer) = close.join().unwrap();
    assert_eq!(request.pop(), Some(0));
    assert_eq!(
        serde_json::from_slice::<Value>(&request)?["method"],
        "Page.navigate"
    );
    assert!(browser.navigation_deadline.is_none());
    assert!(browser.eval("true").is_err());
    assert_eq!(browser.id, 1);
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn navigation_probes_share_a_single_expiry() -> Result<()> {
    let (host, mut peer) = Pipe::pair()?;
    let mut browser = test_browser(host)?;
    browser.navigation_deadline = Some(Instant::now() + Duration::from_millis(150));
    peer.write_all(b"{\"id\":1,\"result\":{\"result\":{\"value\":false}}}\0")?;
    let start = Instant::now();
    let error = browser.ready().unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::TimedOut
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(browser.id, 2);
    assert!(browser.eval("true").is_err());
    assert_eq!(browser.id, 2);
    Ok(())
}
