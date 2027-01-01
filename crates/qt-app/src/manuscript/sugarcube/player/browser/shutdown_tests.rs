use super::*;
use std::{fs, io::Read, os::unix::fs::PermissionsExt};

#[test]
fn close_releases_renderer_pipe_after_leader_exit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let exe = root.path().join("browser-fixture");
    let close = serde_json::to_vec(&json!({"id":1,"method":"Browser.close","params":{}}))?;
    for termination in ["exit 0", "exit 19", "kill -TERM $$"] {
        // A surviving renderer keeps the pipe open for six seconds unless
        // the player also closes the group after a normal or failed exit.
        fs::write(
            &exe,
            format!(
                r#"#!/bin/sh
set -eu
sleep 6 >&4 &
dd bs=1 count={} <&3 >&4 2>/dev/null
{termination}
"#,
                close.len() + 1
            ),
        )?;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
        let (child, host, home) = launch_unix(&[exe.to_str().unwrap()])?;
        let mut probe = host.try_clone()?;
        let private = home.path().to_owned();
        let browser = Browser {
            child,
            _home: home,
            stream: BufReader::new(host),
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
        assert!(!private.exists());
        probe.set_read_timeout(Some(Duration::from_secs(1)))?;
        let mut reply = vec![0; close.len() + 1];
        probe.read_exact(&mut reply)?;
        assert_eq!(reply.pop(), Some(0));
        assert_eq!(reply, close);
        assert_eq!(
            probe.read(&mut [0])?,
            0,
            "renderer still connected after {termination}"
        );
        assert!(start.elapsed() < Duration::from_secs(4));
    }
    Ok(())
}
