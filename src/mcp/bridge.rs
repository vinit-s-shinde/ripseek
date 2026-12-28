//! CPU-bound call bridge: routes expensive operations from the async Tokio
//! executor to a rayon thread pool, so async executor threads never block on
//! index lookups, diffusion, packing, or filesystem scans.

use crate::tools::report::REPORT_ERROR_HINT;
use rayon::ThreadPool;
use rmcp::model::ErrorData as McpError;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Moves CPU-bound work from a Tokio runtime onto a dedicated rayon pool.
///
/// The pool owns its worker threads; each request is handed over through a
/// `tokio::sync::oneshot` channel, so awaiting the result yields the Tokio
/// executor back to protocol I/O while the closure runs on rayon.
pub struct CpuBridge {
    pool: Arc<ThreadPool>,
    slots: Arc<Semaphore>,
    analysis: Arc<Semaphore>,
    prewarm_started: Arc<AtomicBool>,
    prewarm_done: Arc<AtomicBool>,
}

impl CpuBridge {
    /// Build a bridge with the default rayon pool size (logical CPUs).
    ///
    /// Worker warm-up starts immediately on a background OS thread so the
    /// first tool call does not pay thread-creation latency. The first call
    /// still works while warm-up is in flight.
    pub fn new() -> Result<Self, String> {
        Self::with_threads(0)
    }

    fn with_threads(threads: usize) -> Result<Self, String> {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|id| format!("ripseek-mcp-cpu-{id}"))
            .build()
            .map_err(|err| format!("failed to build CPU thread pool: {err}"))?;
        let bridge = Self {
            slots: Arc::new(Semaphore::new(pool.current_num_threads())),
            // Leave room for lightweight requests whenever the pool permits.
            analysis: Arc::new(Semaphore::new((pool.current_num_threads() - 1).max(1))),
            pool: Arc::new(pool),
            prewarm_started: Arc::new(AtomicBool::new(false)),
            prewarm_done: Arc::new(AtomicBool::new(false)),
        };
        bridge.prewarm_async();
        Ok(bridge)
    }

    /// Start touching every worker thread in the background (idempotent).
    pub fn prewarm_async(&self) {
        if self.prewarm_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let pool = Arc::clone(&self.pool);
        let done = Arc::clone(&self.prewarm_done);
        let remaining = Arc::new(AtomicUsize::new(pool.current_num_threads()));
        pool.spawn_broadcast(move |_| {
            if remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                done.store(true, Ordering::Release);
            }
        });
    }

    /// True once the background pre-warm pass has completed.
    pub fn is_prewarmed(&self) -> bool {
        self.prewarm_done.load(Ordering::Acquire)
    }

    #[cfg(test)]
    fn prewarm_blocking(&self) {
        self.pool.broadcast(|_| {});
        self.prewarm_done.store(true, Ordering::Release);
    }

    /// Run `work` on the rayon pool and await its result.
    pub async fn run<F, T>(&self, work: F) -> Result<T, McpError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        self.schedule(false, work).await
    }

    pub(super) async fn run_light<F, T>(&self, work: F) -> Result<T, McpError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        self.schedule(true, work).await
    }

    async fn schedule<F, T>(&self, light: bool, work: F) -> Result<T, McpError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        // Wait on Tokio, never in a Rayon job. Move permits into the job so
        // cancellation cannot admit new work before the old job actually exits.
        let analysis = if light {
            None
        } else {
            Some(
                self.analysis
                    .clone()
                    .acquire_owned()
                    .await
                    .expect("open semaphore"),
            )
        };
        let slot = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .expect("open semaphore");
        let (tx, rx) = tokio::sync::oneshot::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let _cancel = CancelOnDrop(stop.clone());
        self.pool.spawn(move || {
            let _permits = (slot, analysis);
            if !tx.is_closed() {
                let _ = tx.send(crate::work::on_worker(stop, work));
            }
        });
        rx.await.map_err(|_| {
            McpError::internal_error(
                format!("CPU worker dropped the result. {REPORT_ERROR_HINT}"),
                None,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn saturated_analysis_leaves_a_slot_and_cancelled_jobs_release_capacity() {
        let bridge = Arc::new(CpuBridge::with_threads(2).unwrap());
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finished, stopped) = tokio::sync::oneshot::channel();
        let worker = bridge.clone();
        let running = tokio::spawn(async move {
            worker
                .run(move || {
                    let _ = started.send(());
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !crate::work::cancelled() && Instant::now() < deadline {
                        std::thread::yield_now();
                    }
                    let _ = finished.send(crate::work::cancelled());
                })
                .await
        });
        ready.await.unwrap();
        let queued = bridge.run(|| 123);
        tokio::pin!(queued);
        // Keep a second analysis waiting while a lightweight job completes.
        tokio::select! {
            biased;
            _ = &mut queued => panic!("analysis exceeded its budget"),
            light = bridge.run_light(|| 42) => assert_eq!(light.unwrap(), 42),
            _ = tokio::time::sleep(Duration::from_secs(2)) => panic!("light request starved"),
        }
        running.abort();
        assert!(tokio::time::timeout(Duration::from_secs(2), stopped)
            .await
            .unwrap()
            .unwrap());
        assert_eq!(queued.await.unwrap(), 123);
    }

    #[tokio::test]
    async fn cancelled_waiter_never_starts() {
        let bridge = CpuBridge::with_threads(1).unwrap();
        let permit = bridge.analysis.acquire().await.unwrap();
        let ran = Arc::new(AtomicBool::new(false));
        let flag = ran.clone();
        let queued = bridge.run(move || flag.store(true, Ordering::Relaxed));
        assert!(tokio::time::timeout(Duration::from_millis(20), queued)
            .await
            .is_err());
        drop(permit);
        bridge.run(|| ()).await.unwrap();
        assert!(!ran.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn bridge_returns_work_result() {
        let bridge = CpuBridge::new().expect("bridge");
        let value = bridge.run(|| 21usize * 2).await.expect("bridge result");
        assert_eq!(value, 42);
    }

    #[tokio::test]
    async fn bridge_keeps_async_timers_responsive_during_cpu_work() {
        let bridge = Arc::new(CpuBridge::new().expect("bridge"));
        let worker = {
            let bridge = Arc::clone(&bridge);
            tokio::spawn(async move {
                bridge
                    .run(|| {
                        std::thread::sleep(Duration::from_millis(300));
                        "done"
                    })
                    .await
                    .expect("bridge result")
            })
        };

        // Let the spawned task hand its closure to the rayon pool and await
        // the oneshot receiver.
        tokio::task::yield_now().await;
        let started = Instant::now();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "tokio timer stalled for {elapsed:?} while rayon work slept"
        );
        assert_eq!(worker.await.expect("join"), "done");
    }

    #[test]
    fn prewarm_marks_bridge_ready_and_is_idempotent() {
        let bridge = CpuBridge::new().expect("bridge");
        // Calling prewarm again must not spawn duplicate pre-warm passes.
        bridge.prewarm_async();
        bridge.prewarm_async();
        bridge.prewarm_blocking();
        assert!(bridge.is_prewarmed());
        let value = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(bridge.run(|| 7usize))
            .expect("bridge result");
        assert_eq!(value, 7);
    }

    #[test]
    fn background_prewarm_completes_without_blocking_or_manual_touch() {
        let bridge = CpuBridge::new().expect("bridge");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !bridge.is_prewarmed() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(bridge.is_prewarmed(), "background pre-warm did not finish");
    }
}
