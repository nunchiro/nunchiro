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
