use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::watch;

/// Where the latest warm-up of the workers stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Still waiting for a worker; ask again.
    Starting,
    Ready,
    Failed,
}

/// Runs the workers' warm-up in the background, so a request can come back before a cold worker is up.
/// API Gateway ends a request after 30 s, and a worker scaling up from zero takes longer (ADR 0004), so
/// `/api/warm-up` answers "starting" and the game asks again. Requests from several players share one run.
#[derive(Default)]
pub struct WarmUp {
    latest: Mutex<Option<watch::Receiver<Status>>>,
}

impl WarmUp {
    /// Waits up to `wait` for the running warm-up, starting one with `start` when none is running.
    /// A finished run isn't reused: idle workers stop, so every new check sends a new warm-up.
    pub async fn check<F, Fut>(&self, wait: Duration, start: F) -> Status
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let mut status = {
            let mut latest = self.latest.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            match latest.as_ref().filter(|rx| *rx.borrow() == Status::Starting) {
                Some(running) => running.clone(),
                None => {
                    let (tx, rx) = watch::channel(Status::Starting);
                    let run = start();
                    tokio::spawn(async move {
                        let result = match run.await {
                            Ok(()) => Status::Ready,
                            Err(e) => {
                                eprintln!("warm-up failed: {e:#}");
                                Status::Failed
                            }
                        };
                        tx.send(result).ok();
                    });
                    latest.insert(rx).clone()
                }
            }
        };
        let finished = tokio::time::timeout(wait, status.wait_for(|s| *s != Status::Starting)).await;
        match finished {
            Ok(Ok(done)) => *done,
            // the run's task ended without a result (it panicked)
            Ok(Err(_)) => Status::Failed,
            Err(_) => Status::Starting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use anyhow::bail;
    use tokio::sync::Notify;

    const SHORT: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn check_reports_a_quick_warm_up_as_ready() {
        let warm_up = WarmUp::default();
        assert_eq!(warm_up.check(LONG, || async { Ok(()) }).await, Status::Ready);
    }

    #[tokio::test]
    async fn check_reports_a_failed_warm_up() {
        let warm_up = WarmUp::default();
        assert_eq!(warm_up.check(LONG, || async { bail!("no queue") }).await, Status::Failed);
    }

    #[tokio::test]
    async fn slow_warm_up_is_starting_and_later_checks_join_it() {
        let warm_up = WarmUp::default();
        let release = Arc::new(Notify::new());
        let starts = Arc::new(AtomicUsize::new(0));
        let start = || {
            starts.fetch_add(1, Ordering::SeqCst);
            let release = release.clone();
            async move {
                release.notified().await;
                Ok(())
            }
        };
        assert_eq!(warm_up.check(SHORT, start).await, Status::Starting);
        assert_eq!(warm_up.check(SHORT, start).await, Status::Starting);
        release.notify_one();
        assert_eq!(warm_up.check(LONG, start).await, Status::Ready);
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn check_after_a_finished_run_starts_a_new_one() {
        let warm_up = WarmUp::default();
        assert_eq!(warm_up.check(LONG, || async { bail!("cold") }).await, Status::Failed);
        assert_eq!(warm_up.check(LONG, || async { Ok(()) }).await, Status::Ready);
    }
}
