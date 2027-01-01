//! The current macOS worker limits cumulative Rust allocation requests.
//! This does not account for arbitrary native mappings. Freed space is deliberately
//! not credited, so memory retained by the allocator and module cache cannot
//! bypass the budget. The parent never arms the counter.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

const INACTIVE: usize = usize::MAX;
static REMAINING: AtomicUsize = AtomicUsize::new(INACTIVE);

/// Install in a macOS host binary that dispatches script workers.
pub struct WorkerHeap;

fn charge(bytes: usize) -> bool {
    if REMAINING.load(Relaxed) == INACTIVE {
        return true;
    }
    REMAINING
        .fetch_update(Relaxed, Relaxed, |n| n.checked_sub(bytes))
        .is_ok()
}

// SAFETY: successful requests and all deallocations use System with unchanged
// arguments and layout. Denial returns null before touching the old allocation.
// The counter does not allocate, take a lock or unwind.
unsafe impl GlobalAlloc for WorkerHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if charge(layout.size()) {
            unsafe { System.alloc(layout) }
        } else {
            std::ptr::null_mut()
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if charge(layout.size()) {
            unsafe { System.alloc_zeroed(layout) }
        } else {
            std::ptr::null_mut()
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if charge(size) {
            unsafe { System.realloc(ptr, layout, size) }
        } else {
            std::ptr::null_mut()
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

pub(super) fn activate() -> anyhow::Result<()> {
    const BUDGET: usize = 1024 * 1024 * 1024;
    REMAINING
        .compare_exchange(INACTIVE, BUDGET, Relaxed, Relaxed)
        .map_err(|_| anyhow::anyhow!("worker budget already active"))?;
    // Refuse to read guest code if an embedding binary did not install
    // WorkerHeap. Exercise the actual global allocator, not a local instance.
    let probe = std::hint::black_box(Box::new([0u8; 64]));
    anyhow::ensure!(REMAINING.load(Relaxed) < BUDGET, "worker allocator missing");
    drop(probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static ALLOCATOR: WorkerHeap = WorkerHeap;

    #[test]
    fn budget_is_process_local_and_bounds_churn() {
        const CHILD: &str = "QT_TEST_SCRIPT_HEAP_CHILD";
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
            assert!(String::from_utf8_lossy(&result.stderr).contains("budget verified"));
            assert_eq!(REMAINING.load(Relaxed), INACTIVE);
            return;
        }
        activate().unwrap();
        const MIB: usize = 1024 * 1024;
        let before = REMAINING.load(Relaxed);
        let mut bytes = std::hint::black_box(vec![0u8; MIB]);
        assert!(REMAINING.load(Relaxed) <= before - MIB);
        bytes[0] = 7;
        let before = REMAINING.load(Relaxed);
        bytes.try_reserve_exact(MIB).unwrap();
        assert!(REMAINING.load(Relaxed) <= before - 2 * MIB);
        let left = REMAINING.load(Relaxed);
        assert!(bytes.try_reserve_exact(left).is_err());
        assert_eq!(bytes[0], 7);
        drop(bytes);
        assert!(REMAINING.load(Relaxed) <= left);
        assert!(activate().is_err());
        eprintln!("budget verified");
    }
}
