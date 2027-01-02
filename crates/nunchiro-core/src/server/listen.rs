//! The accept loop and its setup: signals, the socket's lock and listener, the tick, and the stop.
use super::*;

static SIGNALLED: AtomicBool = AtomicBool::new(false);
extern "C" fn signalled(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::SeqCst); // an atomic store is async-signal-safe
}
/// Routes SIGTERM, SIGINT and SIGHUP to `SIGNALLED`, which the accept loop polls. A signal the core was started
/// ignoring (`nohup`) stays ignored.
fn on_signals() {
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(sig, std::ptr::null(), &mut old) != 0
                || old.sa_sigaction == libc::SIG_IGN
            {
                continue;
            }
            let mut new: libc::sigaction = std::mem::zeroed();
            new.sa_sigaction = signalled as extern "C" fn(libc::c_int) as libc::sighandler_t;
            new.sa_flags = libc::SA_RESTART | libc::SA_RESETHAND; // a second signal kills at once; the sweep covers it
            libc::sigemptyset(&mut new.sa_mask);
            libc::sigaction(sig, &new, std::ptr::null_mut());
        }
    }
}
/// `EWOULDBLOCK` means another core holds the lock; any other errno (`flock` unsupported here) is named.
pub(super) fn flock_failure(error: std::io::Error) -> String {
    match error.raw_os_error() {
        Some(libc::EWOULDBLOCK) => "core already running".into(),
        _ => format!("cannot lock core.lock: {error}"),
    }
}

pub fn serve(home: &Path) -> Result<(), String> {
    serve_with(home, false)
}

/// Ticket 841: `serve` for a test that runs the core in its own process. It records what it would hand to macOS
/// `open` in `<home>/opened.argv`, under the same checks as `NUNCHIRO_TEST_OPENER=record`: a release build or a
/// `.nunchiro*` home opens for real. The first core in a process decides, so every in-process test core uses this.
pub fn serve_recording(home: &Path) -> Result<(), String> {
    serve_with(home, true)
}

/// A link or a question to another Mac still has its ssh.
fn remote_busy(sessions: &Registry) -> Result<bool, String> {
    let s = sessions
        .lock()
        .map_err(|_| "session registry unavailable")?;
    Ok(!s.remote.refreshing.is_empty() || s.remote.asking > 0)
}
/// Each tick, off the registry lock: what starts work of its own.
fn off_lock_watches(sessions: &Registry) {
    // A restarted core asks the other Macs which workers its Leads own, each question on a thread of its own.
    crate::sessions::remote_lead::ask_due(sessions);
    // Ticket 1002 lane 2: an Outbox card past its undo time wakes the Home lead to send it, off the lock.
    crate::team::wake_goals(sessions);
    // Coordinator turnover cards whose session closed or no longer coordinates go.
    crate::team::turnover::watch(sessions);
    // VC1: a new agent version's own delivery turn, on a thread of its own.
    crate::agent_canary::turn_watch(sessions);
    // UX-MID-01: off-lock Codex restart for pending mid-turn model switches.
    let due = sessions
        .lock()
        .map(|s| crate::sessions::next_switch::take_due_codex(&s))
        .unwrap_or_default();
    for job in due {
        let reg = Arc::clone(sessions);
        let _ = thread::Builder::new()
            .name(format!("codex-switch-{}", job.nonce))
            .spawn(move || {
                let _guard = job.guard;
                let reply = crate::sessions::switch_model_checked(&reg, job.request, |s| {
                    crate::sessions::next_switch::check_codex_job(s, &job.id, job.nonce)
                });
                if let Err(err) = reply
                    && let Ok(mut s) = reg.lock()
                {
                    crate::sessions::next_switch::finish_codex_job_err(
                        &mut s, &job.id, job.nonce, err,
                    );
                }
            });
    }
}
fn serve_with(home: &Path, record: bool) -> Result<(), String> {
    let sock = home.join("core.sock");
    let len = sock.as_os_str().len();
    if len > SOCKET_PATH_MAX {
        return Err(format!(
            "core socket path {} is {len} bytes, over the {SOCKET_PATH_MAX}-byte unix socket limit; use a shorter NUNCHIRO_HOME",
            sock.display()
        ));
    }
    store::private_dir(home)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(home.join("core.lock"))
        .map_err(|e| e.to_string())?;
    // The advisory lock spans the entire core lifetime, including stale-socket recovery.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(flock_failure(std::io::Error::last_os_error()));
    }
    crate::probe::raise_nofile();
    crate::opener::init(home, record); // ticket 800
    crate::login_path::adopt_requested(); // ticket 575: no thread runs yet (`logs::start` below starts the first)
    // v2-13a: from here, under the lock (one writer per log), stderr (every `eprintln!`) and panics go through the
    // redacting writer under logs/.
    let logs = crate::logs::start(home)?;
    let interrupted = !home.join(STOPPED).exists()
        && fs::symlink_metadata(home.join("core.sock")).is_ok_and(|m| m.file_type().is_socket());
    crate::digest::faults::start(home, interrupted);
    // Ticket 1130 C-C3: from here each event is also kept on disk; a core without its journal still serves.
    let journal = crate::events::journal(home)
        .map_err(|e| {
            crate::digest::faults::record(
                home,
                crate::digest::faults::Place::Receipts,
                format_args!("event journal: {e}"),
            )
        })
        .ok();
    crate::accounts::check_own_rows_soon(home); // the Reviewer's family pick reads them (never in tests)
    if let Err(e) =
        crate::outbox::effect::EffectStore::recover_after_restart(home, crate::queue::now_ms())
    {
        eprintln!("effect store recovery: {e}");
    }
    let result = serve_locked(home);
    crate::record::checkpoint_faults(home);
    // Here, not in serve_locked: its early `?` returns would skip it. A status command still running (a hung
    // one) would outlive the core in its own process group.
    crate::accounts::stop_probes();
    if let Err(e) = &result {
        eprintln!("core stopped: {e}");
    }
    drop(journal);
    drop(logs);
    result
}
/// Runs one core tick: registry tick, `FastWindow::in_flight`, off-lock watches, scrollback drain, and check-in judge.
pub(super) fn run_tick(
    home: &Path,
    sessions: &Arc<Mutex<Sessions>>,
    fast: &Mutex<FastWindow>,
    draining: &Arc<AtomicBool>,
) -> Result<Option<Duration>, String> {
    #[cfg(test)]
    {
        cadence::tick_counts(home).fetch_add(1, Ordering::SeqCst);
        drop(cadence::tick_gate(home).lock());
    }
    let (pending, in_flight, deadline) = {
        let mut registry = sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let ticked = registry.tick();
        crate::sessions::kept_current(&mut registry, ticked.is_ok());
        if let Err(error) = ticked {
            eprintln!("waiting observer: {error}");
        }
        (
            registry.scrollback_pending(),
            registry.in_flight(),
            registry.next_deadline(),
        )
    };
    crate::sessions::flush_off_lock_stops(|| sessions.lock().ok());
    fast.lock()
        .unwrap_or_else(|e| e.into_inner())
        .in_flight(in_flight);
    off_lock_watches(sessions);
    // V1A-74 follow-up: exited sessions' scrollback is masked and written on its own thread, off the
    // registry lock and off this loop, so neither accepts nor the next tick wait for it.
    if pending && !draining.swap(true, Ordering::SeqCst) {
        let (registry, done) = (sessions.clone(), draining.clone());
        let spawned = thread::Builder::new().spawn(move || {
            // Cleared on the way out even if the drain panics, so a later tick drains again.
            struct Done(Arc<AtomicBool>);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let _done = Done(done);
            Sessions::drain_scrollback(&registry);
        });
        if let Err(e) = spawned {
            eprintln!("scrollback drain: no thread ({e}); trying at the next tick");
            draining.store(false, Ordering::SeqCst);
        }
    }
    Sessions::usage_tick(sessions, home);
    Ok(deadline)
}
/// Ticks until the core stops. On a thread of its own: a tick waits for the registry lock, which a save can hold for as
/// long as the disk takes, and the accept loop must not wait with it.
/// S9 r3 & L6-3: the tick runs every TICK for ACTIVE after a mutating core request and as `FastWindow` says after agent
/// output or a holder's end, else sleeps until `next_deadline` (capped at `IDLE_TICK`). Output, holder ends and the
/// core's stop ring `wake`, which this loop waits on whenever idle.
fn tick_loop(
    home: &Path,
    sessions: &Registry,
    fast: &Mutex<FastWindow>,
    stopping: &AtomicBool,
) -> Result<(), String> {
    let draining = Arc::new(AtomicBool::new(false)); // V1A-74 follow-up
    let mut last_tick = std::time::Instant::now();
    let wake = crate::pty::Wake::subscribe().ok();
    let mut next_deadline: Option<Duration> = None;
    while !stopping.load(Ordering::SeqCst) {
        // A ring that is no agent output (a changed board file, a memory wait, a window's job reply) asks for one prompt
        // tick only, so a window's polls never hold the tick at TICK.
        let (idle, period) = {
            let now = std::time::Instant::now();
            let mut f = fast.lock().unwrap_or_else(|e| e.into_inner());
            if wake.as_ref().is_some_and(crate::pty::Wake::drain)
                && !f.output(now, crate::pty::output_seq())
            {
                f.hold(now, TICK);
            }
            if now < f.until() {
                (false, TICK)
            } else {
                (
                    true,
                    next_deadline.unwrap_or(IDLE_TICK).clamp(TICK, IDLE_TICK),
                )
            }
        };
        if last_tick.elapsed() >= period {
            next_deadline = run_tick(home, sessions, fast, &draining)?;
            last_tick = std::time::Instant::now();
            continue;
        }
        let left = period.saturating_sub(last_tick.elapsed());
        match &wake {
            Some(wake) if idle => wait_readable(&[wake.fd()], left),
            _ => thread::sleep(left),
        }
    }
    Ok(())
}
pub(super) fn serve_locked(home: &Path) -> Result<(), String> {
    let _ = fs::remove_file(home.join(STOPPED)); // F24: this core is not the one a full stop ended
    if let Some(note) = crate::login_path::note() {
        eprintln!("{note}"); // ticket 575: once, PATH only
    }
    record_start(home)?; // v1a-23 r2
    crate::images::clean(home); // v1b-05: parts of uploads an earlier core never finished
    crate::team::face_presets::give_missing(home, None);
    crate::hands::core_start(home);
    // v2-2d: removed accounts past their 7 days; a failed sweep never stops the core.
    if let Err(e) = crate::accounts::sweep(home, std::time::SystemTime::now()) {
        eprintln!("account trash sweep: {e}");
    }
    crate::account_signin::sweep(home); // V2.5-34i: logins a crashed core left running
    crate::acp::antigravity_runtime::sweep_at_start(home);
    let sessions = Arc::new(Mutex::new(Sessions::open(home)?));
    let sock = home.join("core.sock");
    if let Ok(meta) = fs::symlink_metadata(&sock) {
        if !meta.file_type().is_socket() {
            return Err("core socket path is not a socket".into());
        }
        fs::remove_file(&sock).map_err(|e| e.to_string())?;
    }
    let token = store::new_id()? + &store::new_id()?;
    crate::logs::register(&token, "core"); // v2-13a
    store::atomic_write(&home.join("core.token"), token.as_bytes())?;
    let listener = UnixListener::bind(&sock).map_err(|e| e.to_string())?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let stopping = Arc::new(AtomicBool::new(false));
    // Ticket 305: set with `stopping` by a full stop only, so a request refused in the wind-down says it will not be
    // served by a next core either.
    let quitting = Arc::new(AtomicBool::new(false));
    on_signals();
    let window = Arc::new(crate::http::spawn(
        home,
        sessions.clone(),
        stopping.clone(),
    )?); // v1a-13
    let (observer_registry, observer_stopping) = (sessions.clone(), stopping.clone());
    let observer = thread::spawn(move || {
        // S9 r3: as the tick: every TICK after output (`FastWindow`) or a transcript line, else every OBSERVER_IDLE.
        let wake = crate::pty::Wake::subscribe().ok();
        let mut fast = FastWindow::new(std::time::Instant::now(), crate::pty::output_seq());
        let mut child_check = std::time::Instant::now();
        while !observer_stopping.load(Ordering::SeqCst) {
            let Some(jobs) = observer_jobs(&observer_registry, &mut fast, &mut child_check) else {
                return;
            };
            for job in jobs {
                if observer_stopping.load(Ordering::SeqCst) {
                    return;
                }
                let (path, result) = job.read();
                // S9 r3: nothing new at the same path changes nothing; skip the registry lock and its board pass.
                if matches!(result, Ok(None)) && path == job.path {
                    continue;
                }
                fast.hold(std::time::Instant::now(), ACTIVE);
                let Ok(mut registry) = observer_registry.lock() else {
                    return;
                };
                if observer_stopping.load(Ordering::SeqCst) {
                    return;
                }
                if let Err(error) = registry.apply_transcript(job, path, result) {
                    eprintln!("transcript observer: {error}");
                }
            }
            let period = if std::time::Instant::now() < fast.until() {
                TICK
            } else {
                OBSERVER_IDLE
            };
            // Only an idle wait ends on output: while active, output keeps it at TICK, never faster.
            match &wake {
                Some(wake) if period == OBSERVER_IDLE => wait_readable(&[wake.fd()], period),
                _ => thread::sleep(period),
            }
            // A window's job reply or layout command rings too: only agent output makes the observer active.
            if wake.as_ref().is_some_and(crate::pty::Wake::drain) {
                fast.output(std::time::Instant::now(), crate::pty::output_seq());
            }
        }
    });
    // V2-8a: the auto-clean task; it does nothing while its setting is off.
    let cleaner =
        crate::worktree_clean::spawn(home.to_path_buf(), sessions.clone(), stopping.clone())
            .map_err(|e| e.to_string())?;
    // Ticket 335: the default-branch fast-forward; it does nothing while its setting is off.
    let _auto_pull =
        crate::auto_pull::spawn(sessions.clone(), stopping.clone()).map_err(|e| e.to_string())?;
    // V2-CF5: the keep-awake task; it holds nothing while its setting is off.
    let keep_awake = crate::keep_awake::spawn_ticker(sessions.clone(), stopping.clone())
        .map_err(|e| e.to_string())?;
    // ORCH-2: background orchestration watch, policy runner, and task dependency release loop.
    let _watch =
        crate::liveness::live::spawn(sessions.clone(), home.to_path_buf(), stopping.clone())
            .map_err(|e| e.to_string())?;
    // V2.5-11: scheduled runs; it sees `stopping` before each start.
    let _schedule =
        crate::schedule::spawn(sessions.clone(), stopping.clone()).map_err(|e| e.to_string())?;
    // Triggers: the webhook's loopback port and the GitHub reads, each asleep while none of its kind is on.
    let _triggers =
        crate::schedule::spawn_triggers(sessions.clone(), stopping.clone(), home.to_path_buf())
            .map_err(|e| e.to_string())?;
    // Held new seats that wait for memory; asleep (no reading) while none waits.
    let _memory_wait =
        crate::pressure::spawn(sessions.clone(), stopping.clone()).map_err(|e| e.to_string())?;
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let fast = Arc::new(Mutex::new(FastWindow::new(
        std::time::Instant::now(),
        crate::pty::output_seq(),
    )));
    // `ticking` reads as closed the moment the tick's thread ends: after a stop, or after an error that ends the core.
    let (ticking, ends) = UnixStream::pair().map_err(|e| e.to_string())?;
    let tick = {
        let (home, sessions) = (home.to_path_buf(), sessions.clone());
        let (fast, stopping) = (fast.clone(), stopping.clone());
        thread::Builder::new()
            .name("tick".into())
            .spawn(move || {
                let _ends = ends;
                tick_loop(&home, &sessions, &fast, &stopping)
            })
            .map_err(|e| e.to_string())?
    };
    while !stopping.load(Ordering::SeqCst) && !tick.is_finished() {
        // V2.5-34i: SIGTERM, SIGINT or SIGHUP takes the `exit` path (agents keep running for the next core, no
        // sign-in login outlives this one), then the core winds down as after an `exit` request.
        if SIGNALLED.load(Ordering::SeqCst) {
            exit_on_signal(home, &sessions);
            crate::stop::stop(&stopping);
            continue;
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                if let Err(e) = stream.set_nonblocking(false) {
                    eprintln!("socket configuration failed; retrying: {e}");
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
                if active.load(Ordering::SeqCst) >= 32 {
                    continue;
                }
                let sessions = sessions.clone();
                let token = token.clone();
                let stopping = stopping.clone();
                let quitting = quitting.clone();
                let home = home.to_path_buf(); // v1a-06
                let window = window.clone(); // v1a-13
                let fast = fast.clone();
                let spawned = counted(&active, move || {
                    let result = connection(
                        &mut stream,
                        &token,
                        &sessions,
                        &stopping,
                        &quitting,
                        &home,
                        &window,
                        Some(&fast),
                    );
                    if let Err(e) = result {
                        eprintln!("socket request failed: {e}");
                    }
                });
                if let Err(e) = spawned {
                    eprintln!("socket request: no thread ({e}); closed unanswered");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // S9: until a connect arrives or the tick's thread ends, not a 10 ms retry. A signal ends the wait too; the
                // limit is for one that another thread took.
                wait_readable(
                    &[
                        std::os::fd::AsRawFd::as_raw_fd(&listener),
                        std::os::fd::AsRawFd::as_raw_fd(&ticking),
                    ],
                    IDLE_TICK,
                );
            }
            Err(e) => {
                eprintln!("socket accept failed; retrying: {e}");
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    // No tick runs while the core winds down, as when this loop ran it. After a tick's error the other threads stop too.
    crate::stop::stop(&stopping);
    tick.join()
        .map_err(|_| "the core's tick stopped unexpectedly")??;
    // Launch preparation is outside the registry; let its bounded commands and rollback finish. For the first 5 s of
    // that wait, a connect that queued after the stop reply gets NOT_SERVED rather than a closed socket; refusals never
    // extend the wait. After it, or in the instant between the last accept and the drop, a connect is refused or
    // closed unanswered.
    let (refusing, until) = (
        Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        std::time::Instant::now() + Duration::from_secs(5),
    );
    let quit = quitting.load(Ordering::SeqCst); // ticket 305: stored before `stopping`, which ended the loop
    let refuse = |mut stream: UnixStream| {
        // Over the cap a connect is dropped unanswered, as in the accept loop.
        if refusing.load(Ordering::SeqCst) >= 32 {
            return;
        }
        refusing.fetch_add(1, Ordering::SeqCst);
        let done = refusing.clone();
        let spawned = thread::Builder::new().spawn(move || {
            refuse_stopping(&mut stream, quit);
            done.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            refusing.fetch_sub(1, Ordering::SeqCst);
        }
    };
    while active.load(Ordering::SeqCst) != 0 && std::time::Instant::now() < until {
        match listener.accept() {
            Ok((stream, _)) => refuse(stream),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
    // The connects that queued during the last sleep; bounded, so a connect flood cannot hold the drop.
    for _ in 0..32 {
        match listener.accept() {
            Ok((stream, _)) => refuse(stream),
            Err(_) => break,
        }
    }
    drop(listener);
    while active.load(Ordering::SeqCst) != 0 {
        thread::sleep(Duration::from_millis(10));
    }
    // v1a-06: each refresh has a bounded transport; let it retire its owned SSH group.
    while remote_busy(&sessions)? {
        thread::sleep(Duration::from_millis(10));
    }
    // Outside filesystem I/O cannot keep the core alive; late results are discarded above.
    let deadline = std::time::Instant::now() + Duration::from_millis(100);
    while !observer.is_finished() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    if observer.is_finished() {
        observer
            .join()
            .map_err(|_| "transcript observer stopped unexpectedly")?;
    }
    // V2-8a: the auto-clean pass sees `stopping` before each step and starts no new removal; one already started
    // (its git calls are bounded) finishes. Waited for up to 30 s; past that the core exits and a half-done removal is
    // a gone record the window cleans up.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !cleaner.is_finished() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    // V2-CF5: at most one tick (1 s) to release its assertion, and never more than 2 s.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !keep_awake.is_finished() && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    fs::remove_file(sock).map_err(|e| e.to_string())?;
    Ok(())
}
/// The reply to a connection the stopping core accepted after its accept loop ended: one short read of the
/// request (so the reply does not race unread input), then NOT_SERVED. Bounded to about 200 ms per peer.
/// V2.5-34i: the `exit` a signal asks for. Q9 en-a-J5-3: as after an `exit` request, the scrollback of sessions that
/// ended just before is written (after a drain already running on the tick's thread) before the core winds down.
pub(super) fn exit_on_signal(home: &Path, sessions: &Mutex<Sessions>) {
    let _ = fs::write(home.join(STOPPED), b""); // F24: asked for, so the app does not start it again
    if let Err(e) = sessions
        .lock()
        .map_err(|_| "session registry unavailable".to_string())
        .and_then(|mut r| r.leave())
    {
        eprintln!("exit on signal: {e}");
    }
    Sessions::drain_scrollback(sessions);
}

fn refuse_stopping(stream: &mut UnixStream, quit: bool) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
    // A connect that closes at once (the CLI's liveness probe) is not logged; one whose request is late still gets the
    // reply (the CLI reads it after its write fails) and is logged.
    if !stream.read(&mut [0; 4096]).is_ok_and(|n| n == 0) {
        eprintln!("{NOT_SERVED_LOG}");
    }
    let response: Response = Err(if quit { NOT_SERVED_QUIT } else { NOT_SERVED }.into());
    if let Ok(mut bytes) = serde_json::to_vec(&response) {
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
    }
}

/// S9: blocks until one of `fds` is readable (an accept is waiting) or `timeout` passes; an accept loop's idle wait.
pub(crate) fn wait_readable(fds: &[std::os::fd::RawFd], timeout: Duration) {
    let mut fds: Vec<libc::pollfd> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let ms = timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    // SAFETY: `fds` is a live, correctly sized array of pollfd for the duration of the call.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
}

pub(super) fn observer_jobs(
    registry: &Registry,
    fast: &mut FastWindow,
    child_check: &mut std::time::Instant,
) -> Option<Vec<crate::waiting::TranscriptJob>> {
    if child_check.elapsed() >= Duration::from_secs(5) {
        crate::probe::cpu::take_reading();
        let checks = {
            let sessions = registry.lock().ok()?;
            crate::sessions::ChildCheck::pending(&sessions)
        };
        for mut child in checks {
            child.read();
            let mut sessions = registry.lock().ok()?;
            child.apply(&mut sessions);
        }
        *child_check = std::time::Instant::now();
    }
    let mut sessions = registry.lock().ok()?;
    fast.in_flight(sessions.in_flight());
    Some(sessions.transcript_jobs())
}
