//! CPU-bound call bridge: routes expensive operations from the async Tokio
//! executor to a rayon thread pool, so async executor threads never block on
//! index lookups, diffusion, packing, or filesystem scans.

use rayon::ThreadPool;
use rmcp::model::ErrorData as McpError;
use std::sync::Arc;

/// Moves CPU-bound work from a Tokio runtime onto a dedicated rayon pool.
///
/// The pool owns its worker threads; each request is handed over through a
/// `tokio::sync::oneshot` channel, so awaiting the result yields the Tokio
/// executor back to protocol I/O while the closure runs on rayon.
pub struct CpuBridge {
    pool: Arc<ThreadPool>,
}

impl CpuBridge {
    /// Build a bridge with the default rayon pool size (logical CPUs).
    pub fn new() -> Result<Self, String> {
        let pool = rayon::ThreadPoolBuilder::new()
            .thread_name(|id| format!("ripseek-mcp-cpu-{id}"))
            .build()
            .map_err(|err| format!("failed to build CPU thread pool: {err}"))?;
        Ok(Self {
            pool: Arc::new(pool),
        })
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
        rx.await
            .map_err(|_| McpError::internal_error("CPU worker dropped the result", None))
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
}
