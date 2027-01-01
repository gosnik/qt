use super::*;
use anyhow::{Result, ensure};
use std::{
    fs::{self, File},
    io::Read,
};

const LIMIT: u64 = 4 * 1024 * 1024;
pub(super) struct Store {
    pub(super) file: PathBuf,
    _lease: File,
}
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    workspace: State,
}

impl Store {
    pub(super) fn open(home: &std::path::Path) -> Result<(Option<Self>, State)> {
        let dir = home.join("navigation");
        fs::create_dir_all(&dir)?;
        let file = dir.join("atlas.json");
        let lease = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("atlas.lock"))?;
        let writer = match lease.try_lock() {
            Ok(()) => Some(Self {
                file: file.clone(),
                _lease: lease,
            }),
            Err(fs::TryLockError::WouldBlock) => None,
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        };
        let state = if file.try_exists()? {
            let mut bytes = Vec::new();
            File::open(file)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= LIMIT, "atlas is too large");
            let saved: Saved = serde_json::from_slice(&bytes)?;
            let state = saved.workspace;
            let valid = |v: Vec2| v.is_finite() && v.abs().max_elem() < 1e9;
            let camera = |c: Camera| {
                valid(c.center) && (Camera::MIN_SCALE..=Camera::MAX_SCALE).contains(&c.scale)
            };
            ensure!(
                saved.version == 1
                    && camera(state.camera)
                    && state.marks.len() <= 64
                    && state.positions.values().all(|v| valid(*v))
                    && state.marks.values().all(|m| camera(m.camera)),
                "invalid atlas data"
            );
            state
        } else {
            State::default()
        };
        Ok((writer, state))
    }
}
impl State {
    pub(in crate::desktop) fn write(self, path: &std::path::Path) -> Result<()> {
        let value = serde_json::to_value(Saved {
            version: 1,
            workspace: self,
        })?;
        ensure!(
            (serde_json::to_vec_pretty(&value)?.len() as u64) < LIMIT,
            "atlas is too large"
        );
        qt_core::config::write_json_atomic(path, &value, true)
    }
}
