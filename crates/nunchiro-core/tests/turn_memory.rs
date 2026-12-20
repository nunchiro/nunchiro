//! A turn's output leaves no memory behind in a session's holder. One session on a real core with its own holder
//! process fills its replay ring (`pty::REPLAY_BYTES`), then takes 300 more turns of output; the holder's memory after
//! them is within `MARGIN_KIB` of what it was when the ring was full.
//! Was: the ring's buffer doubled past its bound on the first byte over it and the ring then wrote through all of it,
//! so the holder grew by 1 MiB over these turns (and the core by as much for its own copy of the ring).
//! Memory is the physical footprint (`footprint`'s figure, what the soak of scripts/measure/soak.py sums), not the
//! resident size: a busy Mac compresses idle pages, so a resident size falls while the process holds more. Only the
//! holder is judged: the core's footprint moves by megabytes between two looks with its allocator's free memory
//! (the pull request's table), so its figure is printed, not asserted.
#[path = "fixtures/home.rs"]
mod home;
use nunchiro_core::{api::*, server::call};
use std::{path::Path, process::Command, time::Duration};

const REPLAY: u64 = 1 << 20;
/// Bytes of terminal output per turn: about what a real agent's short turn draws (status line and spinner frames).
const TURN: u64 = 11_000;
const TURNS: u64 = 300;
/// Half of what the old code grew by here (528 KiB); the fixed code moved by 32 KiB.
const MARGIN_KIB: u64 = 256;
/// Prints as many bytes as each line it reads says. Echo is off, so only these bytes are output.
const SCRIPT: &str = r#"$|=1; while (my $n = <STDIN>) { print "x" x $n }"#;

fn end(home: &Path, id: &str, after: u64) -> u64 {
    match call(
        home,
        Request::Session(SessionReq::Read {
            id: id.into(),
            after,
        }),
    ) {
        Ok(Reply::Output { end, .. }) => end,
        other => panic!("read: {other:?}"),
    }
}

/// One turn: the session prints `bytes` more, and the core has read them all (`total` is its end cursor after them).
fn print(home: &Path, id: &str, bytes: u64, total: u64) {
    call(
        home,
        Request::Chat(ChatReq::SendText {
            id: id.into(),
            text: format!("{bytes}\n"),
            composer: false,
            unheard: false,
            seen: vec![],
        }),
    )
    .unwrap();
    home::wait_until("the turn's output", Duration::from_secs(30), || {
        let at = end(home, id, total - bytes);
        if at == total { Ok(()) } else { Err(at) }
    });
}

/// The session's holder process (`nunchiro hold <session id>`).
fn holder_pid(session: &str) -> u32 {
    let out = Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,args="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|l| l.trim_end().ends_with(&format!(" hold {session}")))
        .and_then(|l| l.split_whitespace().next()?.parse().ok())
        .expect("the session's holder process")
}

/// A process's physical footprint in KiB: its dirty memory, compressed or not.
fn footprint_kib(pid: u32) -> u64 {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: the buffer is a whole `rusage_info_v2`, the flavor asked for.
    let rc = unsafe {
        libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V2, info.as_mut_ptr().cast())
    };
    assert_eq!(rc, 0, "proc_pid_rusage of {pid}");
    // SAFETY: the call filled it.
    unsafe { info.assume_init() }.ri_phys_footprint / 1024
}

#[test]
fn turns_after_a_full_replay_ring_leave_no_memory_behind() {
    let home = home::short("turnmem");
    let serve = home::spawn_serve(&home, &[]);
    let Reply::Started { session, .. } = call(
        &home,
        Request::Session(SessionReq::Start {
            receipt: None,
            env: Default::default(),
            folder: None,
            session: StartSession {
                account: None,
                kind: AgentKind::Shell,
                project: home.clone(),
                worktree: false,
                label: "turns".into(),
                args: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!("stty -echo; printf R; exec /usr/bin/perl -e '{SCRIPT}'"),
                ],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
        }),
    )
    .unwrap() else {
        panic!()
    };
    let id = session.id;
    // `R` once echo is off, so no typed line is echoed into the stream.
    let mut total = home::wait_until("the session's R", Duration::from_secs(30), || {
        match call(
            &home,
            Request::Session(SessionReq::Read {
                id: id.clone(),
                after: 0,
            }),
        ) {
            Ok(Reply::Output { data, end, .. }) if data.ends_with(b"R") => Ok(end),
            other => Err(format!("{other:?}").chars().take(200).collect::<String>()),
        }
    });
    // Fill the ring to exactly its bound, doubling: it is then full and every page of it is written.
    while total < REPLAY {
        let next = if total < 8 {
            8
        } else {
            (total * 2).min(REPLAY)
        };
        print(&home, &id, next - total, next);
        total = next;
    }
    let (core, holder) = (serve.child.id(), holder_pid(&id));
    let full = (footprint_kib(core), footprint_kib(holder));
    for _ in 0..TURNS {
        total += TURN;
        print(&home, &id, TURN, total);
    }
    let after = (footprint_kib(core), footprint_kib(holder));
    println!("footprint KiB (core, holder): ring full {full:?}, after {TURNS} turns {after:?}");
    assert!(
        after.1 <= full.1 + MARGIN_KIB,
        "{TURNS} turns after its ring was full left memory behind in the holder: {} -> {} KiB (the core: {} -> {} KiB)",
        full.1,
        after.1,
        full.0,
        after.0
    );
}
