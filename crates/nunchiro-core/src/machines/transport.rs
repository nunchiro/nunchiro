//! Bounded SSH capture; unlike launch version probes, snapshots may reach 8 MiB.
use super::SendError;
use crate::api::{MachineReq, Request, SessionReq};
use std::{
    fs::File,
    io::{Read, Seek},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
const MAX_OUTPUT: usize = 8 * 1024 * 1024;

/// The bound on one SSH request. Starts, switches, closes, and restarts have bounds past 6 s (`server::wait::reply_wait`),
/// so killing the transport mid-way would leave remote work done while reporting failure. They get `reply_wait - 5 s`,
/// leaving this core time to answer its own caller. Every other request keeps 6 s so a dead link never holds reads.
pub(crate) fn ssh_limit(request: &Request) -> Duration {
    const QUICK: Duration = Duration::from_secs(6);
    const ANSWER: Duration = Duration::from_secs(5);
    match request {
        Request::Machine(
            MachineReq::MachineStart { start, .. } | MachineReq::Admit { start, .. },
        )
        | Request::Session(SessionReq::StartAnyway { start }) => ssh_limit(start),
        Request::Machine(MachineReq::Forwarded { request, .. }) => ssh_limit(request),
        Request::Session(
            SessionReq::Start { .. }
            | SessionReq::SwitchModel { .. }
            | SessionReq::Close { .. }
            | SessionReq::SessionTidy { .. },
        )
        // Only a thread of its own waits for a copy, and a slow link needs its time.
        | Request::Machine(
            MachineReq::RemoteService { restart: true } | MachineReq::StoreCopyPut { .. },
        ) => {
            crate::server::wait::reply_wait(request)
                .saturating_sub(ANSWER)
                .max(QUICK)
        }
        _ => QUICK,
    }
}

/// The first error line of an ssh whose master got no more sessions from sshd (`MaxSessions`, 10 by default).
const REFUSED: &[u8] =
    b"mux_client_request_session: session request failed: Session open refused by peer";

/// Whether the request goes once more: ssh ended because its session on the master never opened, and time is left. The
/// other side can print the same words, so `file` counts too: ssh shares its offset, and it is still 0 only when not one
/// byte of the request was sent.
fn goes_alone(output: &Output, file: &mut File, deadline: Instant) -> bool {
    let first = output.stderr.split(|b| *b == b'\n').next();
    output.status.code() == Some(255)
        && output.stdout.is_empty()
        && first.map(|l| l.strip_suffix(b"\r").unwrap_or(l)) == Some(REFUSED)
        && file.stream_position().is_ok_and(|at| at == 0)
        && Instant::now() < deadline
}

/// Sends the request in `file` with the ssh that `ssh` builds, on `master` or alone, and gives what came back. A
/// request that got no session on the master goes once more, alone; `limit` holds for both together.
pub(super) fn request(
    alias: &str,
    mut file: File,
    limit: Duration,
    master: Option<&Path>,
    ssh: impl Fn(Option<&Path>) -> Result<Command, SendError>,
) -> Result<Vec<u8>, SendError> {
    let deadline = Instant::now() + limit;
    // Both wordings stand where web/tests/core-reasons.ts finds them: the window has a line for each.
    let run = |file: &File, master| {
        let mut command = ssh(master)?;
        let left = deadline.saturating_duration_since(Instant::now());
        let stdin = file.try_clone().map_err(|e| e.to_string());
        stdin
            .and_then(|stdin| {
                command.stdin(stdin);
                output(command, left)
            })
            .map_err(|e| format!("machine {alias}: SSH {e}"))
            .map_err(SendError::Transport)
    };
    let mut output = run(&file, master)?;
    if master.is_some() && goes_alone(&output, &mut file, deadline) {
        output = run(&file, None)?;
    }
    if !output.status.success() {
        return Err(format!(
            "machine {alias}: SSH {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
        .map_err(SendError::Transport);
    }
    Ok(output.stdout)
}

pub fn output(mut command: Command, timeout: Duration) -> Result<Output, String> {
    let child = command
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    capture(child, timeout)
}

fn capture(mut child: std::process::Child, timeout: Duration) -> Result<Output, String> {
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    for fd in [stdout.as_raw_fd(), stderr.as_raw_fd()] {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1
        {
            unsafe {
                libc::killpg(child.id() as i32, libc::SIGKILL);
            }
            let _ = child.wait();
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    let deadline = Instant::now() + timeout;
    let mut status = None;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut out_done = false;
    let mut err_done = false;
    let result = loop {
        let mut progress = false;
        let was_running = status.is_none();
        for (reader, bytes, done) in [
            (&mut stdout as &mut dyn Read, &mut out, &mut out_done),
            (&mut stderr as &mut dyn Read, &mut err, &mut err_done),
        ] {
            if *done {
                continue;
            }
            let mut buf = [0; 8192];
            match reader.read(&mut buf) {
                Ok(0) => *done = true,
                Ok(n) => {
                    progress = true;
                    let keep = n.min(MAX_OUTPUT + 1 - bytes.len());
                    bytes.extend_from_slice(&buf[..keep]);
                }
                // Nothing there after its end was seen: the output is complete. Another process may hold the pipe open.
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => *done = status.is_some(),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    if status.is_none() {
                        stop_command(&mut child);
                    }
                    return Err(e.to_string());
                }
            }
        }
        if status.is_none() {
            match crate::process::exited(child.id()) {
                Ok(true) => {
                    // Retire the group before wait() releases the leader's PID for reuse.
                    unsafe {
                        libc::killpg(child.id() as i32, libc::SIGKILL);
                    }
                    match child.wait() {
                        Ok(exit) => status = Some(exit),
                        Err(e) => break Err(e.to_string()),
                    }
                }
                Ok(false) => {}
                Err(e) => break Err(e.to_string()),
            }
        }

        if status.is_some() && out_done && err_done {
            break Ok(());
        }
        if Instant::now() >= deadline {
            // Exit can race the reads above. Drain buffered bytes through EOF without
            // sleeping, bounded even if a descendant keeps writing outside the group.
            if status.is_some() && (was_running || progress) {
                if out.len() > MAX_OUTPUT || err.len() > MAX_OUTPUT {
                    break Ok(());
                }
                continue;
            }
            break Err(format!(
                "command timed out after {} ms",
                timeout.as_millis()
            ));
        }
        if !progress {
            thread::sleep(Duration::from_millis(10));
        }
    };
    if result.is_err() && status.is_none() {
        stop_command(&mut child);
    }
    result?;
    if out.len() > MAX_OUTPUT || err.len() > MAX_OUTPUT {
        return Err("remote reply exceeds 8 MiB limit".into());
    }
    Ok(Output {
        status: status.unwrap(),
        stdout: out,
        stderr: err,
    })
}
fn stop_command(child: &mut std::process::Child) {
    if crate::process::exited(child.id()).is_ok() {
        unsafe {
            libc::killpg(child.id() as i32, libc::SIGKILL);
        }
        let _ = child.wait();
    }
}

#[test]
fn exited_child_drains_buffered_output_at_deadline() {
    let child = crate::process::command("/bin/sh")
        .args(["-c", "printf reply; printf diagnostic >&2"])
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Observe exit without reaping, leaving both pipes unread for the first capture pass.
    while !crate::process::exited(child.id()).unwrap() {
        thread::yield_now();
    }
    let output = capture(child, Duration::ZERO).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"reply");
    assert_eq!(output.stderr, b"diagnostic");
}

#[test]
fn no_second_send_when_no_time_is_left() {
    use std::os::unix::process::ExitStatusExt;
    let mut file = tempfile::tempfile().unwrap();
    let refused = Output {
        status: std::process::ExitStatus::from_raw(255 << 8),
        stdout: vec![],
        stderr: REFUSED.to_vec(),
    };
    let now = Instant::now();
    assert!(goes_alone(
        &refused,
        &mut file,
        now + Duration::from_secs(60)
    ));
    assert!(!goes_alone(&refused, &mut file, now));
}

#[test]
fn a_reply_does_not_wait_for_another_holder_of_the_pipe() {
    for size in [5, 1 << 20] {
        crate::process::held_pipe_tests::whole_reply_while_the_pipe_is_held(size, output);
    }
}
