//! The triggers' webhook address (docs/triggers.md): `POST http://127.0.0.1:<port>/hooks/<name>`, bound to loopback
//! only and open only while a webhook trigger is on (the listener is checked every second and dropped when none is).
//! A request is taken only with the trigger's secret: GitHub's `X-Hub-Signature-256` (HMAC-SHA256 of the raw body),
//! Slack's `X-Slack-Signature` (of `v0:<timestamp>:<body>`, within `SLACK_WINDOW_SECS`), Linear's `Linear-Signature`
//! (of the body, whose `webhookTimestamp` is within `LINEAR_WINDOW_MS`) or `X-Nunchiro-Secret`. A trigger with its
//! provider set takes only that provider's header (`accepted`), so one provider's signed bytes never pass as another's. A
//! signed Slack URL check (`"type": "url_verification"`) is answered 200 with its challenge and starts nothing. Answers: 202 and no body; 401 for a wrong or missing secret (one log line); 404 for no such
//! trigger; 405 for anything but POST; 413 past `BODY_MAX`. A service on the internet reaches it only through the
//! user's own tunnel; Nunchiro runs no server elsewhere.
use super::triggers::Provider;
use crate::sessions::Sessions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The default port; settings.json `triggers_port` moves it.
pub const PORT: u16 = 47800;
pub const BODY_MAX: usize = 256 * 1024;
const HEAD_MAX: usize = 16 * 1024;
/// Requests read at once; a connection past it is closed unanswered.
const LIVE_MAX: usize = 8;
/// One request, head and body, is read within this or dropped.
const REQUEST_DEADLINE: Duration = Duration::from_secs(10);
/// How long a refused request's unread rest is read away before the close (`refuse`).
const LINGER: Duration = Duration::from_secs(1);
/// Slack's replay window: a request whose signed timestamp is further from now is refused (docs.slack.dev).
const SLACK_WINDOW_SECS: u64 = 300;
/// Linear's replay window: a body whose `webhookTimestamp` (unix ms) is further from now is refused (Linear's docs).
const LINEAR_WINDOW_MS: u64 = 60_000;
static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn port(home: &Path) -> u16 {
    crate::store::read_settings(&home.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["triggers_port"].as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(PORT)
}

/// The listener's own thread: bound while a webhook trigger is on, closed when none is.
pub(crate) fn spawn(
    registry: Arc<Mutex<Sessions>>,
    stopping: Arc<AtomicBool>,
    home: PathBuf,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("webhook".into())
        .spawn(move || {
            let mut open: Option<TcpListener> = None;
            let mut cache = None;
            while !stopping.load(Ordering::SeqCst) {
                let saves = super::triggers::saves();
                let wanted =
                    super::triggers::on_cached(&home, super::triggers::Source::Webhook, &mut cache);
                match (&open, wanted) {
                    (None, true) => match TcpListener::bind(("127.0.0.1", port(&home))) {
                        Ok(l) => {
                            let _ = l.set_nonblocking(true);
                            open = Some(l);
                        }
                        Err(e) => eprintln!("webhook: port {}: {e}", port(&home)),
                    },
                    (Some(_), false) => open = None,
                    _ => {}
                }
                if !wanted {
                    super::triggers::wait_saved(&stopping, saves);
                    continue;
                }
                // Accept for about a second, then look at the triggers again. The wait is on the listener (or a plain
                // sleep when the port would not bind), not a 50 ms retry.
                let until = std::time::Instant::now() + Duration::from_secs(1);
                loop {
                    let left = until.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    let Some(l) = &open else {
                        std::thread::sleep(left);
                        break;
                    };
                    match l.accept() {
                        Ok((stream, _)) => {
                            // At most LIVE_MAX requests are read at once: idle connections cannot pile up threads.
                            if LIVE.fetch_add(1, Ordering::SeqCst) >= LIVE_MAX {
                                LIVE.fetch_sub(1, Ordering::SeqCst);
                                drop(stream);
                                continue;
                            }
                            let (registry, stopping, home) =
                                (registry.clone(), stopping.clone(), home.clone());
                            std::thread::spawn(move || {
                                serve(stream, &registry, &stopping, &home);
                                LIVE.fetch_sub(1, Ordering::SeqCst);
                            });
                        }
                        // Nothing waiting: sleep on the listener until a connect or the second is up.
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            crate::server::wait_readable(
                                &[std::os::fd::AsRawFd::as_raw_fd(l)],
                                left,
                            )
                        }
                        // A failed accept (out of files) leaves the listener readable: no spin on it.
                        Err(_) => std::thread::sleep(Duration::from_millis(50)),
                    }
                }
            }
        })
}

/// A stream whose every read stops at one deadline.
struct Deadline<'a> {
    stream: &'a TcpStream,
    until: std::time::Instant,
}
impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self
            .until
            .saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        let mut s = self.stream;
        s.read(buf)
    }
}

fn answer(s: &TcpStream, status: &str) {
    answer_text(s, status, "");
}
fn answer_text(mut s: &TcpStream, status: &str, text: &str) {
    let kind = if text.is_empty() {
        ""
    } else {
        "Content-Type: text/plain\r\n"
    };
    // One write: `write!` on the stream sends each piece on its own, and the system holds the later small pieces back.
    let _ = s.write_all(
        format!(
            "HTTP/1.1 {status}\r\n{kind}Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        )
        .as_bytes(),
    );
}
/// An answer given before the body is read. A close with the body still unread sends a reset, which drops the part
/// of the answer not yet sent (the sender read only "HTTP/1.1 "); so the answer ends with a FIN and what is still
/// coming is read away (at most `BODY_MAX`, for at most `LINGER`) before the close.
fn refuse(s: &TcpStream, status: &str) {
    answer(s, status);
    let _ = s.shutdown(std::net::Shutdown::Write);
    let rest = Deadline {
        stream: s,
        until: std::time::Instant::now() + LINGER,
    };
    let _ = std::io::copy(&mut rest.take(BODY_MAX as u64), &mut std::io::sink());
}

fn serve(stream: TcpStream, registry: &Mutex<Sessions>, stopping: &AtomicBool, home: &Path) {
    let _ = stream.set_nonblocking(false);
    // One deadline for the whole request: every read, however small, gets only what is left of it, so a sender that
    // drips a byte at a time is closed when it runs out.
    let mut reader = BufReader::new(Deadline {
        stream: &stream,
        until: std::time::Instant::now() + REQUEST_DEADLINE,
    });
    let mut head = vec![];
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            Ok(n) if head.iter().map(String::len).sum::<usize>() + n > HEAD_MAX => {
                return refuse(&stream, "431 Request Header Fields Too Large");
            }
            Ok(_) => head.push(line.trim_end().to_string()),
        }
    }
    let Some(request) = head.first() else { return };
    let mut words = request.split_whitespace();
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let header = |name: &str| {
        head.iter().skip(1).find_map(|h| {
            let (k, v) = h.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    };
    let Some(name) = path
        .strip_prefix("/hooks/")
        .filter(|n| crate::approval::valid_name(n))
    else {
        return refuse(&stream, "404 Not Found");
    };
    if method != "POST" {
        return refuse(&stream, "405 Method Not Allowed");
    }
    let Some((secret, provider)) = super::triggers::secret(home, name) else {
        return refuse(&stream, "404 Not Found");
    };
    let length = header("content-length")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(0);
    if length > BODY_MAX {
        return refuse(&stream, "413 Payload Too Large");
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return answer(&stream, "400 Bad Request");
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let slack = match provider {
        Some(p) => p == Provider::Slack,
        None => header("x-slack-signature").is_some(),
    };
    if !accepted(provider, &secret, &body, &header, now) {
        eprintln!("webhook: trigger {name}: a request without its secret was refused");
        return answer(&stream, "401 Unauthorized");
    }
    // Slack checks the address once, when it is set in the app, and wants its challenge back.
    if slack
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body)
        && v["type"] == "url_verification"
    {
        return answer_text(
            &stream,
            "200 OK",
            v["challenge"].as_str().unwrap_or_default(),
        );
    }
    // The caller learns only that it was taken; the start or the card follows off this request.
    answer(&stream, "202 Accepted");
    let payload = String::from_utf8_lossy(&body).into_owned();
    if let Err(e) = super::triggers::fire(
        registry,
        stopping,
        home,
        name,
        super::triggers::Source::Webhook,
        &payload,
    ) {
        eprintln!("webhook: trigger {name}: {e}");
    }
}

/// Whether a request carries the trigger's secret as its provider signs it. With no provider (a trigger made before
/// providers) any provider's header is taken, but GitHub's raw-body signature is refused over another provider's
/// signed bytes (`foreign`), so a captured Linear delivery or Slack's signed string cannot be sent again under it.
fn accepted(
    provider: Option<Provider>,
    secret: &str,
    body: &[u8],
    header: &dyn Fn(&str) -> Option<String>,
    now: Duration,
) -> bool {
    let ms = now.as_millis() as u64;
    let github = || signed(secret, body, header("x-hub-signature-256"), None);
    let slack = || slack_signed(secret, body, header, now.as_secs());
    let linear = || linear_signed(secret, body, header("linear-signature").as_deref(), ms);
    let plain = || signed(secret, body, None, header("x-nunchiro-secret"));
    match provider {
        Some(Provider::Github) => github(),
        Some(Provider::Slack) => slack(),
        Some(Provider::Linear) => linear(),
        Some(Provider::Plain) => plain(),
        None if header("x-slack-signature").is_some() => slack(),
        None if header("linear-signature").is_some() => linear(),
        None if header("x-hub-signature-256").is_some() => github() && !foreign(body, ms),
        None => plain(),
    }
}
/// Another provider's signed bytes: Slack's `v0:<digits>:` string, or a body whose top-level `webhookTimestamp`
/// (Linear's) is not within `LINEAR_WINDOW_MS` of `now_ms`.
fn foreign(body: &[u8], now_ms: u64) -> bool {
    let slack = body.strip_prefix(b"v0:").is_some_and(|rest| {
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        digits > 0 && rest.get(digits) == Some(&b':')
    });
    // A body serde_json refuses (a lone UTF-16 surrogate escape, which JavaScript writes) cannot be read for its
    // timestamp, so naming the field at all makes it foreign: failing open would let that delivery be sent forever.
    let stale = match serde_json::from_slice::<serde_json::Value>(body) {
        Ok(v) => v.get("webhookTimestamp").is_some_and(|t| {
            t.as_u64()
                .is_none_or(|at| now_ms.abs_diff(at) > LINEAR_WINDOW_MS)
        }),
        Err(_) => body.windows(16).any(|w| w == b"webhookTimestamp"),
    };
    slack || stale
}
/// The hex HMAC-SHA256 of `msg` under `secret`, as every provider's signature spells it.
fn hex_mac(secret: &str, msg: &[u8]) -> String {
    super::hmac(secret.as_bytes(), msg)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// GitHub's signature (`sha256=<hex HMAC of the body>`) or the shared secret itself, compared in constant time.
pub(crate) fn signed(
    secret: &str,
    body: &[u8],
    github: Option<String>,
    plain: Option<String>,
) -> bool {
    if let Some(sig) = github {
        return super::same(&sig, &format!("sha256={}", hex_mac(secret, body)));
    }
    plain.is_some_and(|p| super::same(&p, secret))
}

/// Slack's signature: `v0=` and the hex HMAC-SHA256 of `v0:<X-Slack-Request-Timestamp>:<raw body>`, its timestamp
/// within `SLACK_WINDOW_SECS` of `now`, so a captured request cannot be sent again later.
fn slack_signed(
    secret: &str,
    body: &[u8],
    header: &dyn Fn(&str) -> Option<String>,
    now: u64,
) -> bool {
    let (Some(sig), Some(ts)) = (
        header("x-slack-signature"),
        header("x-slack-request-timestamp").and_then(|t| t.parse::<u64>().ok()),
    ) else {
        return false;
    };
    if now.abs_diff(ts) > SLACK_WINDOW_SECS {
        return false;
    }
    let mut signed = format!("v0:{ts}:").into_bytes();
    signed.extend_from_slice(body);
    super::same(&sig, &format!("v0={}", hex_mac(secret, &signed)))
}

/// Linear's signature: the hex HMAC-SHA256 of the raw body, and the body's own `webhookTimestamp` (unix ms, covered
/// by the signature) within `LINEAR_WINDOW_MS` of `now_ms`. That stops a replay under this header only; under GitHub's
/// header it is `accepted` that stops one (the provider set, or `foreign`).
fn linear_signed(secret: &str, body: &[u8], sig: Option<&str>, now_ms: u64) -> bool {
    let Some(sig) = sig else { return false };
    if !super::same(&sig.to_ascii_lowercase(), &hex_mac(secret, body)) {
        return false;
    }
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["webhookTimestamp"].as_u64())
        .is_some_and(|at| now_ms.abs_diff(at) <= LINEAR_WINDOW_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_signature_or_the_secret_is_needed() {
        let secret = "s3cret-s3cret-s3cret";
        let body = br#"{"action":"completed"}"#;
        let mac: String = crate::schedule::hmac(secret.as_bytes(), body)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(signed(secret, body, Some(format!("sha256={mac}")), None));
        assert!(!signed(secret, body, Some("sha256=00".into()), None));
        assert!(!signed(
            secret,
            b"changed",
            Some(format!("sha256={mac}")),
            None
        ));
        assert!(signed(secret, body, None, Some(secret.into())));
        assert!(!signed(secret, body, None, Some("wrong".into())));
        assert!(!signed(secret, body, None, None));
    }

    /// Slack's signature (docs.slack.dev, verifying requests): `v0=` and the hex HMAC-SHA256 of
    /// `v0:<X-Slack-Request-Timestamp>:<raw body>`, refused more than five minutes from now. The fixture was signed
    /// with openssl, as Slack signs.
    #[test]
    fn a_slack_signature_is_checked_with_its_timestamp() {
        let secret = "slack-signing-secret-fixture-0001";
        let body =
            br#"{"type":"event_callback","event":{"type":"app_mention","text":"fix the build"}}"#;
        let sig = "v0=a28da3d2d2822da39613072583f9a3172620fe7e966c859ed4a33c86431cc380";
        let ts = 1_531_420_618;
        let headers = |sig: &'static str, ts: &'static str| {
            move |h: &str| match h {
                "x-slack-signature" => Some(sig.to_string()),
                "x-slack-request-timestamp" => Some(ts.to_string()),
                _ => None,
            }
        };
        let good = headers(sig, "1531420618");
        assert!(slack_signed(secret, body, &good, ts));
        assert!(slack_signed(secret, body, &good, ts + 300));
        // Older or newer than five minutes: a replay.
        assert!(!slack_signed(secret, body, &good, ts + 301));
        assert!(!slack_signed(secret, body, &good, ts - 301));
        // Another body, another secret, a timestamp that is not the signed one, or none.
        assert!(!slack_signed(secret, b"{}", &good, ts));
        assert!(!slack_signed("another-secret-of-length", body, &good, ts));
        assert!(!slack_signed(secret, body, &headers(sig, "1531420619"), ts));
        assert!(!slack_signed(secret, body, &headers(sig, "soon"), ts));
        assert!(!slack_signed(secret, body, &|_: &str| None, ts));
    }

    /// Linear's signature (linear.app/developers/webhooks): the hex HMAC-SHA256 of the raw body in `Linear-Signature`,
    /// and the body's `webhookTimestamp` (unix ms) within a minute of now. The fixture was signed with openssl.
    #[test]
    fn a_linear_signature_is_checked_with_the_bodys_timestamp() {
        let secret = "lin_wh_fixture_secret_0001";
        let body = br#"{"action":"create","type":"Issue","data":{"title":"Fix the build"},"webhookTimestamp":1764300000000}"#;
        let sig = "a098a1a8fbb45a8b2163a8e6dd7d68f3f1dc8ab005221b723dd26c43200b62d6";
        let at = 1_764_300_000_000;
        assert!(linear_signed(secret, body, Some(sig), at));
        assert!(linear_signed(secret, body, Some(sig), at + 60_000));
        assert!(linear_signed(secret, body, Some(sig), at - 60_000));
        // More than a minute off: a replay.
        assert!(!linear_signed(secret, body, Some(sig), at + 60_001));
        // Another body, another secret, a wrong or missing signature, a body with no timestamp.
        assert!(!linear_signed(secret, b"{}", Some(sig), at));
        assert!(!linear_signed(
            "another-secret-of-length",
            body,
            Some(sig),
            at
        ));
        assert!(!linear_signed(secret, body, Some("00"), at));
        assert!(!linear_signed(secret, body, None, at));
        let untimed = br#"{"action":"create"}"#;
        assert!(!linear_signed(
            secret,
            untimed,
            Some(&hex_mac(secret, untimed)),
            at
        ));
    }

    /// A signature made for one provider never passes as another's (a captured delivery sent again under GitHub's
    /// header). A trigger with its provider set takes only that provider's header; one without (made before
    /// `--provider`) takes GitHub's header only over a body that is no other provider's signed bytes.
    #[test]
    fn a_signature_never_crosses_providers() {
        use crate::schedule::triggers::Provider;
        let secret = "shared-signing-secret-fixture-01";
        let now = Duration::from_secs(1_764_300_000);
        let ms = now.as_millis() as u64;
        let hub = |body: &[u8]| format!("sha256={}", hex_mac(secret, body));
        let with = |pairs: Vec<(&'static str, String)>| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.clone())
            }
        };
        let old_linear = format!(
            r#"{{"action":"create","webhookTimestamp":{}}}"#,
            ms - 600_000
        );
        let fresh_linear = format!(r#"{{"action":"create","webhookTimestamp":{ms}}}"#);
        let slack_string = format!(r#"v0:{}:{{"type":"event_callback"}}"#, now.as_secs());
        let github_body = br#"{"action":"completed"}"#;
        let under_hub = |b: &[u8]| with(vec![("x-hub-signature-256", hub(b))]);
        // A Linear body serde_json cannot read (a lone surrogate escape) is still Linear's, whatever its timestamp.
        let odd_linear = format!(
            r#"{{"title":"\ud83d","webhookTimestamp":{}}}"#,
            ms - 600_000
        );
        assert!(serde_json::from_slice::<serde_json::Value>(odd_linear.as_bytes()).is_err());
        assert!(!accepted(
            None,
            secret,
            odd_linear.as_bytes(),
            &under_hub(odd_linear.as_bytes()),
            now
        ));
        // No provider: the old Linear delivery and Slack's signed string are refused under GitHub's header; a plain
        // GitHub delivery and a fresh one still pass.
        assert!(!accepted(
            None,
            secret,
            old_linear.as_bytes(),
            &under_hub(old_linear.as_bytes()),
            now
        ));
        assert!(!accepted(
            None,
            secret,
            slack_string.as_bytes(),
            &under_hub(slack_string.as_bytes()),
            now
        ));
        assert!(accepted(
            None,
            secret,
            github_body,
            &under_hub(github_body),
            now
        ));
        assert!(accepted(
            None,
            secret,
            fresh_linear.as_bytes(),
            &under_hub(fresh_linear.as_bytes()),
            now
        ));
        // Linear's own header, fresh, still passes for no provider and for Linear.
        let lin = with(vec![(
            "linear-signature",
            hex_mac(secret, fresh_linear.as_bytes()),
        )]);
        assert!(accepted(None, secret, fresh_linear.as_bytes(), &lin, now));
        assert!(accepted(
            Some(Provider::Linear),
            secret,
            fresh_linear.as_bytes(),
            &lin,
            now
        ));
        // Set: only that provider's header counts, even over a fresh body.
        assert!(!accepted(
            Some(Provider::Linear),
            secret,
            fresh_linear.as_bytes(),
            &under_hub(fresh_linear.as_bytes()),
            now
        ));
        assert!(!accepted(
            Some(Provider::Slack),
            secret,
            slack_string.as_bytes(),
            &under_hub(slack_string.as_bytes()),
            now
        ));
        assert!(!accepted(
            Some(Provider::Github),
            secret,
            fresh_linear.as_bytes(),
            &lin,
            now
        ));
        assert!(accepted(
            Some(Provider::Github),
            secret,
            github_body,
            &under_hub(github_body),
            now
        ));
        let plain = with(vec![("x-nunchiro-secret", secret.to_string())]);
        assert!(accepted(
            Some(Provider::Plain),
            secret,
            github_body,
            &plain,
            now
        ));
        assert!(!accepted(
            Some(Provider::Github),
            secret,
            github_body,
            &plain,
            now
        ));
        assert!(!accepted(
            Some(Provider::Plain),
            secret,
            github_body,
            &under_hub(github_body),
            now
        ));
    }
}
