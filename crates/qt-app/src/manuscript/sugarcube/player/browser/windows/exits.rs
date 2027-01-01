//! Job accounting and a signalled process handle are separate observations.
//! Retain handles before graceful close, while descendants are still visible.
use super::*;
use ::windows::{
    Win32::System::{
        JobObjects::{IsProcessInJob, JobObjectBasicProcessIdList, QueryInformationJobObject},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE},
    },
    core::BOOL,
};

const LIMIT: usize = 64;

// JOBOBJECT_BASIC_PROCESS_ID_LIST with room for a bounded set of descendants.
#[repr(C)]
struct Members {
    assigned: u32,
    listed: u32,
    ids: [usize; LIMIT],
}

#[derive(Default)]
pub(super) struct Exits {
    handles: Vec<(u32, OwnedHandle)>,
    missed: usize,
}

fn member(job: HANDLE, id: u32) -> Option<OwnedHandle> {
    // SAFETY: no handle is inherited. The owned process handle pins identity
    // across the membership check and all later waits, even on PID reuse.
    unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            id,
        )
        .ok()?;
        let owned = OwnedHandle::from_raw_handle(h.0);
        let mut inside = BOOL::default();
        IsProcessInJob(h, Some(job), &mut inside).ok()?;
        inside.as_bool().then_some(owned)
    }
}

impl Exits {
    pub(super) fn capture(&mut self, job: HANDLE) {
        let mut members = Members {
            assigned: 0,
            listed: 0,
            ids: [0; LIMIT],
        };
        // SAFETY: the caller owns the job. The aligned buffer contains the
        // two DWORD counts followed by pointer-sized process identifiers.
        let result = unsafe {
            QueryInformationJobObject(
                Some(job),
                JobObjectBasicProcessIdList,
                std::ptr::from_mut(&mut members).cast(),
                size_of_val(&members) as u32,
                None,
            )
        };
        if result.is_err() || members.listed as usize > LIMIT {
            self.missed += 1;
            return;
        }
        for &raw in &members.ids[..members.listed as usize] {
            let Ok(id) = u32::try_from(raw) else {
                self.missed += 1;
                continue;
            };
            if self.handles.iter().any(|(seen, _)| *seen == id) {
                continue;
            }
            if self.handles.len() < LIMIT
                && let Some(handle) = member(job, id)
            {
                self.handles.push((id, handle));
            } else {
                self.missed += 1;
            }
        }
    }

    pub(super) fn wait(&self, deadline: Instant) {
        #[cfg(test)]
        let (mut remaining, start) = (0, Instant::now());
        #[cfg(test)]
        let pending = self
            .handles
            .iter()
            .filter(|(_, handle)| {
                // SAFETY: take a nonblocking sample of every owned handle before waiting.
                unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) != WAIT_OBJECT_0 }
            })
            .count();
        for (_, handle) in &self.handles {
            let handle = HANDLE(handle.as_raw_handle());
            // SAFETY: all handles are owned by this snapshot and have
            // SYNCHRONIZE. All waits share the job's original deadline.
            let ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32;
            let _status = unsafe { WaitForSingleObject(handle, ms) };
            #[cfg(test)]
            if _status != WAIT_OBJECT_0 {
                remaining += 1;
            }
        }
        #[cfg(test)]
        eprintln!(
            "Twine process exits observed={} missed={} pending={pending} remaining={remaining} wait_ms={}",
            self.handles.len(),
            self.missed,
            start.elapsed().as_millis()
        );
    }
}

#[test]
#[ignore = "requires Windows and sandboxed Chrome in a disposable session"]
fn live_browser_members_are_private_and_signal_on_exit() -> Result<()> {
    let profile = Profile::new()?;
    let path = profile.path().to_owned();
    let (child, pipe) = launch(&path.join("player"))?;
    let job = HANDLE(child.job.as_raw_handle());
    assert!(member(job, std::process::id()).is_none());
    let mut observed = Exits::default();
    observed.capture(job);
    assert!(!observed.handles.is_empty());
    let leader = HANDLE(child.process.as_raw_handle());
    // SAFETY: child owns the process handle through both assertions.
    let id = unsafe { ::windows::Win32::System::Threading::GetProcessId(leader) };
    assert!(observed.handles.iter().any(|(pid, _)| *pid == id));
    assert!(!child.exited());
    drop(child);
    for (_, h) in observed.handles {
        // SAFETY: the independent snapshot still holds each process handle.
        assert_eq!(
            unsafe { WaitForSingleObject(HANDLE(h.as_raw_handle()), 0) },
            WAIT_OBJECT_0
        );
    }
    drop(pipe);
    drop(profile);
    assert!(!path.try_exists()?);
    Ok(())
}
