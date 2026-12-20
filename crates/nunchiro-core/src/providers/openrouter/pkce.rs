//! OpenRouter OAuth PKCE loopback flow: ephemeral `127.0.0.1:0` listener,
//! S256 challenge, constant-time state verification, timeout, cancellation, and duplicate rejection.
use super::{
    OPENROUTER_AUTH_URL, PkceCallbackOutcome, SecretBytes, constant_time_eq,
    exchange_authorization_code, refresh_credits_after_connect, store_key_and_bump,
};
use nunchiro_wire::OpenrouterAuthPhase;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const PKCE_TIMEOUT: Duration = Duration::from_secs(300);
const SOCKET_READ_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_CAP: u64 = 8 * 1024;
const MAX_ATTEMPTS: usize = 16;

const ERR_EXCHANGE: &str = "OpenRouter sign-in could not exchange the authorization code";

fn fail(msg: &'static str) -> Option<String> {
    Some(msg.into())
}

#[derive(Clone)]
pub(super) struct AttemptSnapshot {
    pub(super) phase: OpenrouterAuthPhase,
    pub(super) error: Option<String>,
}

struct Attempt {
    home: PathBuf,
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<AttemptSnapshot>>,
    created: Instant,
}

#[derive(Default)]
struct PkceRegistry {
    attempts: HashMap<String, Attempt>,
    home_gen: HashMap<PathBuf, u64>,
}

static REGISTRY: LazyLock<Mutex<PkceRegistry>> = LazyLock::new(Default::default);

/// RFC 7636 base64url encoding without padding.
pub(super) fn base64url_nopad(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .map_err(|_| "could not generate random sign-in state".to_string())?;
    Ok(buf)
}

pub(super) fn s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64url_nopad(&digest)
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                let hi = *bytes.get(i + 1)?;
                let lo = *bytes.get(i + 2)?;
                let pair = [hi, lo];
                let hex = std::str::from_utf8(&pair).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

pub(super) fn parse_query_params(target: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();
    let Some((_, query)) = target.split_once('?') else {
        return params;
    };
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if let (Some(k), Some(v)) = (percent_decode(k), percent_decode(v)) {
            params.entry(k).or_insert(v);
        }
    }
    params
}

/// Pure validation of a PKCE callback against the expected `state` and one-use `already_consumed` flag.
pub(super) fn evaluate_callback(
    expected_state: &str,
    received_state: Option<&str>,
    code: Option<&str>,
    error_param: Option<&str>,
    already_consumed: bool,
) -> PkceCallbackOutcome {
    if already_consumed {
        return PkceCallbackOutcome {
            accepted: false,
            status_code: 409,
            error: fail("OpenRouter sign-in callback already handled"),
        };
    }
    if error_param.is_some_and(|e| !e.is_empty()) {
        return PkceCallbackOutcome {
            accepted: false,
            status_code: 400,
            error: fail("OpenRouter sign-in was denied"),
        };
    }
    let Some(got_state) = received_state.filter(|s| !s.is_empty()) else {
        return PkceCallbackOutcome {
            accepted: false,
            status_code: 400,
            error: fail("OpenRouter sign-in state did not match"),
        };
    };
    if !constant_time_eq(expected_state.as_bytes(), got_state.as_bytes()) {
        return PkceCallbackOutcome {
            accepted: false,
            status_code: 400,
            error: fail("OpenRouter sign-in state did not match"),
        };
    }
    if code.is_none_or(|c| c.is_empty() || c.len() > 2048 || c.chars().any(char::is_control)) {
        return PkceCallbackOutcome {
            accepted: false,
            status_code: 400,
            error: fail("OpenRouter sign-in returned no authorization code"),
        };
    }
    PkceCallbackOutcome {
        accepted: true,
        status_code: 200,
        error: None,
    }
}

fn write_http_response(stream: &mut TcpStream, status: u16, reason: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn read_callback_target(stream: &mut TcpStream) -> Option<String> {
    // macOS accepted sockets inherit O_NONBLOCK from a non-blocking listener; clear it before blocking reads.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(SOCKET_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_READ_TIMEOUT));
    let cap = REQUEST_CAP as usize;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < cap {
        let max_read = (cap - buf.len()).min(chunk.len());
        match stream.read(&mut chunk[..max_read]) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
                return None;
            }
        }
    }
    let text = std::str::from_utf8(&buf).ok()?;
    let line = text.lines().next()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    if method != "GET" {
        return None;
    }
    Some(target.to_string())
}

fn set_attempt_state(
    slot: &Mutex<AttemptSnapshot>,
    phase: OpenrouterAuthPhase,
    error: Option<String>,
) {
    if let Ok(mut guard) = slot.lock() {
        guard.phase = phase;
        guard.error = error;
    }
}

fn check_attempt_inactive(
    home: &Path,
    generation: u64,
    cancel: &AtomicBool,
    deadline: Instant,
    reg: &PkceRegistry,
) -> Option<(OpenrouterAuthPhase, Option<String>, u16, &'static str)> {
    if cancel.load(Ordering::SeqCst) || reg.home_gen.get(home).copied() != Some(generation) {
        return Some((
            OpenrouterAuthPhase::Cancelled,
            None,
            409,
            "OpenRouter sign-in was cancelled. You may close this tab.",
        ));
    }
    if Instant::now() >= deadline {
        return Some((
            OpenrouterAuthPhase::TimedOut,
            fail("OpenRouter sign-in timed out"),
            408,
            "OpenRouter sign-in timed out. You may close this tab.",
        ));
    }
    None
}

struct ListenerCtx {
    home: PathBuf,
    generation: u64,
    verifier: SecretBytes,
    expected_state: SecretBytes,
    cancel: Arc<AtomicBool>,
    slot: Arc<Mutex<AttemptSnapshot>>,
    deadline: Instant,
}

fn reject_if_inactive(ctx: &ListenerCtx, stream: &mut TcpStream) -> bool {
    let Ok(reg) = REGISTRY.lock() else {
        write_http_response(stream, 500, "Internal Server Error", "Sign-in unavailable.");
        set_attempt_state(
            &ctx.slot,
            OpenrouterAuthPhase::Failed,
            Some("OpenRouter sign-in state unavailable".into()),
        );
        return true;
    };
    if let Some((phase, err, status, body)) =
        check_attempt_inactive(&ctx.home, ctx.generation, &ctx.cancel, ctx.deadline, &reg)
    {
        set_attempt_state(&ctx.slot, phase, err);
        drop(reg);
        write_http_response(stream, status, "Conflict", body);
        return true;
    }
    set_attempt_state(&ctx.slot, OpenrouterAuthPhase::Exchanging, None);
    false
}

fn commit_pkce_key(ctx: &ListenerCtx, stream: &mut TcpStream, key: SecretBytes) {
    // Recheck atomically under REGISTRY mutex right before Keychain storage.
    let stored = {
        let Ok(reg) = REGISTRY.lock() else {
            drop(key);
            write_http_response(stream, 500, "Internal Server Error", "Sign-in unavailable.");
            set_attempt_state(
                &ctx.slot,
                OpenrouterAuthPhase::Failed,
                Some("OpenRouter sign-in state unavailable".into()),
            );
            return;
        };
        if let Some((phase, err, status, body)) =
            check_attempt_inactive(&ctx.home, ctx.generation, &ctx.cancel, ctx.deadline, &reg)
        {
            drop(key);
            set_attempt_state(&ctx.slot, phase, err);
            drop(reg);
            write_http_response(stream, status, "Conflict", body);
            return;
        }
        let res = store_key_and_bump(&ctx.home, &key);
        drop(key);
        if res.is_ok() {
            set_attempt_state(&ctx.slot, OpenrouterAuthPhase::Connected, None);
        }
        res
    };
    match stored {
        Ok(()) => {
            write_http_response(
                stream,
                200,
                "OK",
                "Connected OpenRouter to Nunchiro. You may close this tab.",
            );
            refresh_credits_after_connect(&ctx.home);
        }
        Err(e) => {
            let safe = if e.is_empty() {
                ERR_EXCHANGE.to_string()
            } else {
                e
            };
            set_attempt_state(&ctx.slot, OpenrouterAuthPhase::Failed, Some(safe));
            write_http_response(
                stream,
                500,
                "Internal Server Error",
                "OpenRouter key could not be saved. You may close this tab.",
            );
        }
    }
}

fn finish_pkce_callback(ctx: &ListenerCtx, stream: &mut TcpStream, code: &str) {
    // 1. Recheck cancellation, superseded generation, and deadline right before code exchange.
    if reject_if_inactive(ctx, stream) {
        return;
    }
    let verifier_str = std::str::from_utf8(ctx.verifier.as_bytes()).unwrap_or("");
    let key = match exchange_authorization_code(code, verifier_str) {
        Ok(k) => k,
        Err(e) => {
            let safe = if e.is_empty() {
                ERR_EXCHANGE.to_string()
            } else {
                e
            };
            let inactive = REGISTRY.lock().ok().and_then(|reg| {
                check_attempt_inactive(&ctx.home, ctx.generation, &ctx.cancel, ctx.deadline, &reg)
            });
            if let Some((phase, err, status, body)) = inactive {
                set_attempt_state(&ctx.slot, phase, err);
                write_http_response(stream, status, "Conflict", body);
            } else {
                set_attempt_state(&ctx.slot, OpenrouterAuthPhase::Failed, Some(safe));
                write_http_response(
                    stream,
                    502,
                    "Bad Gateway",
                    "OpenRouter sign-in could not complete. You may close this tab.",
                );
            }
            return;
        }
    };
    // 2. Atomically recheck and store under REGISTRY mutex, then send 200 OK only on success.
    commit_pkce_key(ctx, stream, key);
}

fn run_listener(ctx: ListenerCtx, listener: TcpListener) {
    let _ = listener.set_nonblocking(true);
    while Instant::now() < ctx.deadline {
        if ctx.cancel.load(Ordering::SeqCst) {
            set_attempt_state(&ctx.slot, OpenrouterAuthPhase::Cancelled, None);
            return;
        }
        match listener.accept() {
            Ok((mut stream, addr)) => {
                if !addr.ip().is_loopback() {
                    continue;
                }
                let Some(target) = read_callback_target(&mut stream) else {
                    write_http_response(&mut stream, 400, "Bad Request", "Invalid callback.");
                    continue;
                };
                if !target.starts_with("/callback") {
                    write_http_response(&mut stream, 404, "Not Found", "Not found.");
                    continue;
                }
                let params = parse_query_params(&target);
                let expected = std::str::from_utf8(ctx.expected_state.as_bytes()).unwrap_or("");
                let outcome = evaluate_callback(
                    expected,
                    params.get("state").map(String::as_str),
                    params.get("code").map(String::as_str),
                    params.get("error").map(String::as_str),
                    false,
                );
                if !outcome.accepted {
                    write_http_response(
                        &mut stream,
                        outcome.status_code,
                        "Bad Request",
                        "OpenRouter sign-in could not be verified. You may close this tab.",
                    );
                    set_attempt_state(&ctx.slot, OpenrouterAuthPhase::Failed, outcome.error);
                    return;
                }
                // Close the listener before exchanging so duplicate callbacks cannot be accepted.
                drop(listener);
                let code = SecretBytes::new(
                    params
                        .get("code")
                        .map(String::as_str)
                        .unwrap_or("")
                        .as_bytes()
                        .to_vec(),
                );
                let code_str = std::str::from_utf8(code.as_bytes()).unwrap_or("");
                finish_pkce_callback(&ctx, &mut stream, code_str);
                return;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                set_attempt_state(
                    &ctx.slot,
                    OpenrouterAuthPhase::Failed,
                    fail("OpenRouter sign-in listener stopped"),
                );
                return;
            }
        }
    }
    set_attempt_state(
        &ctx.slot,
        OpenrouterAuthPhase::TimedOut,
        fail("OpenRouter sign-in timed out"),
    );
}

pub(super) fn build_auth_url(
    port: u16,
    challenge: &str,
    state: &str,
    limit_micro_usd: Option<u64>,
) -> String {
    let callback = format!("http://127.0.0.1:{port}/callback");
    let mut url = format!(
        "{OPENROUTER_AUTH_URL}?callback_url={}&code_challenge={}&code_challenge_method=S256&state={}&key_label=Nunchiro",
        percent_encode(&callback),
        percent_encode(challenge),
        percent_encode(state),
    );
    if let Some(limit) = limit_micro_usd.filter(|&v| v > 0) {
        let dollars = (limit as f64) / 1_000_000.0;
        url.push_str(&format!("&limit={dollars:.2}"));
    }
    url
}

fn sweep_attempts(map: &mut HashMap<String, Attempt>) {
    let max_age = Duration::from_secs(600);
    map.retain(|_, a| a.created.elapsed() < max_age);
    while map.len() >= MAX_ATTEMPTS {
        let Some(oldest) = map
            .iter()
            .min_by_key(|(_, a)| a.created)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        if let Some(removed) = map.remove(&oldest) {
            removed.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// Starts a 1-click PKCE sign-in on an ephemeral `127.0.0.1:0` loopback listener.
pub(super) fn start_pkce(
    home: &Path,
    limit_micro_usd: Option<u64>,
) -> Result<(String, String), String> {
    start_pkce_with_timeout(home, limit_micro_usd, PKCE_TIMEOUT)
}

pub(super) fn start_pkce_with_timeout(
    home: &Path,
    limit_micro_usd: Option<u64>,
    timeout: Duration,
) -> Result<(String, String), String> {
    let verifier_str = base64url_nopad(&random_bytes::<32>()?);
    let challenge = s256_challenge(&verifier_str);
    let state_str = base64url_nopad(&random_bytes::<24>()?);
    let attempt_bytes = random_bytes::<16>()?;
    let attempt_id: String = attempt_bytes.iter().map(|b| format!("{b:02x}")).collect();

    let bind_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let listener = TcpListener::bind(bind_addr)
        .map_err(|_| "could not bind loopback OpenRouter sign-in listener".to_string())?;
    let port = listener
        .local_addr()
        .map_err(|_| "could not read OpenRouter sign-in listener port".to_string())?
        .port();
    let auth_url = build_auth_url(port, &challenge, &state_str, limit_micro_usd);

    let cancel = Arc::new(AtomicBool::new(false));
    let slot = Arc::new(Mutex::new(AttemptSnapshot {
        phase: OpenrouterAuthPhase::Waiting,
        error: None,
    }));
    let generation = {
        let mut reg = REGISTRY
            .lock()
            .map_err(|_| "OpenRouter sign-in state unavailable".to_string())?;
        // Cancel any prior in-flight attempt for this home and bump generation so superseded attempts never store.
        let gen_slot = reg.home_gen.entry(home.to_path_buf()).or_insert(0);
        *gen_slot = gen_slot.saturating_add(1);
        let generation = *gen_slot;
        for prev in reg.attempts.values() {
            if prev.home == home {
                prev.cancel.store(true, Ordering::SeqCst);
            }
        }
        sweep_attempts(&mut reg.attempts);
        reg.attempts.insert(
            attempt_id.clone(),
            Attempt {
                home: home.to_path_buf(),
                cancel: cancel.clone(),
                state: slot.clone(),
                created: Instant::now(),
            },
        );
        generation
    };

    let ctx = ListenerCtx {
        home: home.to_path_buf(),
        generation,
        verifier: SecretBytes::new(verifier_str.into_bytes()),
        expected_state: SecretBytes::new(state_str.into_bytes()),
        cancel,
        slot,
        deadline: Instant::now() + timeout,
    };
    thread::spawn(move || {
        run_listener(ctx, listener);
    });
    Ok((attempt_id, auth_url))
}

pub(super) fn pkce_state(home: &Path, attempt_id: &str) -> Result<AttemptSnapshot, String> {
    let reg = REGISTRY
        .lock()
        .map_err(|_| "OpenRouter sign-in state unavailable".to_string())?;
    let Some(attempt) = reg.attempts.get(attempt_id).filter(|a| a.home == home) else {
        return Err("OpenRouter sign-in attempt not found".into());
    };
    let snap = attempt
        .state
        .lock()
        .map_err(|_| "OpenRouter sign-in state unavailable".to_string())?
        .clone();
    Ok(snap)
}

pub(super) fn cancel_pkce(home: &Path, attempt_id: &str) -> Result<AttemptSnapshot, String> {
    let reg = REGISTRY
        .lock()
        .map_err(|_| "OpenRouter sign-in state unavailable".to_string())?;
    let Some(attempt) = reg.attempts.get(attempt_id).filter(|a| a.home == home) else {
        return Err("OpenRouter sign-in attempt not found".into());
    };
    attempt.cancel.store(true, Ordering::SeqCst);
    let mut guard = attempt
        .state
        .lock()
        .map_err(|_| "OpenRouter sign-in state unavailable".to_string())?;
    if guard.phase != OpenrouterAuthPhase::Connected {
        guard.phase = OpenrouterAuthPhase::Cancelled;
        guard.error = None;
    }
    Ok(guard.clone())
}
