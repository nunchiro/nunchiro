use super::*;

thread_local! {
    pub(crate) static PS_CAP_OVERRIDE: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

#[test]
fn live_groups_fails_closed_on_saturated_ps_output() {
    // Emit > OUTPUT_CAP (65,536 bytes) of valid `pgid stat` lines with a sentinel group at the end.
    // Under a 65,536-byte cap, the output saturates and omits the trailing group; `live_groups_from`
    // MUST return `None` (unknown) rather than treating omitted groups as dead/exited.
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let tmp = std::env::temp_dir().join(format!(
        "nunchiro-ps-cap-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut payload = String::with_capacity(140_000);
    for i in 1..15_000 {
        use std::fmt::Write;
        let _ = writeln!(payload, "{i} S");
    }
    payload.push_str("777777 S\n");
    std::fs::write(&tmp, &payload).unwrap();
    let _cleanup = Cleanup(tmp.clone());

    let make_cmd = || {
        let mut cmd = crate::process::command("/bin/cat");
        cmd.arg(&tmp);
        cmd
    };
    let saturated = live_groups_from(make_cmd(), crate::process::OUTPUT_CAP);
    assert!(
        saturated.is_none(),
        "saturated ps output must return None (unknown), got Some(len={}, contains_777777={})",
        saturated.as_ref().map_or(0, |s| s.len()),
        saturated.as_ref().is_some_and(|s| s.contains(&777777)),
    );

    // Under the full 4 MiB cap, the same output is complete and includes the trailing group.
    let complete = live_groups_from(make_cmd(), PS_LIVE_GROUPS_CAP)
        .expect("complete ps output under PS_LIVE_GROUPS_CAP must parse");
    assert!(
        complete.contains(&777777),
        "complete ps output must retain trailing live group"
    );

    // Real `/bin/ps` with an artificially small cap also saturates and fails closed (`None`).
    PS_CAP_OVERRIDE.set(Some(32));
    let real_saturated = live_groups();
    let real_group_live = group_live(unsafe { libc::getpgrp() });
    PS_CAP_OVERRIDE.set(None);
    assert_eq!(
        real_saturated, None,
        "live_groups() must return None when /bin/ps saturates the stdout cap"
    );
    assert_eq!(
        real_group_live, None,
        "group_live() must return None (unknown) when /bin/ps saturates the stdout cap"
    );
}

/// The PTY's writer, holding its caller at one point of a long send until the agent has read its first bytes, so a
/// test sets the order of the two instead of a loaded host. With `go`: at the first full queue, making the file that
/// the agent waits for; else right after the write that filled the queue, before the caller can see it full.
struct UntilRead {
    writer: Box<dyn Write + Send>,
    out: Arc<Mutex<Vec<u8>>>,
    go: Option<std::path::PathBuf>,
    held: bool,
}
impl Write for UntilRead {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let result = self.writer.write(data);
        let here = match &result {
            Ok(n) => self.go.is_none() && *n < data.len(),
            Err(e) => self.go.is_some() && e.kind() == std::io::ErrorKind::WouldBlock,
        };
        if here && !self.held {
            self.held = true;
            if let Some(go) = &self.go {
                std::fs::write(go, "").unwrap();
            }
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while self.out.lock().unwrap().len() <= b"\x1b[8;50;160tREADY".len() {
                assert!(std::time::Instant::now() < until, "the agent never read");
                thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        result
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}
// A long typed (not pasted) send to an agent that reads slowly, as a seat's first brief on a loaded host: the
// agent kept reading, so past the bound the rest goes to the background writer instead of failing half-written,
// and a later write follows it, in order. An agent that reads nothing still fails (`stalled_terminal_input_…`).
// It read before or after the send saw the queue full: an agent waiting for input reads before, and that send
// stopped at 1278 of 8021 bytes (1022 queued and the 256 read). Its pause after the first read outlasts the bound.
#[test]
fn a_long_typed_send_to_a_slow_reader_arrives_whole_with_later_input_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("go");
    let wait = format!("until [ -e '{}' ]; do sleep 0.01; done; ", file.display());
    for (first, go) in [(wait.as_str(), Some(file.clone())), ("", None)] {
        let after_full = go.is_some();
        let read = "dd bs=256 count=1 2>/dev/null || exit";
        let (mut pty, out) = tests::raw(&format!(
            "{first}{read}; sleep 0.3; while :; do {read}; sleep 0.02; done"
        ));
        {
            let mut input = pty.writer.lock().unwrap();
            let writer = std::mem::replace(&mut input.writer, Box::new(std::io::sink()));
            input.writer = Box::new(UntilRead {
                writer,
                out: out.clone(),
                go,
                held: false,
            });
        }
        let text: Vec<u8> = (0..8020)
            .map(|i| b'a' + (i % 26) as u8)
            .chain(*b"\r")
            .collect();
        let sent = pty.write(&text);
        assert_eq!(sent, Ok(()), "read after the queue was full: {after_full}");
        pty.write(b"AFTER\r").unwrap();
        let want = [&b"\x1b[8;50;160tREADY"[..], &text, b"AFTER\r"].concat();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while out.lock().unwrap().len() < want.len() {
            assert!(std::time::Instant::now() < until, "the send never arrived");
            thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(*out.lock().unwrap() == want, "bytes lost or out of order");
        pty.stop().unwrap();
    }
}
