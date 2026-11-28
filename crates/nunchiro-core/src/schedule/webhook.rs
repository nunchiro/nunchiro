//! The triggers' webhook address (docs/triggers.md): `POST http://127.0.0.1:<port>/hooks/<name>`, bound to loopback
//! only and open only while a webhook trigger is on (the listener is checked every second and dropped when none is).
//! A request is taken only with the trigger's secret: GitHub's `X-Hub-Signature-256` (HMAC-SHA256 of the raw body),
//! Slack's `X-Slack-Signature` (of `v0:<timestamp>:<body>`, within `SLACK_WINDOW_SECS`), Linear's `Linear-Signature`
//! (of the body, whose `webhookTimestamp` is within `LINEAR_WINDOW_MS`) or `X-Nunchiro-Secret`. A
//! signed Slack URL check (`"type": "url_verification"`) is answered 200 with its challenge and starts nothing. Answers: 202 and no body; 401 for a wrong or missing secret (one log line); 404 for no such
//! trigger; 405 for anything but POST; 413 past `BODY_MAX`. A service on the internet reaches it only through the
//! user's own tunnel; Nunchiro runs no server elsewhere.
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
            while !stopping.load(Ordering::SeqCst) {
                let wanted = super::triggers::webhook_on(&home);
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
                // Accept for about a second, then look at the triggers again.
                for _ in 0..20 {
                    if let Some(l) = &open
                        && let Ok((stream, _)) = l.accept()
                    {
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
                        continue;
                    }
                    std::thread::sleep(Duration::from_millis(50));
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
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\n{kind}Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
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
                return answer(&stream, "431 Request Header Fields Too Large");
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
        return answer(&stream, "404 Not Found");
    };
    if method != "POST" {
        return answer(&stream, "405 Method Not Allowed");
    }
    let Some(secret) = super::triggers::secret(home, name) else {
        return answer(&stream, "404 Not Found");
    };
    let length = header("content-length")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(0);
    if length > BODY_MAX {
        return answer(&stream, "413 Payload Too Large");
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return answer(&stream, "400 Bad Request");
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let slack = header("x-slack-signature").is_some();
    let ok = if slack {
        slack_signed(&secret, &body, &header, now.as_secs())
    } else if let Some(sig) = header("linear-signature") {
        linear_signed(&secret, &body, Some(sig), now.as_millis() as u64)
    } else {
        signed(
            &secret,
            &body,
            header("x-hub-signature-256"),
            header("x-nunchiro-secret"),
        )
    };
    if !ok {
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

/// GitHub's signature (`sha256=<hex HMAC of the body>`) or the shared secret itself, compared in constant time.
pub(crate) fn signed(
    secret: &str,
    body: &[u8],
    github: Option<String>,
    plain: Option<String>,
) -> bool {
    if let Some(sig) = github {
        let mac: String = super::hmac(secret.as_bytes(), body)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        return super::same(&sig, &format!("sha256={mac}"));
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
    let mac: String = super::hmac(secret.as_bytes(), &signed)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    super::same(&sig, &format!("v0={mac}"))
}

/// Linear's signature: the hex HMAC-SHA256 of the raw body, and the body's own `webhookTimestamp` (unix ms, covered
/// by the signature) within `LINEAR_WINDOW_MS` of `now_ms`, so a captured request cannot be sent again later.
fn linear_signed(secret: &str, body: &[u8], sig: Option<String>, now_ms: u64) -> bool {
    let Some(sig) = sig else { return false };
    let mac: String = super::hmac(secret.as_bytes(), body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !super::same(&sig.to_ascii_lowercase(), &mac) {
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
        assert!(linear_signed(secret, body, Some(sig.into()), at));
        assert!(linear_signed(secret, body, Some(sig.into()), at + 60_000));
        assert!(linear_signed(secret, body, Some(sig.into()), at - 60_000));
        // More than a minute off: a replay.
        assert!(!linear_signed(secret, body, Some(sig.into()), at + 60_001));
        // Another body, another secret, a wrong or missing signature, a body with no timestamp.
        assert!(!linear_signed(secret, b"{}", Some(sig.into()), at));
        assert!(!linear_signed(
            "another-secret-of-length",
            body,
            Some(sig.into()),
            at
        ));
        assert!(!linear_signed(secret, body, Some("00".into()), at));
        assert!(!linear_signed(secret, body, None, at));
        let untimed = br#"{"action":"create"}"#;
        let mac: String = crate::schedule::hmac(secret.as_bytes(), untimed)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(!linear_signed(secret, untimed, Some(mac), at));
    }
}
