use super::*;
use crate::workbench::{digest, pack};
use qt_core::AgentHome;
use std::{collections::BTreeSet, fs, net::SocketAddr, time::Duration};

fn send(socket: &UdpSocket, address: SocketAddr, stream: &str, seq: u64, a: f32, b: f32) {
    let bytes = serde_json::to_vec(&serde_json::json!({
        "stream":stream,"sequence":seq,"shoulder":a,"elbow":b
    }))
    .unwrap();
    socket.send_to(&bytes, address).unwrap();
}

fn receive(listener: &mut Listener, count: u64) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        listener.poll().unwrap();
        let frame = listener.frame();
        if frame.rejected + frame.pose.map_or(0, |p| p.sequence) >= count {
            return;
        }
        assert!(Instant::now() < deadline, "UDP receive timed out");
        std::thread::yield_now();
    }
}

#[test]
fn local_stream_is_project_bound_revocable_and_bounded() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = AgentHome::new(temp.path().join("home"));
    let manager = Manager::new(&home);
    let other_manager = Manager::new(&home);
    let project = temp.path().join("project");
    let other = temp.path().join("other");
    fs::create_dir(&project)?;
    fs::create_dir(&other)?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/telemetry");
    let bytes = pack::pack(&source)?;
    let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
    manager.enable(&hash, true)?;
    let grants = BTreeSet::from(["telemetry.read".to_owned()]);
    let workbench = manager.activate(&project, &hash, grants.clone())?;
    let binding = workbench.telemetry_binding().unwrap().clone();
    assert!(binding.clone().listen(Manager::new(&home), &other).is_err());
    let mut listener = binding.clone().listen(Manager::new(&home), &project)?;
    let frame = listener.frame().clone();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, frame.port));
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    send(&socket, address, &frame.stream, 1, 10., -20.);
    receive(&mut listener, 1);
    assert_eq!(listener.frame().pose.unwrap().angles, [10., -20.]);
    send(&socket, address, "wrong", 2, 0., 0.);
    send(&socket, address, &frame.stream, 1, 0., 0.);
    send(&socket, address, &frame.stream, 2, 181., 0.);
    socket.send_to(&vec![b'x'; 513], address)?;
    receive(&mut listener, 5);
    assert_eq!(listener.frame().rejected, 4);
    send(&socket, address, &frame.stream, 5, 30., 45.);
    receive(&mut listener, 9);
    assert_eq!(listener.frame().missing, 3);
    for seq in 6..=135 {
        send(&socket, address, &frame.stream, seq, 0., 0.);
    }
    listener.poll()?;
    assert!(listener.frame().pose.unwrap().sequence <= 133);
    // Some platforms have a receive queue smaller than this burst.
    // A fresh full snapshot must recover even if the tail was dropped.
    listener.poll()?;
    send(&socket, address, &frame.stream, 136, 20., 45.);
    receive(&mut listener, 140);
    assert_eq!(listener.frame().pose.unwrap().angles, [20., 45.]);
    let reconnect = binding.clone().listen(Manager::new(&home), &project)?;
    assert_ne!(reconnect.frame().stream, frame.stream);
    drop(reconnect);
    other_manager.enable(&hash, false)?;
    assert!(listener.poll().is_err());
    other_manager.enable(&hash, true)?;
    other_manager.revoke(&project, "example.telemetry.workbench")?;
    assert!(listener.poll().is_err());
    other_manager.activate(&project, &hash, grants)?;
    assert!(binding.listen(Manager::new(&home), &project).is_err());
    Ok(())
}
