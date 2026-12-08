mod baseline;
pub mod mutex;
pub mod rwlock;
pub mod scenarios;
pub mod spin;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, Thread};

struct Waiter {
    thread: Thread,
    ready: AtomicBool,
}

impl Waiter {
    fn new() -> Self {
        Self {
            thread: thread::current(),
            ready: AtomicBool::new(false),
        }
    }

    fn wait(&self, mut before_park: impl FnMut()) {
        while !self.ready.load(Ordering::Acquire) {
            before_park();
            thread::park();
        }
        self.ready.store(false, Ordering::Relaxed);
    }

    fn wake(&self) {
        self.ready.store(true, Ordering::Release);
        self.thread.unpark();
    }
}
