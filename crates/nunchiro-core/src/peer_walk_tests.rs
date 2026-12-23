//! The process walks against the real processes of this Mac, as `ps` lists them. Any listed process can end at any moment.
use super::{PROC_PIDUNIQIDENTIFIERINFO, Peer, Unique, containing, pidinfo, read, under_holder};
use std::io;

/// (pid, uid, ppid)
type Row = (i32, u32, i32);

/// Every living process, from `ps` (an outside view for the tests below). One that has ended or is ending (`Z`, `E`) is
/// still listed by `ps`, but cannot be read any more.
fn table() -> Vec<Row> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,uid=,ppid=,stat="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let mut n = || w.next()?.parse::<i32>().ok();
            let row = (n()?, n()? as u32, n()?);
            (!w.next()?.contains(['Z', 'E'])).then_some(row)
        })
        .collect()
}

/// `pid` and the processes above it, nearest first, launchd left out.
fn line(rows: &[Row], pid: i32) -> Vec<Row> {
    let mut at = pid;
    std::iter::from_fn(|| {
        let row = rows.iter().find(|r| r.0 == at && at > 1)?;
        at = row.2;
        Some(*row)
    })
    .collect()
}

/// What `walk` says of the first process of `line`; `None` when that process ended, runs another program or has other
/// processes above it by now. That is asked after the walk: an end is final, so a refused walk of a living one stays,
/// and a walk that passed because the root process above had gone proves nothing.
fn walked(line: &[Row], walk: impl Fn(&Peer) -> io::Result<()>) -> Option<io::Result<()>> {
    let (pid, uid, _) = line[0];
    let version = || pidinfo::<Unique>(pid, PROC_PIDUNIQIDENTIFIERINFO).map(|u| u.version);
    let before = version();
    let said = match &before {
        Ok(version) => walk(&Peer {
            uid,
            pid,
            version: *version,
        }),
        Err(e) => Err(io::Error::other(e.to_string())),
    };
    let same = self::line(&table(), pid) == line && version().ok() == before.ok();
    same.then_some(said)
}

// V2-1b r6 (security delta MUST): a root-owned process (`logind`, `sshd-session [priv]`) is read with its uid and
// parent, so the walks can pass it.
#[test]
fn read_of_a_root_process_gives_its_uid_and_parent() {
    let roots: Vec<_> = table()
        .into_iter()
        .filter(|(pid, uid, _)| *uid == 0 && *pid > 1)
        .collect();
    if roots.is_empty() {
        eprintln!("skipped: no root process other than launchd on this host");
        return;
    }
    // A root process listed by `ps` may end before it is read (short-lived helpers under load): that one is
    // skipped, but at least one listed root process must read with its uid and parent.
    let read_one = roots
        .iter()
        .find_map(|&(pid, _, ppid)| read(pid).ok().map(|p| (p, ppid)));
    let (p, ppid) = read_one.expect("a root process is readable");
    assert_eq!((p.uid, p.ppid), (0, ppid));
}

// V2-1b r6: from a real process of this user whose ancestors include a root process (a shell under ssh's
// `sshd-session [priv]`, a terminal's under `login`), both walks finish instead of failing.
#[test]
fn the_walks_pass_a_real_root_ancestor() {
    let me = unsafe { libc::geteuid() };
    let rows = table();
    let both = |peer: &Peer| containing(peer, &[]).and(under_holder(peer)).map(drop);
    let done = rows
        .iter()
        .filter(|(_, uid, _)| *uid == me)
        .map(|(pid, ..)| line(&rows, *pid))
        // Up to launchd: with a gap in it (a process that is ending), the walk meets one that is not listed.
        .filter(|line| line.last().is_some_and(|top| top.2 <= 1))
        .filter(|line| line[1..].iter().any(|(_, uid, _)| *uid == 0))
        .find_map(|line| walked(&line, both).map(|said| (line, said)));
    match done {
        Some((line, said)) => assert!(said.is_ok(), "{line:?}: {said:?}"),
        None => eprintln!(
            "skipped: no living process of this user runs under a root process other than launchd on this host"
        ),
    }
}

#[test]
fn a_walk_is_skipped_for_an_ended_process_and_judged_for_a_living_one() {
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let listed = line(&table(), child.id() as i32);
    let read_it = |peer: &Peer| read(peer.pid).map(drop);
    let refuse = |_: &Peer| Err(io::Error::other("refused"));
    let living = (walked(&listed, read_it), walked(&listed, refuse));
    // It ends during its walk, then it is not there at all.
    let end = std::cell::RefCell::new(&mut child);
    let during = walked(&listed, |peer| {
        end.borrow_mut().kill()?;
        end.borrow_mut().wait()?;
        read(peer.pid).map(drop)
    });
    let after = walked(&listed, read_it);
    assert!(matches!(living, (Some(Ok(())), Some(Err(_)))), "{living:?}");
    assert!(during.is_none() && after.is_none(), "{during:?} {after:?}");
}
