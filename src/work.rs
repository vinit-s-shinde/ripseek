//! Request-local execution policy for synchronous engines shared by CLI and MCP.
//! A bridge job owns one worker. Nested directory walks reuse it, while CLI
//! calls (outside this scope) retain their normal parallel traversal.
use std::cell::RefCell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

thread_local! {
    static STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

pub(crate) fn on_worker<T>(stop: Arc<AtomicBool>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<AtomicBool>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            STOP.set(self.0.take());
        }
    }
    let _restore = Restore(STOP.replace(Some(stop)));
    work()
}

pub(crate) fn stop_flag() -> Option<Arc<AtomicBool>> {
    STOP.with_borrow(Clone::clone)
}

pub(crate) fn cancelled() -> bool {
    STOP.with_borrow(|flag| {
        flag.as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    })
}

pub(crate) fn checkpoint() -> Result<(), String> {
    if cancelled() {
        Err("request cancelled".into())
    } else {
        Ok(())
    }
}

/// These collectors filter directories with WalkBuilder::filter_entry.
pub(crate) fn visit<'s>(
    builder: ignore::WalkBuilder,
    collector: &mut impl ignore::ParallelVisitorBuilder<'s>,
) {
    if stop_flag().is_none() {
        builder.build_parallel().visit(collector);
        return;
    }
    let mut visitor = collector.build();
    for entry in builder.build() {
        if cancelled() || matches!(visitor.visit(entry), ignore::WalkState::Quit) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ignore::{DirEntry, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};

    #[test]
    fn nested_walk_uses_the_current_worker_and_observes_cancellation() {
        struct Collector;
        struct Visitor(std::thread::ThreadId);
        impl<'s> ParallelVisitorBuilder<'s> for Collector {
            fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
                Box::new(Visitor(std::thread::current().id()))
            }
        }
        impl ParallelVisitor for Visitor {
            fn visit(&mut self, entry: Result<DirEntry, ignore::Error>) -> WalkState {
                assert_eq!(self.0, std::thread::current().id());
                assert_eq!(entry.unwrap().depth(), 0);
                stop_flag().unwrap().store(true, Ordering::Relaxed);
                WalkState::Continue
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        on_worker(stop.clone(), || {
            let mut walk = WalkBuilder::new(env!("CARGO_MANIFEST_DIR"));
            walk.threads(8);
            visit(walk, &mut Collector);
        });
        assert!(stop.load(Ordering::Relaxed));
        assert!(stop_flag().is_none());
    }
}
