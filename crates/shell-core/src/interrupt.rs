//! Process-wide interrupt flag for Ctrl-C.

use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

pub fn request() {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

pub fn is_set() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// Consume a pending interrupt.
pub fn take() -> bool {
    INTERRUPTED.swap(false, Ordering::SeqCst)
}
