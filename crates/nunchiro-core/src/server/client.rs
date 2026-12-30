//! The CLI's side of the socket (one request out, one reply in), moved out of `server.rs` to keep it within its size.
use super::{FRAME_BYTES, wait::caller_wait};
use crate::api::*;
#[cfg(test)]
mod tests;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};
pub fn call(home: &Path, request: Request) -> Response {
    call_by(home, request, None)
}
/// Like `call`, always talking to the local Home core even when `NUNCHIRO_MACHINE` is set.
pub fn call_local(home: &Path, request: Request) -> Response {
    let line = call_line_by_mode(home, request, None, false)?;
    decode_response(&line)?
}
/// Like `call`, but returns the raw JSON reply without strict `Reply` enum deserialization, so an older CLI can
/// inspect a newer core's reply even when that core emits newly added enum variants (e.g. a new `OwnerAsk`).
pub fn call_value(home: &Path, request: Request) -> Result<serde_json::Value, String> {
    let line = call_line_by(home, request, None)?;
    serde_json::from_str(&line).map_err(|e| e.to_string())?
}
/// `call` whose whole reply must be in by `until` (ticket 1130 A-D3 round 2): a peer that drips bytes without a newline
/// renews each 15 s read, so only this bounds the time.
pub fn call_by(home: &Path, request: Request, until: Option<Instant>) -> Response {
    let line = call_line_by(home, request, until)?;
    decode_response(&line)?
}
fn call_line_by(home: &Path, request: Request, until: Option<Instant>) -> Result<String, String> {
    call_line_by_mode(home, request, until, true)
}
fn call_line_by_mode(
    home: &Path,
    request: Request,
    until: Option<Instant>,
    honor_machine_env: bool,
) -> Result<String, String> {
    // Ticket 1023: reading `core.token` here makes no caller the owner. The core judges the connecting process itself
    // (`inside_token`), so a session's child that drops NUNCHIRO_TOKEN is still that session's caller.
    let token = std::env::var("NUNCHIRO_TOKEN")
        .or_else(|_| fs::read_to_string(home.join("core.token")))
        .map_err(|e| e.to_string())?;
    // v1a-06: CLI commands always authenticate to their own core first.
    let request = if honor_machine_env && let Ok(machine) = std::env::var("NUNCHIRO_MACHINE") {
        Request::Machine(MachineReq::Remote {
            machine,
            user: None,
            request: Box::new(request),
        })
    } else {
        request
    };
    let stream = UnixStream::connect(home.join("core.sock")).map_err(|e| e.to_string())?;
    call_line_on(stream, &token, request, until)
}
pub(crate) fn call_with_token(home: &Path, token: &str, request: Request) -> Response {
    let stream = UnixStream::connect(home.join("core.sock")).map_err(|e| e.to_string())?;
    call_on(stream, token, request, None)
}
/// Local-only typed client for `nunchiro_wire::HandsReq` over `core.sock`.
pub fn call_hands(
    home: &Path,
    request: nunchiro_wire::HandsReq,
) -> nunchiro_wire::WireResponse<nunchiro_wire::HandsReply> {
    call_hands_with_token(home, &hands_token(home)?, request)
}
fn hands_token(home: &Path) -> Result<String, String> {
    if std::env::var_os("NUNCHIRO_MACHINE").is_some() {
        return Err(nunchiro_wire::HandsRefusalCode::LocalOnly
            .format("hands and Layer 1 bridge calls are local-only"));
    }
    std::env::var("NUNCHIRO_TOKEN")
        .or_else(|_| fs::read_to_string(home.join("core.token")))
        .map_err(|e| e.to_string())
}
/// `call_hands` within `wait`. `Ok(None)`: the request went out and no answer came back, so what it asked may have run.
pub fn call_hands_within(
    home: &Path,
    request: nunchiro_wire::HandsReq,
    wait: Duration,
) -> Result<Option<nunchiro_wire::WireResponse<nunchiro_wire::HandsReply>>, String> {
    let bytes = wire_frame(&hands_token(home)?, request)?;
    let stream = UnixStream::connect(home.join("core.sock")).map_err(|e| e.to_string())?;
    // A zero read timeout is an error, not "now".
    let line = wire_exchange(stream, &bytes, wait.max(Duration::from_millis(1)));
    Ok(line.ok().and_then(|l| serde_json::from_str(&l).ok()))
}
/// Local-only typed client for `nunchiro_wire::HandsReq` with an explicit caller token.
pub fn call_hands_with_token(
    home: &Path,
    token: &str,
    request: nunchiro_wire::HandsReq,
) -> nunchiro_wire::WireResponse<nunchiro_wire::HandsReply> {
    call_wire_raw(home, token, request, Duration::from_secs(70))
}
/// Local-only typed client for `nunchiro_wire::BrowserReq` over `core.sock`.
pub fn call_browser(home: &Path, request: nunchiro_wire::BrowserReq) -> Response {
    if std::env::var_os("NUNCHIRO_MACHINE").is_some() {
        return Err("browser verbs are local to this Mac".into());
    }
    let token = std::env::var("NUNCHIRO_TOKEN")
        .or_else(|_| fs::read_to_string(home.join("core.token")))
        .map_err(|e| e.to_string())?;
    let line = call_wire_line(home, &token, request, super::wait::REPLY_WAIT)?;
    decode_response(&line)?
}
/// Local-only typed client for `nunchiro_wire::PageReq` over `core.sock`.
pub fn call_page(home: &Path, request: nunchiro_wire::PageReq) -> Response {
    if std::env::var_os("NUNCHIRO_MACHINE").is_some() {
        return Err("pages are local to this Mac".into());
    }
    call_here(home, request)
}
/// Local-only typed client for `nunchiro_wire::RoleSkillReq` over `core.sock`.
pub fn call_role_skill(home: &Path, request: nunchiro_wire::RoleSkillReq) -> Response {
    if std::env::var_os("NUNCHIRO_MACHINE").is_some() {
        return Err("the skills of a role are local to this Mac".into());
    }
    call_here(home, request)
}
fn call_here<Req: serde::Serialize>(home: &Path, request: Req) -> Response {
    let token = std::env::var("NUNCHIRO_TOKEN")
        .or_else(|_| fs::read_to_string(home.join("core.token")))
        .map_err(|e| e.to_string())?;
    let line = call_wire_line(home, &token, request, super::wait::REPLY_WAIT)?;
    decode_response(&line)?
}
/// Local-only typed client for `nunchiro_wire::ProviderReq` over `core.sock`.
pub fn call_provider(
    home: &Path,
    request: nunchiro_wire::ProviderReq,
) -> nunchiro_wire::WireResponse<nunchiro_wire::ProviderReply> {
    if std::env::var_os("NUNCHIRO_MACHINE").is_some() {
        return Err("provider operations are local to this Mac".into());
    }
    let token = std::env::var("NUNCHIRO_TOKEN")
        .or_else(|_| fs::read_to_string(home.join("core.token")))
        .map_err(|e| e.to_string())?;
    call_wire_raw(home, &token, request, super::wait::REPLY_WAIT)
}
fn call_wire_raw<Req: serde::Serialize, Res: serde::de::DeserializeOwned>(
    home: &Path,
    token: &str,
    request: Req,
    wait: Duration,
) -> Result<Res, String> {
    let line = call_wire_line(home, token, request, wait)?;
    serde_json::from_str(&line).map_err(|e| e.to_string())?
}
fn call_wire_line<Req: serde::Serialize>(
    home: &Path,
    token: &str,
    request: Req,
    wait: Duration,
) -> Result<String, String> {
    let stream = UnixStream::connect(home.join("core.sock")).map_err(|e| e.to_string())?;
    wire_exchange(stream, &wire_frame(token, request)?, wait)
}
fn wire_frame<Req: serde::Serialize>(token: &str, request: Req) -> Result<Vec<u8>, String> {
    let env = nunchiro_wire::WireEnvelope {
        token: token.into(),
        request,
    };
    let mut bytes = serde_json::to_vec(&env).map_err(|e| e.to_string())?;
    if bytes.len() as u64 >= FRAME_BYTES {
        return Err("request exceeds frame limit".into());
    }
    bytes.push(b'\n');
    Ok(bytes)
}
fn wire_exchange(mut stream: UnixStream, bytes: &[u8], wait: Duration) -> Result<String, String> {
    type TimeoutSetter = fn(&UnixStream, Option<Duration>) -> std::io::Result<()>;
    let set: [(TimeoutSetter, _); 2] = [
        (UnixStream::set_read_timeout, wait),
        (UnixStream::set_write_timeout, Duration::from_secs(5)),
    ];
    for (set, time) in set {
        match set(&stream, Some(time)) {
            Err(e) if e.raw_os_error() != Some(libc::EINVAL) => return Err(e.to_string()),
            _ => {}
        }
    }
    // Match `call_line_on`: a winding-down core replies NOT_SERVED and closes before reading a late request.
    let written = stream.write_all(bytes);
    if let Err(e) = &written
        && !matches!(
            e.kind(),
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
        )
    {
        return Err(e.to_string());
    }
    read_reply(stream, written, false, wait)
}

const REPLY_BYTES: u64 = 64 * 1024 * 1024;

fn read_reply(
    reader: impl Read,
    written: std::io::Result<()>,
    stopping: bool,
    wait: Duration,
) -> Result<String, String> {
    // Allow the newline after a full reply. Check bytes before decoding, even if the cut splits UTF-8.
    let mut line = Vec::new();
    let read = BufReader::new(reader.take(REPLY_BYTES + 1)).read_until(b'\n', &mut line);
    // No answer behind a failed write: the write's error is the one to report.
    if let Err(e) = written
        && line.is_empty()
    {
        return Err(e.to_string());
    }
    read.map_err(|e| read_error(e, stopping, wait))?;
    if line.len() as u64 > REPLY_BYTES && line.last() != Some(&b'\n') {
        return Err(format!(
            "core reply exceeds the {} MiB limit",
            REPLY_BYTES / (1024 * 1024)
        ));
    }
    String::from_utf8(line).map_err(|e| e.to_string())
}
pub(super) fn read_error(e: std::io::Error, stopping: bool, wait: Duration) -> String {
    if matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ) {
        if stopping {
            "core did not answer stop".into()
        } else {
            format!(
                "core did not answer in {} s; the request may still finish",
                wait.as_secs()
            )
        }
    } else {
        e.to_string()
    }
}
/// One request and its reply over a connected socket (apart from `connect`, so a test can let the core answer and
/// close before the first call here).
pub(super) fn call_on(
    stream: UnixStream,
    token: &str,
    request: Request,
    until: Option<Instant>,
) -> Response {
    let line = call_line_on(stream, token, request, until)?;
    decode_response(&line)?
}
#[cfg(test)]
pub(super) fn call_on_with_wait(
    stream: UnixStream,
    token: &str,
    request: Request,
    until: Option<Instant>,
    wait: Duration,
) -> Response {
    let line = call_line_on_with_wait(stream, token, request, until, wait)?;
    decode_response(&line)?
}
fn call_line_on(
    stream: UnixStream,
    token: &str,
    request: Request,
    until: Option<Instant>,
) -> Result<String, String> {
    let wait = caller_wait(&request);
    call_line_on_with_wait(stream, token, request, until, wait)
}
fn call_line_on_with_wait(
    mut stream: UnixStream,
    token: &str,
    request: Request,
    until: Option<Instant>,
    wait: Duration,
) -> Result<String, String> {
    // macOS answers EINVAL to a socket timeout once the peer has closed: a core that replied and hung up before this
    // caller ran on (`refuse_stopping`, a busy machine). Its answer is still there to read, and a closed peer cannot
    // make the write or the read wait, so the missing timeout costs nothing.
    type TimeoutSetter = fn(&UnixStream, Option<Duration>) -> std::io::Result<()>;
    let set: [(TimeoutSetter, _); 2] = [
        (UnixStream::set_read_timeout, wait),
        (UnixStream::set_write_timeout, Duration::from_secs(5)),
    ];
    for (set, time) in set {
        match set(&stream, Some(time)) {
            Err(e) if e.raw_os_error() != Some(libc::EINVAL) => return Err(e.to_string()),
            _ => {}
        }
    }
    // V2-1b: `serve restart` asks the core to exit
    let stopping = matches!(
        request,
        Request::Stop | Request::Exit | Request::ExitIfIdle { .. }
    );
    let mut bytes = serde_json::to_vec(&Envelope {
        token: token.into(),
        request,
    })
    .map_err(|e| e.to_string())?;
    if bytes.len() as u64 >= FRAME_BYTES {
        return Err("request exceeds frame limit".into());
    }
    bytes.push(b'\n');
    // A winding-down core answers NOT_SERVED and closes without waiting for a late request (`refuse_stopping`): the
    // write then fails, but that answer is still there to read, and the CLI reruns the request on the next core.
    let written = stream.write_all(&bytes);
    if let Err(e) = &written
        && !matches!(
            e.kind(),
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
        )
    {
        return Err(e.to_string());
    }
    read_reply(
        Until {
            stream,
            until,
            wait,
        },
        written,
        stopping,
        wait,
    )
}

/// A reply stream whose every read waits at most until `until`, so the deadline is the whole reply's, not each read's.
pub(super) struct Until {
    pub(super) stream: UnixStream,
    pub(super) until: Option<Instant>,
    pub(super) wait: Duration,
}
impl Read for Until {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            // macOS answers EINVAL to SO_RCVTIMEO once the peer has closed: a core that replied and hung up before
            // this first read. The reply is still there to read, and a closed peer cannot make the read wait.
            match self.stream.set_read_timeout(Some(left.min(self.wait))) {
                Err(e) if e.raw_os_error() != Some(libc::EINVAL) => return Err(e),
                _ => {}
            }
        }
        self.stream.read(buf)
    }
}
