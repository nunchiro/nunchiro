use std::cell::Cell;
use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;

thread_local! {
    // `Some(verified_sig)` override for in-thread `UnixStream::pair()` tests.
    static THREAD_FORCE: Cell<Option<bool>> = const { Cell::new(None) };
}

static SOCKET_FORCE: Mutex<BTreeMap<PathBuf, bool>> = Mutex::new(BTreeMap::new());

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

pub(crate) struct SocketHandsPeerGuard(PathBuf);

impl Drop for SocketHandsPeerGuard {
    fn drop(&mut self) {
        SOCKET_FORCE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

/// Forces `is_hands_helper_peer` to return `true` for connections accepted on `socket_path`.
#[allow(dead_code)]
pub(crate) fn force_hands_peer_for_socket(
    socket_path: PathBuf,
    verified_sig: bool,
) -> SocketHandsPeerGuard {
    let canonical = socket_path.canonicalize().unwrap_or(socket_path);
    SOCKET_FORCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(canonical.clone(), verified_sig);
    SocketHandsPeerGuard(canonical)
}

fn socket_override(stream: &UnixStream) -> Option<bool> {
    let path = stream.local_addr().ok()?.as_pathname()?.to_path_buf();
    let canonical = path.canonicalize().unwrap_or(path);
    SOCKET_FORCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&canonical)
        .copied()
}

pub(crate) fn forced_hands_peer(stream: &UnixStream) -> bool {
    THREAD_FORCE.with(|cell| cell.get().is_some()) || socket_override(stream).is_some()
}

pub(crate) fn forced_verified_sig(stream: &UnixStream) -> bool {
    THREAD_FORCE.with(|cell| cell.get() == Some(true)) || socket_override(stream) == Some(true)
}
