use std::cell::Cell;

thread_local! {
    // `Some(verified_sig)` override for in-thread `UnixStream::pair()` tests.
    static THREAD_FORCE: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(crate) struct ThreadHandsPeerGuard(Option<bool>);

impl Drop for ThreadHandsPeerGuard {
    fn drop(&mut self) {
        THREAD_FORCE.with(|cell| cell.set(self.0));
    }
}

/// Forces `is_hands_helper_peer` to return `true` on the current thread; if `verified_sig`
/// is `true`, `verify_stream_peer_signature` also succeeds on the current thread.
pub(crate) fn force_hands_peer_for_thread(verified_sig: bool) -> ThreadHandsPeerGuard {
    let prev = THREAD_FORCE.with(|cell| cell.replace(Some(verified_sig)));
    ThreadHandsPeerGuard(prev)
}

pub(crate) fn forced_hands_peer() -> bool {
    THREAD_FORCE.with(|cell| cell.get().is_some())
}

pub(crate) fn forced_verified_sig() -> bool {
    THREAD_FORCE.with(|cell| cell.get() == Some(true))
}
