//! Explicit, local, read-only joint snapshots. No script or provider sees
//! the socket, stream key or samples. Run receiver methods off the UI thread.
use super::{Manager, Pin, Selection, SurfaceKind, Workbench, WorkbenchLock, read};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    net::{Ipv4Addr, UdpSocket},
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Clone, Debug)]
pub struct Binding {
    selection: PathBuf,
    generation: u64,
    owner: Pin,
    view: String,
}

impl Binding {
    pub(super) fn new(path: &Path, state: &Selection, id: &str, view: &str) -> Self {
        Self {
            selection: path.into(),
            generation: state.generation,
            owner: state.active[id].clone(),
            view: view.into(),
        }
    }

    pub fn view(&self) -> &str {
        &self.view
    }
}

impl Workbench {
    pub fn telemetry_binding(&self) -> Option<&Binding> {
        self.telemetry.as_ref()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    stream: String,
    sequence: u64,
    shoulder: f32,
    elbow: f32,
}

#[derive(Clone, Copy)]
pub struct Pose {
    pub sequence: u64,
    pub angles: [f32; 2],
    pub received: Instant,
}

#[derive(Clone)]
pub struct Frame {
    pub port: u16,
    pub stream: String,
    pub pose: Option<Pose>,
    pub rejected: u64,
    pub missing: u64,
}

impl Frame {
    fn accept(&mut self, bytes: &[u8]) {
        let parsed = if bytes.len() <= 512 {
            serde_json::from_slice::<Sample>(bytes).ok()
        } else {
            None
        };
        let Some(sample) = parsed.filter(|s| {
            s.stream == self.stream
                && [s.shoulder, s.elbow]
                    .iter()
                    .all(|v| (-180.0..=180.0).contains(v))
                && self.pose.is_none_or(|p| s.sequence > p.sequence)
        }) else {
            self.rejected = self.rejected.saturating_add(1);
            return;
        };
        if let Some(last) = self.pose {
            // Each sample is a full pose. A gap needs no delta replay.
            self.missing += sample.sequence - last.sequence - 1;
        }
        self.pose = Some(Pose {
            sequence: sample.sequence,
            angles: [sample.shoulder, sample.elbow],
            received: Instant::now(),
        });
    }
}

pub struct Listener {
    manager: Manager,
    binding: Binding,
    dependencies: BTreeMap<String, Pin>,
    socket: UdpSocket,
    frame: Frame,
}

impl Binding {
    fn lease(&self, manager: &Manager) -> Result<(WorkbenchLock, Selection)> {
        ensure!(
            std::env::var_os("QT_SAFE_MODE").is_none(),
            "Telemetry disabled in safe mode"
        );
        let lease = manager.project_lease(&self.selection, true)?;
        let selection: Selection = read(&self.selection)?;
        ensure!(
            selection.generation == self.generation
                && selection.active.get(&self.owner.id) == Some(&self.owner)
                && self.owner.grants.contains(SurfaceKind::Telemetry.grant()),
            "Telemetry permission changed. Reload project packages."
        );
        Ok((lease, selection))
    }

    pub fn listen(self, manager: Manager, project: &Path) -> Result<Listener> {
        ensure!(
            manager.selection(project)? == self.selection,
            "Telemetry belongs to a different project"
        );
        let (_project, selection) = self.lease(&manager)?;
        let mut pending = vec![self.owner.id.clone()];
        let mut dependencies = BTreeMap::new();
        let mut leases = Vec::new();
        while let Some(id) = pending.pop() {
            if dependencies.contains_key(&id) {
                continue;
            }
            let pin = selection
                .active
                .get(&id)
                .context("Missing telemetry dependency")?;
            leases.push(manager.lease(&pin.digest, true)?);
            let package = manager.verify_pin(&id, pin, &manager.enabled()?)?;
            pending.extend(package.manifest().dependencies.keys().cloned());
            dependencies.insert(id, pin.clone());
        }
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        let frame = Frame {
            port: socket.local_addr()?.port(),
            stream: format!("{:032x}", rand::random::<u128>()),
            pose: None,
            rejected: 0,
            missing: 0,
        };
        Ok(Listener {
            manager,
            binding: self,
            dependencies,
            socket,
            frame,
        })
    }
}

impl Listener {
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Take short shared leases for one bounded batch. Never wait for input
    /// or for the next tick while a package or project is locked.
    pub fn poll(&mut self) -> Result<bool> {
        let (_project, selection) = self.binding.lease(&self.manager)?;
        let _packages = self
            .dependencies
            .values()
            .map(|p| self.manager.lease(&p.digest, true))
            .collect::<Result<Vec<_>>>()?;
        let enabled = self.manager.enabled()?;
        for (id, pin) in &self.dependencies {
            ensure!(
                selection.active.get(id) == Some(pin) && enabled.contains(&pin.digest),
                "Telemetry package or dependency disabled. Reload project packages."
            );
        }
        // Read the largest UDP datagram so oversized packets are rejected
        // consistently, including on platforms that fail on truncation.
        let mut buffer = [0; 65536];
        for i in 0..128 {
            match self.socket.recv_from(&mut buffer) {
                Ok((size, from)) if from.ip().is_loopback() => self.frame.accept(&buffer[..size]),
                Ok(_) => self.frame.rejected = self.frame.rejected.saturating_add(1),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(i != 0),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
