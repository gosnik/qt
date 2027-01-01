//! Each guest worker joins its own job before accepting the first frame.
//! Never assign the host itself or fall back to an unconstrained worker.
use std::mem::size_of_val;
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
                JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            Threading::GetCurrentProcess,
        },
    },
    core::Owned,
};

const MEMORY: usize = 1024 * 1024 * 1024;
const TICKS_PER_SECOND: i64 = 10_000_000;

pub(super) fn contain(cpu_seconds: u64) -> anyhow::Result<Owned<HANDLE>> {
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_PROCESS_MEMORY
                | JOB_OBJECT_LIMIT_PROCESS_TIME
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            PerProcessUserTimeLimit: i64::try_from(cpu_seconds)?
                .checked_mul(TICKS_PER_SECOND)
                .ok_or_else(|| anyhow::anyhow!("invalid worker CPU limit"))?,
            ActiveProcessLimit: 1,
            ..Default::default()
        },
        ProcessMemoryLimit: MEMORY,
        ..Default::default()
    };
    // SAFETY: CreateJobObjectW returns a fresh, non-inheritable handle.
    // Owned closes it on every return path. The limit buffer is a live
    // Win32 struct of the declared class and size. The borrowed current
    // process pseudo-handle must not be closed.
    unsafe {
        let job = Owned::new(CreateJobObjectW(None, None)?);
        SetInformationJobObject(
            *job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(*job, GetCurrentProcess())?;
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::JobObjects::{IsProcessInJob, QueryInformationJobObject};

    #[test]
    fn worker_job_is_applied_in_child() {
        // Job membership is permanent. Only join from a disposable test process.
        const CHILD: &str = "QT_TEST_WINDOWS_JOB_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            assert!(String::from_utf8_lossy(&result.stderr).contains("job verified"));
            return;
        }
        let job = contain(8).unwrap();
        let mut active = windows::core::BOOL::default();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: the job lives through both calls, and the writable output
        // pointers refer to values of the exact declared Win32 types.
        unsafe {
            IsProcessInJob(GetCurrentProcess(), Some(*job), &mut active).unwrap();
            QueryInformationJobObject(
                Some(*job),
                JobObjectExtendedLimitInformation,
                std::ptr::from_mut(&mut limits).cast(),
                size_of_val(&limits) as u32,
                None,
            )
            .unwrap();
        }
        assert!(active.as_bool());
        assert_eq!(limits.ProcessMemoryLimit, MEMORY);
        assert_eq!(limits.BasicLimitInformation.ActiveProcessLimit, 1);
        assert_eq!(
            limits.BasicLimitInformation.PerProcessUserTimeLimit,
            8 * TICKS_PER_SECOND
        );
        eprintln!("job verified");
    }
}
