//! Something to do later on the main thread, also while a menu is open.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};
use std::cell::Cell;

fn start(ms: f64, task: impl FnOnce() + 'static) -> Retained<NSTimer> {
    let task = Cell::new(Some(task));
    let block = RcBlock::new(move |_| {
        if let Some(task) = task.take() {
            task();
        }
    });
    // SAFETY: made and run on the main thread; the run loop keeps the timer until it has fired
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(ms.max(0.0) / 1000.0, false, &block);
        NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        timer
    }
}

/// Once, unless it is dropped before.
pub struct Timer(Retained<NSTimer>);

impl Timer {
    pub fn after(ms: f64, task: fn()) -> Self {
        Self(start(ms, task))
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

/// As soon as macOS is through with what it does now.
pub fn later(task: impl FnOnce() + 'static) {
    start(0.0, task);
}
