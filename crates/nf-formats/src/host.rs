//! Threads on a target that may not have them.
//!
//! `std::thread::sleep` and `std::thread::spawn` panic on `wasm32-unknown-unknown`.
//! The browser level view does not call these. The calls that remain in the native
//! viewer go through here so a wasm build of the same function does not trap.

/// Sleep on a native thread. On wasm this returns at once: the page has no
/// thread to block, and blocking the worker would freeze the canvas.
pub fn sleep(duration: std::time::Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(duration);
    #[cfg(target_arch = "wasm32")]
    let _ = duration;
}

/// Run `f` on a new thread. On wasm the closure is dropped and not run: this
/// binary is not built with thread support, and a detached job cannot start.
pub fn spawn<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(f);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = f;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_zero_returns() {
        sleep(std::time::Duration::ZERO);
        // Sister: a negative duration is not a duration we can build, so the
        // zero sleep is the call that must return.
        assert_eq!(std::time::Duration::ZERO.as_nanos(), 0);
    }

    #[test]
    fn spawn_runs_on_a_native_thread() {
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(move || {
            let _ = tx.send(7u8);
        });
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(rx.recv().unwrap(), 7);
        #[cfg(target_arch = "wasm32")]
        assert!(rx.try_recv().is_err());
    }
}
