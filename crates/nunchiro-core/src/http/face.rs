//! Safe HTTP serving of verified bot portrait sidecars (`/face/<bot-id>-<sha16>.png`)
//! and staged offer previews (`/face/offer-<stage-id>-<sha16>.png`, Mac window listener only).
use std::{
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    time::{Duration, Instant},
};

const MAX_HEAD: usize = 8 << 10;
const FACE_CSP: &str = "default-src 'none'; sandbox";

fn parse_face_path(path: &str) -> Option<(&str, &str)> {
    if path.contains(['?', '#', '%', '\\', '\0']) || path.contains("..") {
        return None;
    }
    let rest = path.strip_prefix("/face/")?.strip_suffix(".png")?;
    if rest.contains('/') {
        return None;
    }
    rest.rsplit_once('-')
}

/// Resolves ONLY committed bot portraits (`/face/<bot-id>-<sha16>.png`); never serves offers.
pub(crate) fn resolve_bot(home: &Path, path: &str) -> Option<Vec<u8>> {
    let (left, sha16) = parse_face_path(path)?;
    if left.starts_with("offer-") {
        return None;
    }
    crate::team::face::read_png_checked(home, left, sha16)
}

/// Resolves `/face/<bot-id>-<sha16>.png` or `/face/offer-<stage-id>-<sha16>.png` strictly.
pub(crate) fn resolve(home: &Path, path: &str) -> Option<Vec<u8>> {
    let (left, sha16) = parse_face_path(path)?;
    if let Some(stage_id) = left.strip_prefix("offer-") {
        crate::team::face::read_staged_png_checked(home, stage_id, sha16)
    } else {
        crate::team::face::read_png_checked(home, left, sha16)
    }
}

fn read_head(stream: &mut TcpStream, deadline: Instant) -> Option<String> {
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 256];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        let n = stream.read(&mut byte).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&byte[..n]);
        if buf.len() > MAX_HEAD {
            return None;
        }
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return String::from_utf8(buf[..end].to_vec()).ok();
        }
    }
}

fn write_resp(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8], cache: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: {FACE_CSP}\r\nCache-Control: {cache}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

/// Handles `GET /face/...` on the window listener without touching WebSocket connections.
/// Returns `Some(Ok(()))` when handled, or `None` when the socket is not a `/face/` GET.
/// Calls `read_done()` only after the complete HTTP request head has been read.
pub(crate) fn try_serve_window(
    stream: &mut TcpStream,
    port: u16,
    origins: &[String],
    home: &Path,
    read_done: &dyn Fn(),
) -> Option<Result<(), String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut prefix = [0u8; 10];
    let n = stream.peek(&mut prefix).ok()?;
    if n < 10 || &prefix[..10] != b"GET /face/" {
        return None;
    }
    let _ = stream.set_write_timeout(Some(super::WRITE_TIMEOUT));
    let Some(head) = read_head(stream, Instant::now() + super::HANDSHAKE_DEADLINE) else {
        write_resp(
            stream,
            "400 Bad Request",
            "text/plain; charset=utf-8",
            b"bad request",
            "no-store",
        );
        return Some(Ok(()));
    };
    read_done();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?;
    let path = first.next()?;
    let mut host: Option<String> = None;
    let mut origin: Option<String> = None;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim().to_string();
        if k == "host" {
            if host.is_some() {
                write_resp(
                    stream,
                    "403 Forbidden",
                    "text/plain; charset=utf-8",
                    b"host not allowed",
                    "no-store",
                );
                return Some(Ok(()));
            }
            host = Some(v);
        } else if k == "origin" {
            origin = Some(v);
        }
    }
    let host_ok = host
        .as_deref()
        .is_some_and(|h| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}"));
    let origin_ok = origin
        .as_deref()
        .is_none_or(|o| origins.iter().any(|a| a == o));
    if method != "GET" || !host_ok || !origin_ok {
        write_resp(
            stream,
            "403 Forbidden",
            "text/plain; charset=utf-8",
            b"forbidden",
            "no-store",
        );
        return Some(Ok(()));
    }
    match resolve(home, path) {
        Some(png) => write_resp(
            stream,
            "200 OK",
            "image/png",
            &png,
            "private, max-age=31536000, immutable",
        ),
        None => write_resp(
            stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            b"not found",
            "no-store",
        ),
    }
    Some(Ok(()))
}
