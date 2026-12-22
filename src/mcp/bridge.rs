//! CPU-bound call bridge: routes expensive operations from the async Tokio
//! executor to a rayon thread pool, so async executor threads never block on
//! index lookups, diffusion, packing, or filesystem scans.

use crate::tools::report::REPORT_ERROR_HINT;
use rayon::ThreadPool;
use rmcp::model::ErrorData as McpError;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Moves CPU-bound work from a Tokio runtime onto a dedicated rayon pool.
///
/// The pool owns its worker threads; each request is handed over through a
/// `tokio::sync::oneshot` channel, so awaiting the result yields the Tokio
/// executor back to protocol I/O while the closure runs on rayon.
pub struct CpuBridge {
    pool: Arc<ThreadPool>,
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
        let pool = rayon::ThreadPoolBuilder::new()
            .thread_name(|id| format!("ripseek-mcp-cpu-{id}"))
            .build()
            .map_err(|err| format!("failed to build CPU thread pool: {err}"))?;
        let bridge = Self {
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
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pool.spawn(move || {
            // A dropped receiver means the request was cancelled; the work
            // result is simply discarded.
            let _ = tx.send(work());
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
