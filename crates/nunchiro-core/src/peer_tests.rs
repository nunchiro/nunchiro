use super::*;

pub(crate) fn peer_for_pid(pid: i32) -> io::Result<Peer> {
    let p = read(pid)?;
    Ok(Peer {
        uid: p.uid,
        pid,
        version: p.version,
    })
}

pub(crate) fn dead_peer_for_test(pid: i32) -> Peer {
    Peer {
        uid: unsafe { libc::geteuid() },
        pid,
        version: 1,
    }
}
