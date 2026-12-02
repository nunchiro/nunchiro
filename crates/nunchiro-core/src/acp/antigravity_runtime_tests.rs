use super::*;
use std::{
    io::{BufRead, BufReader, Write as IoWrite},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Minimal store-mode ZIP builder (pure Rust, no extra crate) supporting arbitrary entry names and Unix modes
/// (including `0o120777` symlink entries so tests can verify symlink rejection).
struct ZipEntry<'a> {
    name: &'a str,
    data: &'a [u8],
    mode: u32,
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn build_zip(entries: &[ZipEntry<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = out.len() as u32;
        let name = entry.name.as_bytes();
        let crc = crc32(entry.data);
        let len = entry.data.len() as u32;
        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: store
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name);
        out.extend_from_slice(entry.data);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&0x031eu16.to_le_bytes()); // Unix made-by
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&(entry.mode << 16).to_le_bytes()); // Unix mode
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn fake_runtime_script(name: &str, version: &str, with_logout: bool, with_oauth: bool) -> Vec<u8> {
    let logout = if with_logout {
        r#""auth":{"logout":{}}"#
    } else {
        ""
    };
    let methods = if with_oauth {
        r#"[{"id":"oauth-personal","name":"Google","type":"agent"}]"#
    } else {
        "[]"
    };
    format!(
        r#"#!/usr/bin/env python3
import json, os, sys
if "--version" in sys.argv[1:]:
    print("{version}")
    sys.exit(0)
if not os.environ.get("ANTIGRAVITY_HARNESS_PATH") or not os.environ.get("GEMINI_HOME"):
    sys.exit(2)
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("method") == "initialize":
        print(json.dumps({{
            "jsonrpc": "2.0",
            "id": msg["id"],
            "result": {{
                "protocolVersion": 1,
                "agentInfo": {{"name": "{name}", "version": "{version}"}},
                "agentCapabilities": {{{logout}}},
                "authMethods": {methods}
            }}
        }}), flush=True)
"#
    )
    .into_bytes()
}

fn valid_pair() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let server = fake_runtime_script("antigravity-acp", "1.4.1", true, true);
    let harness = b"#!/bin/sh\nexit 0\n".to_vec();
    let zip = build_zip(&[
        ZipEntry {
            name: SERVER_NAME,
            data: &server,
            mode: 0o100755,
        },
        ZipEntry {
            name: HARNESS_NAME,
            data: &harness,
            mode: 0o100755,
        },
    ]);
    (zip, server, harness)
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-agy-rt-{tag}-{}-{}",
        std::process::id(),
        store::new_id().unwrap()
    ));
    store::private_dir(&dir).unwrap();
    dir
}

#[derive(Default)]
struct TestHooks {
    cancelled: AtomicBool,
    group: Mutex<Option<i32>>,
    saw_progress: AtomicBool,
}

impl Hooks for TestHooks {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    fn set_group(&self, group: Option<i32>) {
        *self.group.lock().unwrap() = group;
    }
    fn progress(&self, done: Option<u64>, _total: Option<u64>, _text: &str) {
        if done.is_some() {
            self.saw_progress.store(true, Ordering::SeqCst);
        }
    }
}

fn serve_once(
    handler: impl Fn(String, &mut std::net::TcpStream) + Send + 'static,
) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            hits_clone.fetch_add(1, Ordering::SeqCst);
            let mut stream = stream;
            let mut req_line = String::new();
            {
                let mut reader = BufReader::new(&stream);
                let _ = reader.read_line(&mut req_line);
                let mut hdr = String::new();
                while reader.read_line(&mut hdr).is_ok_and(|n| n > 2) {
                    hdr.clear();
                }
            }
            let path = req_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_string();
            handler(path, &mut stream);
        }
    });
    (format!("http://127.0.0.1:{}/", addr.port()), hits)
}

fn send_200(stream: &mut std::net::TcpStream, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

#[test]
fn a_download_with_the_wrong_hash_or_size_installs_nothing() {
    let (zip, server, harness) = valid_pair();
    let zip_clone = zip.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_clone));

    // Wrong hash
    let home = temp_home("wrong-hash");
    let bad_hash = Asset {
        origin: origin.clone(),
        path: "runtime.zip".into(),
        sha256: "0".repeat(64),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let hooks = TestHooks::default();
    let out = install_with(&home, Some(bad_hash), Options::default(), &hooks);
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert!(config::load(&home).unwrap().is_empty());
    assert!(fs::read_dir(runtime_root(&home)).unwrap().next().is_none());
    let _ = fs::remove_dir_all(&home);

    // Wrong size (server sends fewer bytes than pinned)
    let home2 = temp_home("wrong-size");
    let bad_size = Asset {
        origin,
        path: "runtime.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: (zip.len() + 10) as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let out2 = install_with(&home2, Some(bad_size), Options::default(), &hooks);
    assert!(matches!(out2, Outcome::Failed(_)), "{out2:?}");
    assert!(config::load(&home2).unwrap().is_empty());
    assert!(fs::read_dir(runtime_root(&home2)).unwrap().next().is_none());
    let _ = fs::remove_dir_all(&home2);
}

#[test]
fn an_oversize_download_stops_at_the_pinned_size() {
    // Case 1: Content-Length larger than pin (curl --max-filesize refuses before writing)
    let big = vec![b'A'; 64 * 1024];
    let big_cl = big.clone();
    let (origin_cl, _) = serve_once(move |_, stream| send_200(stream, &big_cl));
    let home = temp_home("oversize-cl");
    let asset_cl = Asset {
        origin: origin_cl,
        path: "runtime.zip".into(),
        sha256: "a".repeat(64),
        archive_bytes: 1024,
        server_bytes: 100,
        harness_bytes: 100,
    };
    let hooks = TestHooks::default();
    let out = install_with(&home, Some(asset_cl), Options::default(), &hooks);
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert!(fs::read_dir(runtime_root(&home)).unwrap().next().is_none());
    let _ = fs::remove_dir_all(&home);

    // Case 2: Streaming response with no Content-Length exceeds pin and is stopped mid-stream
    let (origin_stream, _) = serve_once(move |_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        let chunk = vec![b'B'; 4096];
        for _ in 0..200 {
            if stream.write_all(&chunk).is_err() {
                break;
            }
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(20));
        }
    });
    let home2 = temp_home("oversize-stream");
    let asset_stream = Asset {
        origin: origin_stream,
        path: "runtime.zip".into(),
        sha256: "b".repeat(64),
        archive_bytes: 2048,
        server_bytes: 100,
        harness_bytes: 100,
    };
    let out2 = install_with(&home2, Some(asset_stream), Options::default(), &hooks);
    assert!(matches!(out2, Outcome::Failed(_)), "{out2:?}");
    assert!(fs::read_dir(runtime_root(&home2)).unwrap().next().is_none());
    let _ = fs::remove_dir_all(&home2);
}

#[test]
fn a_redirect_is_not_followed() {
    let target_hits = Arc::new(AtomicUsize::new(0));
    let target_hits_c = target_hits.clone();
    let (zip, server, harness) = valid_pair();
    let zip_c = zip.clone();
    let (origin, _) = serve_once(move |path, stream| {
        if path == "/redirect.zip" {
            let resp = "HTTP/1.1 302 Found\r\nLocation: /target.zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
        } else {
            target_hits_c.fetch_add(1, Ordering::SeqCst);
            send_200(stream, &zip_c);
        }
    });
    let home = temp_home("redirect");
    let asset = Asset {
        origin,
        path: "redirect.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let hooks = TestHooks::default();
    let out = install_with(&home, Some(asset), Options::default(), &hooks);
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(target_hits.load(Ordering::SeqCst), 0);
    assert!(config::load(&home).unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn an_archive_with_a_third_member_a_path_member_or_a_symlink_is_refused() {
    let (_, server, harness) = valid_pair();
    let cases: Vec<(&str, Vec<u8>, u64, u64)> = vec![
        (
            "third-member",
            build_zip(&[
                ZipEntry {
                    name: SERVER_NAME,
                    data: &server,
                    mode: 0o100755,
                },
                ZipEntry {
                    name: HARNESS_NAME,
                    data: &harness,
                    mode: 0o100755,
                },
                ZipEntry {
                    name: "extra.txt",
                    data: b"hi",
                    mode: 0o100644,
                },
            ]),
            server.len() as u64,
            harness.len() as u64,
        ),
        (
            "zip-slip",
            build_zip(&[
                ZipEntry {
                    name: "../x",
                    data: &server,
                    mode: 0o100755,
                },
                ZipEntry {
                    name: HARNESS_NAME,
                    data: &harness,
                    mode: 0o100755,
                },
            ]),
            server.len() as u64,
            harness.len() as u64,
        ),
        (
            "dir-member",
            build_zip(&[
                ZipEntry {
                    name: "dir/agy_acp_server.par",
                    data: &server,
                    mode: 0o100755,
                },
                ZipEntry {
                    name: HARNESS_NAME,
                    data: &harness,
                    mode: 0o100755,
                },
            ]),
            server.len() as u64,
            harness.len() as u64,
        ),
        (
            "symlink-member",
            build_zip(&[
                ZipEntry {
                    name: SERVER_NAME,
                    data: b"/etc/passwd",
                    mode: 0o120777,
                },
                ZipEntry {
                    name: HARNESS_NAME,
                    data: &harness,
                    mode: 0o100755,
                },
            ]),
            b"/etc/passwd".len() as u64,
            harness.len() as u64,
        ),
        (
            "member-larger-than-pin",
            build_zip(&[
                ZipEntry {
                    name: SERVER_NAME,
                    data: &server,
                    mode: 0o100755,
                },
                ZipEntry {
                    name: HARNESS_NAME,
                    data: &harness,
                    mode: 0o100755,
                },
            ]),
            (server.len() - 1) as u64,
            harness.len() as u64,
        ),
    ];

    for (label, zip, server_bytes, harness_bytes) in cases {
        let zip_c = zip.clone();
        let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_c));
        let home = temp_home(label);
        let asset = Asset {
            origin,
            path: "bad.zip".into(),
            sha256: sha256_hex(&zip),
            archive_bytes: zip.len() as u64,
            server_bytes,
            harness_bytes,
        };
        let hooks = TestHooks::default();
        let out = install_with(&home, Some(asset), Options::default(), &hooks);
        assert!(matches!(out, Outcome::Failed(_)), "{label}: {out:?}");
        assert!(config::load(&home).unwrap().is_empty(), "{label}");
        assert!(
            fs::read_dir(runtime_root(&home)).unwrap().next().is_none(),
            "{label}: leftover files"
        );
        let _ = fs::remove_dir_all(&home);
    }
}

#[test]
fn a_runtime_that_reports_another_name_or_version_is_not_activated() {
    let harness = b"#!/bin/sh\nexit 0\n".to_vec();
    let cases = [
        (
            "wrong-name",
            fake_runtime_script("other-acp", "1.4.1", true, true),
        ),
        (
            "wrong-version",
            fake_runtime_script("antigravity-acp", "9.9.9", true, true),
        ),
        (
            "no-logout",
            fake_runtime_script("antigravity-acp", "1.4.1", false, true),
        ),
        (
            "no-oauth",
            fake_runtime_script("antigravity-acp", "1.4.1", true, false),
        ),
    ];
    for (label, server) in cases {
        let zip = build_zip(&[
            ZipEntry {
                name: SERVER_NAME,
                data: &server,
                mode: 0o100755,
            },
            ZipEntry {
                name: HARNESS_NAME,
                data: &harness,
                mode: 0o100755,
            },
        ]);
        let zip_c = zip.clone();
        let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_c));
        let home = temp_home(label);
        let asset = Asset {
            origin,
            path: "rt.zip".into(),
            sha256: sha256_hex(&zip),
            archive_bytes: zip.len() as u64,
            server_bytes: server.len() as u64,
            harness_bytes: harness.len() as u64,
        };
        let hooks = TestHooks::default();
        let out = install_with(&home, Some(asset), Options::default(), &hooks);
        assert!(matches!(out, Outcome::Failed(_)), "{label}: {out:?}");
        assert!(config::load(&home).unwrap().is_empty(), "{label}");
        assert!(
            fs::read_dir(runtime_root(&home)).unwrap().next().is_none(),
            "{label}: runtime published despite failed verification"
        );
        let _ = fs::remove_dir_all(&home);
    }
}

#[test]
fn too_little_free_space_refuses_before_any_download() {
    let (zip, server, harness) = valid_pair();
    let zip_c = zip.clone();
    let (origin, hits) = serve_once(move |_, stream| send_200(stream, &zip_c));
    let home = temp_home("low-space");
    let asset = Asset {
        origin,
        path: "rt.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let need = required_free_bytes(&asset);
    let opts = Options {
        free_bytes: Some(need - 1),
        ..Options::default()
    };
    let hooks = TestHooks::default();
    let out = install_with(&home, Some(asset), opts, &hooks);
    assert!(
        matches!(out, Outcome::Failed(ref m) if m.contains("free disk space")),
        "{out:?}"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn cancel_kills_the_download_and_removes_staging() {
    let (origin, _) = serve_once(|_, stream| {
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(b"partial");
        let _ = stream.flush();
        thread::sleep(Duration::from_secs(30));
    });
    let home = temp_home("cancel");
    let asset = Asset {
        origin,
        path: "slow.zip".into(),
        sha256: "c".repeat(64),
        archive_bytes: 1_000_000,
        server_bytes: 100,
        harness_bytes: 100,
    };
    let hooks = Arc::new(TestHooks::default());
    let hooks_bg = hooks.clone();
    let home_bg = home.clone();
    let handle = thread::spawn(move || {
        install_with(&home_bg, Some(asset), Options::default(), hooks_bg.as_ref())
    });
    let started = Instant::now();
    while !hooks.saw_progress.load(Ordering::SeqCst) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "download never started"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let pgid = *hooks.group.lock().unwrap();
    assert!(pgid.is_some(), "curl process group recorded");
    hooks.cancelled.store(true, Ordering::SeqCst);
    let out = handle.join().unwrap();
    assert_eq!(out, Outcome::Cancelled);
    assert!(
        fs::read_dir(runtime_root(&home)).unwrap().next().is_none(),
        "staging dir must be removed on cancel"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_changed_or_missing_runtime_file_is_refused_at_start() {
    let (zip, server, harness) = valid_pair();
    let zip_c = zip.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_c));
    let home = temp_home("tamper");
    let asset = Asset {
        origin,
        path: "rt.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let hooks = TestHooks::default();
    assert_eq!(
        install_with(&home, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    let cmd = runtime_root(&home)
        .join(&asset.sha256)
        .join(SERVER_NAME)
        .display()
        .to_string();
    assert!(verify_command(&home, &cmd).is_ok());

    // Tamper size of harness
    let harness_path = runtime_root(&home).join(&asset.sha256).join(HARNESS_NAME);
    fs::write(&harness_path, b"changed").unwrap();
    assert_eq!(
        verify_command(&home, &cmd).unwrap_err(),
        "reinstall the Antigravity runtime"
    );

    // Restore harness, replace server with symlink
    fs::write(&harness_path, &harness).unwrap();
    fs::set_permissions(&harness_path, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(verify_command(&home, &cmd).is_ok());
    let server_path = runtime_root(&home).join(&asset.sha256).join(SERVER_NAME);
    fs::remove_file(&server_path).unwrap();
    assert_eq!(
        verify_command(&home, &cmd).unwrap_err(),
        "reinstall the Antigravity runtime"
    );
    std::os::unix::fs::symlink(&harness_path, &server_path).unwrap();
    assert_eq!(
        verify_command(&home, &cmd).unwrap_err(),
        "reinstall the Antigravity runtime"
    );

    // Non-runtime path is untouched
    assert!(verify_command(&home, "/usr/bin/agy").is_ok());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_failed_second_write_reuses_the_published_runtime_on_retry() {
    let (zip, server, harness) = valid_pair();
    let zip_c = zip.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_c));
    let home = temp_home("second-write");
    let asset = Asset {
        origin,
        path: "rt.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    // Make `agents.toml` unreadable (a directory) so `add::add` fails after `runtime/<sha256>` is published.
    fs::create_dir(home.join("agents.toml")).unwrap();
    let hooks = TestHooks::default();
    let out1 = install_with(&home, Some(asset.clone()), Options::default(), &hooks);
    assert!(matches!(out1, Outcome::Failed(_)), "{out1:?}");
    let target = runtime_root(&home).join(&asset.sha256);
    assert!(validate_dir(&target, Some(&asset)).is_ok());
    let ino_before = std::os::unix::fs::MetadataExt::ino(&fs::symlink_metadata(&target).unwrap());

    // Fix agents.toml and retry: existing published runtime is validated and reused, never overwritten.
    fs::remove_dir(home.join("agents.toml")).unwrap();
    let out2 = install_with(&home, Some(asset.clone()), Options::default(), &hooks);
    assert_eq!(out2, Outcome::Installed);
    let ino_after = std::os::unix::fs::MetadataExt::ino(&fs::symlink_metadata(&target).unwrap());
    assert_eq!(
        ino_before, ino_after,
        "published runtime must be reused, not overwritten"
    );
    let entries = config::load(&home).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, antigravity::NAME);
    assert_eq!(
        entries[0].command,
        fs::canonicalize(&target)
            .unwrap()
            .join(SERVER_NAME)
            .display()
            .to_string()
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_damaged_runtime_can_be_reinstalled_without_revoking_approval() {
    let (zip, server, harness) = valid_pair();
    let zip_c = zip.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_c));
    let home = temp_home("repair");
    let asset = Asset {
        origin,
        path: "rt.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let hooks = TestHooks::default();
    assert_eq!(
        install_with(&home, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );

    // Approve the installed antigravity entry (as the owner does in the approval sheet).
    let view = crate::approval::agent_status(&home, antigravity::NAME).unwrap();
    let granted = crate::approval::grant_agent(&home, antigravity::NAME, &view.hash).unwrap();
    assert_eq!(granted.state, crate::approval::State::Approved);

    // Damage a file inside runtime/<sha256>/: start must refuse and tell the owner to reinstall.
    let target = runtime_root(&home).join(&asset.sha256);
    let server_path = target.join(SERVER_NAME);
    let cmd = server_path.display().to_string();
    fs::write(&server_path, b"corrupted").unwrap();
    assert_eq!(
        verify_command(&home, &cmd).unwrap_err(),
        "reinstall the Antigravity runtime"
    );

    // Reinstalling replaces the damaged folder via staging, restores validity, and keeps approval.
    assert_eq!(
        install_with(&home, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    assert!(verify_command(&home, &cmd).is_ok());
    assert_eq!(fs::read(&server_path).unwrap(), server);
    assert_eq!(
        crate::approval::agent_status(&home, antigravity::NAME)
            .unwrap()
            .state,
        crate::approval::State::Approved
    );
    let staging_left = fs::read_dir(runtime_root(&home))
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| e.file_name().to_string_lossy().starts_with(".install-"));
    assert!(!staging_left, "staging folder must be cleaned up");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn installed_info_canonicalizes_symlinked_home() {
    let (zip, server, harness) = valid_pair();
    let zip_c = zip.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &zip_c));
    let home = temp_home("canon-home");
    let link = home.with_file_name(format!(
        "{}-link",
        home.file_name().unwrap().to_string_lossy()
    ));
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&home, &link).unwrap();
    let asset = Asset {
        origin,
        path: "rt.zip".into(),
        sha256: sha256_hex(&zip),
        archive_bytes: zip.len() as u64,
        server_bytes: server.len() as u64,
        harness_bytes: harness.len() as u64,
    };
    let hooks = TestHooks::default();
    assert_eq!(
        install_with(&link, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    let entries = config::load(&home).unwrap();
    let expected = fs::canonicalize(&home)
        .unwrap()
        .join("providers")
        .join(antigravity::NAME)
        .join("runtime")
        .join(&asset.sha256)
        .join(SERVER_NAME)
        .display()
        .to_string();
    assert_eq!(entries[0].command, expected);
    assert_eq!(
        installed_info_for(&link, Some(&asset)),
        Some((expected, VERSION.into()))
    );
    let _ = fs::remove_file(&link);
    let _ = fs::remove_dir_all(&home);
}
