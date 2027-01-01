//! One runtime's direct children share capacity across parent conversations.
//! Existing call, coordinator and process ceilings still apply independently.
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{Notify, Semaphore, SemaphorePermit};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capacity {
    /// None leaves the existing limits unchanged. Zero holds new launches.
    pub limit: Option<usize>,
    pub used: usize,
    pub waiting: usize,
}

impl Capacity {
    fn available(self) -> bool {
        self.limit.is_none_or(|limit| self.used < limit)
    }
}

#[derive(Default)]
struct Inner {
    state: Mutex<Capacity>,
    changed: Notify,
}

#[derive(Clone, Default)]
pub struct LaunchBudget(Arc<Inner>);

impl LaunchBudget {
    fn lock(&self) -> MutexGuard<'_, Capacity> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self) -> Capacity {
        *self.lock()
    }

    pub fn set_limit(&self, limit: Option<usize>) {
        self.lock().limit = limit;
        self.0.changed.notify_waiters();
    }

    pub(crate) async fn acquire(
        &self,
        cancel: &CancellationToken,
        host: Option<&'static Semaphore>,
    ) -> Option<Slot> {
        self.lock().waiting += 1;
        let mut slot = Slot {
            budget: self.clone(),
            admitted: false,
            host: None,
        };
        loop {
            // Register before checking capacity to cover a concurrent resize
            // or completion. A dropped future also removes its waiting count.
            let changed = self.0.changed.notified();
            if !self.snapshot().available() {
                tokio::select! {
                    _ = cancel.cancelled() => return None,
                    _ = changed => continue,
                }
            }
            let permit = if let Some(host) = host {
                tokio::select! {
                    _ = cancel.cancelled() => return None,
                    permit = host.acquire() => Some(permit.ok()?),
                }
            } else {
                None
            };
            let mut state = self.lock();
            if cancel.is_cancelled() {
                return None;
            }
            // Capacity may have changed while waiting on a host permit.
            // Never retain that permit while waiting on this project.
            if state.available() {
                state.waiting -= 1;
                state.used += 1;
                slot.admitted = true;
                slot.host = permit;
                return Some(slot);
            }
        }
    }
}

pub(crate) struct Slot {
    budget: LaunchBudget,
    admitted: bool,
    host: Option<SemaphorePermit<'static>>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if self.admitted {
            self.budget.lock().used -= 1;
            self.budget.0.changed.notify_waiters();
        } else {
            self.budget.lock().waiting -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::poll;

    #[tokio::test]
    async fn hold_while_waiting_for_host_returns_the_permit_to_other_projects() {
        static HOST: Semaphore = Semaphore::const_new(1);
        let occupied = HOST.acquire().await.unwrap();
        let home = LaunchBudget::default();
        let other = LaunchBudget::default();
        let cancel = CancellationToken::new();
        let waiting = home.acquire(&cancel, Some(&HOST));
        tokio::pin!(waiting);
        assert!(poll!(&mut waiting).is_pending());
        home.set_limit(Some(0));
        drop(occupied);
        // The host handed off a permit, but the project changed its mind.
        assert!(poll!(&mut waiting).is_pending());
        assert_eq!(HOST.available_permits(), 1);
        let second = other.acquire(&cancel, Some(&HOST)).await.unwrap();
        assert_eq!(other.snapshot().used, 1);
        assert_eq!(home.snapshot().used, 0);
        cancel.cancel();
        assert!(waiting.await.is_none());
        assert_eq!(home.snapshot().waiting, 0);
        drop(second);
        assert_eq!(HOST.available_permits(), 1);
    }
}
