use super::*;
use std::{
    io::{BufRead, BufReader, Write as IoWrite},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// One ustar member: `kind` is the type flag (`b'0'` file, `b'1'` hard link, `b'2'` symbolic link, `b'5'` folder).
struct Member<'a> {
    name: &'a str,
    data: &'a [u8],
    kind: u8,
    link: &'a str,
}

fn file<'a>(name: &'a str, data: &'a [u8]) -> Member<'a> {
    Member {
        name,
        data,
        kind: b'0',
        link: "",
    }
}

fn octal(field: &mut [u8], value: u64) {
    let text = format!("{value:0width$o}\0", width = field.len() - 1);
    field.copy_from_slice(text.as_bytes());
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

/// A `.tar.gz` built here (ustar headers, gzip with stored deflate blocks), so a test can name any member it likes.
fn tar_gz(members: &[Member<'_>]) -> Vec<u8> {
    let mut tar = Vec::new();
    for m in members {
        let mut head = [0u8; 512];
        head[..m.name.len()].copy_from_slice(m.name.as_bytes());
        octal(&mut head[100..108], 0o755);
        octal(&mut head[108..116], 0);
        octal(&mut head[116..124], 0);
        octal(&mut head[124..136], m.data.len() as u64);
        octal(&mut head[136..148], 1_765_000_000);
        head[148..156].fill(b' ');
        head[156] = m.kind;
        head[157..157 + m.link.len()].copy_from_slice(m.link.as_bytes());
        head[257..263].copy_from_slice(b"ustar\0");
        head[263..265].copy_from_slice(b"00");
        let sum: u32 = head.iter().map(|&b| u32::from(b)).sum();
        head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        tar.extend_from_slice(&head);
        tar.extend_from_slice(m.data);
        tar.resize(tar.len().next_multiple_of(512), 0);
    }
    tar.extend_from_slice(&[0u8; 1024]);
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    let blocks: Vec<_> = tar.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        out.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&crc32(&tar).to_le_bytes());
    out.extend_from_slice(&(tar.len() as u32).to_le_bytes());
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A fake runtime: it answers `initialize` only when started as `acp --gemini-dir <dir> --app-data-dir
/// antigravity-acp` with self-update and the Keychain turned off and no harness variable.
fn fake_runtime_script(name: &str, version: &str, with_logout: bool, with_oauth: bool) -> Vec<u8> {
    let logout = if with_logout {
        r#""auth":{"logout":{}}"#
    } else {
        ""
    };
    let methods = if with_oauth {
        r#"[{"id":"oauth-personal","name":"Log in with Google"}]"#
    } else {
        "[]"
    };
    format!(
        r#"#!/usr/bin/env python3
import json, os, sys
if "--version" in sys.argv[1:]:
    print("{version}")
    sys.exit(0)
args = sys.argv[1:]
if args[:2] != ["acp", "--gemini-dir"] or args[3:] != ["--app-data-dir", "antigravity-acp"]:
    sys.exit(2)
if os.environ.get("AGY_CLI_DISABLE_AUTO_UPDATE") != "true" or os.environ.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE") != "1":
    sys.exit(3)
if "ANTIGRAVITY_HARNESS_PATH" in os.environ:
    sys.exit(4)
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

fn good_runtime() -> Vec<u8> {
    fake_runtime_script(AGENT_NAME, VERSION, true, true)
}

/// The asset of `archive` served at `origin`, whose one member is `executable`.
fn asset_of(origin: &str, archive: &[u8], executable: &[u8]) -> Asset {
    Asset {
        origin: origin.into(),
        path: "1.5.28-1/darwin-arm/cli_mac_arm64.tar.gz".into(),
        sha256: sha256_hex(archive),
        archive_bytes: archive.len() as u64,
        executable_bytes: executable.len() as u64,
        executable_sha256: sha256_hex(executable),
    }
}

/// A valid archive served once per request, and its asset.
fn served_valid() -> (Asset, Vec<u8>) {
    let exe = good_runtime();
    let archive = tar_gz(&[file(EXECUTABLE, &exe)]);
    let archive_c = archive.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &archive_c));
    (asset_of(&origin, &archive, &exe), exe)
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

/// A published runtime folder as an earlier install left it: `files` beside the record of `version`.
fn published(dir: &Path, version: &str, files: &[(&str, &[u8])]) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let mut sizes = BTreeMap::new();
    for (name, data) in files {
        fs::write(dir.join(name), data).unwrap();
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        sizes.insert(name.to_string(), data.len() as u64);
    }
    let release = if version == LEGACY_VERSION {
        LEGACY_VERSION
    } else {
        RELEASE_ID
    };
    let record = CompleteRecord {
        release_id: release.into(),
        version: version.into(),
        files: sizes,
    };
    fs::write(
        dir.join(COMPLETE_FILE),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    dir.join(files[0].0)
}

fn point_entry(home: &Path, command: &Path, args: Vec<String>) -> Entry {
    let entry = Entry {
        name: antigravity::NAME.into(),
        command: command.display().to_string(),
        args,
        env: vec![],
        display: None,
    };
    add::add(home, entry.clone()).unwrap();
    entry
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

fn nothing_left(home: &Path, label: &str) {
    assert!(config::load(home).unwrap().is_empty(), "{label}");
    assert!(
        fs::read_dir(runtime_root(home)).unwrap().next().is_none(),
        "{label}: leftover files"
    );
}

#[test]
fn a_verified_archive_installs_its_one_executable_and_points_the_entry_at_it() {
    let (asset, exe) = served_valid();
    let home = temp_home("install");
    let hooks = TestHooks::default();
    assert_eq!(
        install_with(&home, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    let canon = fs::canonicalize(&home).unwrap();
    let target = runtime_root(&canon).join(&asset.sha256);
    let names: BTreeSet<_> = fs::read_dir(&target)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([EXECUTABLE.into(), COMPLETE_FILE.into()])
    );
    assert_eq!(fs::read(target.join(EXECUTABLE)).unwrap(), exe);
    let entry = config::find(&home, antigravity::NAME).unwrap();
    assert_eq!(entry.command, target.join(EXECUTABLE).display().to_string());
    let profile = canon
        .join("providers/antigravity/profile")
        .display()
        .to_string();
    assert_eq!(
        entry.args,
        [
            "acp",
            "--gemini-dir",
            &profile,
            "--app-data-dir",
            "antigravity-acp"
        ]
    );
    assert!(verify_command(&home, &entry.command).is_ok());
    assert_eq!(
        installed_info(&home),
        Some((entry.command.clone(), VERSION.into()))
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_download_with_the_wrong_hash_or_size_installs_nothing() {
    let (asset, _) = served_valid();
    for (label, bad) in [
        (
            "wrong-sha256",
            Asset {
                sha256: "0".repeat(64),
                ..asset.clone()
            },
        ),
        (
            "wrong-size",
            Asset {
                archive_bytes: asset.archive_bytes + 10,
                ..asset.clone()
            },
        ),
        (
            "wrong-executable-size",
            Asset {
                executable_bytes: asset.executable_bytes + 1,
                ..asset.clone()
            },
        ),
        (
            "wrong-executable-sha256",
            Asset {
                executable_sha256: "1".repeat(64),
                ..asset.clone()
            },
        ),
    ] {
        let home = temp_home(label);
        let out = install_with(&home, Some(bad), Options::default(), &TestHooks::default());
        assert!(matches!(out, Outcome::Failed(_)), "{label}: {out:?}");
        nothing_left(&home, label);
        let _ = fs::remove_dir_all(&home);
    }
}

#[test]
fn an_archive_with_two_members_a_link_or_a_path_member_is_refused() {
    let exe = good_runtime();
    let up = format!("../{EXECUTABLE}");
    let nested = format!("dir/{EXECUTABLE}");
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "two-members",
            tar_gz(&[file(EXECUTABLE, &exe), file("extra.txt", b"hi")]),
        ),
        (
            "symlink-member",
            tar_gz(&[Member {
                name: EXECUTABLE,
                data: b"",
                kind: b'2',
                link: "/bin/sh",
            }]),
        ),
        (
            "hard-link-member",
            tar_gz(&[Member {
                name: EXECUTABLE,
                data: b"",
                kind: b'1',
                link: "/bin/sh",
            }]),
        ),
        ("dot-dot-member", tar_gz(&[file(&up, &exe)])),
        ("folder-path-member", tar_gz(&[file(&nested, &exe)])),
        (
            "folder-member",
            tar_gz(&[Member {
                name: EXECUTABLE,
                data: b"",
                kind: b'5',
                link: "",
            }]),
        ),
        ("other-name", tar_gz(&[file("antigravity2", &exe)])),
        ("empty", tar_gz(&[])),
        ("not-gzip", b"PK\x03\x04 a zip, not a tar.gz".to_vec()),
    ];
    for (label, archive) in cases {
        let archive_c = archive.clone();
        let (origin, _) = serve_once(move |_, stream| send_200(stream, &archive_c));
        let home = temp_home(label);
        let asset = asset_of(&origin, &archive, &exe);
        let out = install_with(
            &home,
            Some(asset),
            Options::default(),
            &TestHooks::default(),
        );
        assert!(matches!(out, Outcome::Failed(_)), "{label}: {out:?}");
        nothing_left(&home, label);
        let _ = fs::remove_dir_all(&home);
    }
}

#[test]
fn member_listing_takes_exactly_one_regular_executable_of_the_pinned_size() {
    let line = |l: &str| format!("{l}\n");
    let ok = "-rwxr-xr-x  0 root   root 269566160 Dec 10 15:04 antigravity";
    assert!(one_member(&line(ok), 269_566_160).is_ok());
    for bad in [
        String::new(),
        line(&ok.replace("269566160", "269566161")),
        line(&ok.replacen('-', "l", 1)),
        line(&ok.replacen('-', "h", 1)),
        line(&ok.replacen('-', "d", 1)),
        line(&ok.replace(" antigravity", " ../antigravity")),
        line(&ok.replace(" antigravity", " dir/antigravity")),
        line(&ok.replace(" antigravity", " x antigravity")),
        line(&format!("{ok} -> /bin/sh")),
        format!("{}{}", line(ok), line(ok)),
        line(&ok.replace("Dec 10 15:04", "Dec  10 2026 15:04")),
    ] {
        assert!(one_member(&bad, 269_566_160).is_err(), "{bad:?}");
    }
}

#[test]
fn an_oversize_download_stops_at_the_pinned_size() {
    // Content-Length larger than the pin: curl --max-filesize refuses before writing.
    let big = vec![b'A'; 64 * 1024];
    let (origin_cl, _) = serve_once(move |_, stream| send_200(stream, &big));
    let home = temp_home("oversize-cl");
    let asset_cl = Asset {
        origin: origin_cl,
        path: "rt.tar.gz".into(),
        sha256: "a".repeat(64),
        archive_bytes: 1024,
        executable_bytes: 100,
        executable_sha256: "a".repeat(64),
    };
    let hooks = TestHooks::default();
    let out = install_with(&home, Some(asset_cl), Options::default(), &hooks);
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert!(fs::read_dir(runtime_root(&home)).unwrap().next().is_none());
    let _ = fs::remove_dir_all(&home);

    // A streamed answer with no Content-Length passes the pin and is stopped mid-stream.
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
        path: "rt.tar.gz".into(),
        sha256: "b".repeat(64),
        archive_bytes: 2048,
        executable_bytes: 100,
        executable_sha256: "b".repeat(64),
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
    let exe = good_runtime();
    let archive = tar_gz(&[file(EXECUTABLE, &exe)]);
    let archive_c = archive.clone();
    let (origin, _) = serve_once(move |path, stream| {
        if path == "/redirect.tar.gz" {
            let resp = "HTTP/1.1 302 Found\r\nLocation: /target.tar.gz\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
        } else {
            target_hits_c.fetch_add(1, Ordering::SeqCst);
            send_200(stream, &archive_c);
        }
    });
    let home = temp_home("redirect");
    let asset = Asset {
        path: "redirect.tar.gz".into(),
        ..asset_of(&origin, &archive, &exe)
    };
    let out = install_with(
        &home,
        Some(asset),
        Options::default(),
        &TestHooks::default(),
    );
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(target_hits.load(Ordering::SeqCst), 0);
    assert!(config::load(&home).unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_runtime_that_reports_another_name_or_version_is_not_activated() {
    let cases = [
        // The 1.4.1 name: the new runtime must say its own.
        (
            "old-name",
            fake_runtime_script("antigravity-acp", VERSION, true, true),
        ),
        (
            "wrong-version",
            fake_runtime_script(AGENT_NAME, "9.9.9", true, true),
        ),
        (
            "legacy-version",
            fake_runtime_script(AGENT_NAME, LEGACY_VERSION, true, true),
        ),
        (
            "no-logout",
            fake_runtime_script(AGENT_NAME, VERSION, false, true),
        ),
        (
            "no-oauth",
            fake_runtime_script(AGENT_NAME, VERSION, true, false),
        ),
    ];
    for (label, exe) in cases {
        let archive = tar_gz(&[file(EXECUTABLE, &exe)]);
        let archive_c = archive.clone();
        let (origin, _) = serve_once(move |_, stream| send_200(stream, &archive_c));
        let home = temp_home(label);
        let asset = asset_of(&origin, &archive, &exe);
        let out = install_with(
            &home,
            Some(asset),
            Options::default(),
            &TestHooks::default(),
        );
        assert!(matches!(out, Outcome::Failed(_)), "{label}: {out:?}");
        nothing_left(&home, label);
        let _ = fs::remove_dir_all(&home);
    }
}

#[test]
fn too_little_free_space_refuses_before_any_download() {
    let exe = good_runtime();
    let archive = tar_gz(&[file(EXECUTABLE, &exe)]);
    let archive_c = archive.clone();
    let (origin, hits) = serve_once(move |_, stream| send_200(stream, &archive_c));
    let home = temp_home("low-space");
    let asset = asset_of(&origin, &archive, &exe);
    let opts = Options {
        free_bytes: Some(required_free_bytes(&asset) - 1),
        ..Options::default()
    };
    let out = install_with(&home, Some(asset), opts, &TestHooks::default());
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
        path: "slow.tar.gz".into(),
        sha256: "c".repeat(64),
        archive_bytes: 1_000_000,
        executable_bytes: 100,
        executable_sha256: "c".repeat(64),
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
    let (asset, exe) = served_valid();
    let home = temp_home("tamper");
    assert_eq!(
        install_with(
            &home,
            Some(asset.clone()),
            Options::default(),
            &TestHooks::default()
        ),
        Outcome::Installed
    );
    let dir = runtime_root(&home).join(&asset.sha256);
    let exe_path = dir.join(EXECUTABLE);
    let cmd = exe_path.display().to_string();
    assert!(verify_command(&home, &cmd).is_ok());
    let refused = |why: &str| {
        assert_eq!(
            verify_command(&home, &cmd).unwrap_err(),
            "reinstall the Antigravity runtime",
            "{why}"
        );
    };
    fs::write(&exe_path, b"changed").unwrap();
    refused("a changed size");
    fs::write(&exe_path, &exe).unwrap();
    fs::set_permissions(&exe_path, fs::Permissions::from_mode(0o644)).unwrap();
    refused("not executable");
    fs::set_permissions(&exe_path, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(verify_command(&home, &cmd).is_ok());
    fs::write(dir.join("extra"), b"x").unwrap();
    assert!(
        verify_command(&home, &cmd).is_ok(),
        "only recorded names count"
    );
    fs::remove_file(dir.join("extra")).unwrap();
    fs::remove_file(&exe_path).unwrap();
    refused("missing");
    std::os::unix::fs::symlink("/bin/sh", &exe_path).unwrap();
    refused("a symbolic link");
    // A recorded folder's other name is not its command.
    let other = dir.join("agy_acp_server.par").display().to_string();
    assert!(verify_command(&home, &other).is_err());
    // A command outside the runtime folder is untouched.
    assert!(verify_command(&home, "/usr/bin/agy").is_ok());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn legacy_141_runtime_still_starts_after_pin_bump() {
    let home = temp_home("legacy");
    let legacy = format!(
        "#!/usr/bin/python3\nimport json, os, sys\nif not os.environ.get('ANTIGRAVITY_HARNESS_PATH'):\n    sys.exit(2)\n\
         for line in sys.stdin:\n    m = json.loads(line)\n    print(json.dumps({{'jsonrpc': '2.0', 'id': m['id'], 'result': \
         {{'protocolVersion': 1, 'agentInfo': {{'name': 'antigravity-acp', 'version': '{LEGACY_VERSION}'}}, \
         'agentCapabilities': {{'auth': {{'logout': {{}}}}}}, 'authMethods': [{{'id': 'oauth-personal', 'name': 'G'}}]}}}}), flush=True)\n"
    );
    let dir = runtime_root(&fs::canonicalize(&home).unwrap()).join("f".repeat(64));
    let par = published(
        &dir,
        LEGACY_VERSION,
        &[
            (LEGACY_SERVER, legacy.as_bytes()),
            (LEGACY_HARNESS, b"#!/bin/sh\n"),
        ],
    );
    let entry = point_entry(&home, &par, vec![]);
    assert!(verify_command(&home, &entry.command).is_ok());
    assert_eq!(
        layout(&par),
        Some(Layout::Legacy {
            harness: dir.join(LEGACY_HARNESS)
        })
    );
    let env = antigravity::env(&home, &entry, &par, None).unwrap();
    assert!(
        env.iter().any(|(k, _)| k == "ANTIGRAVITY_HARNESS_PATH"),
        "{env:?}"
    );
    let check = probe::check_auth_methods(&home, &entry).unwrap();
    assert_eq!(check.error, None, "{check:?}");
    assert!(
        check
            .auth_methods
            .iter()
            .any(|m| m.id == antigravity::OAUTH)
    );
    assert_eq!(
        installed_info(&home),
        Some((entry.command, LEGACY_VERSION.into()))
    );
    // Any other record is refused at start.
    let record = dir.join(COMPLETE_FILE);
    let text = fs::read_to_string(&record).unwrap();
    fs::write(&record, text.replace("1.4.1", "1.4.2")).unwrap();
    assert!(verify_command(&home, &par.display().to_string()).is_err());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn cleanup_keeps_folder_used_by_live_session() {
    let home = temp_home("sweep");
    let root = runtime_root(&fs::canonicalize(&home).unwrap());
    let exe: &[u8] = b"#!/bin/sh\n";
    let active = published(&root.join("a".repeat(64)), VERSION, &[(EXECUTABLE, exe)]);
    point_entry(&home, &active, vec![]);
    let old = published(
        &root.join("b".repeat(64)),
        LEGACY_VERSION,
        &[(LEGACY_SERVER, exe), (LEGACY_HARNESS, exe)],
    );
    let busy = published(&root.join("c".repeat(64)), VERSION, &[(EXECUTABLE, exe)]);
    let outside = temp_home("sweep-outside");
    fs::write(outside.join("keep"), b"keep").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("d".repeat(64))).unwrap();
    fs::create_dir(root.join("not-a-runtime")).unwrap();

    let session = in_use(&busy);
    sweep_unused(&home);
    assert!(active.exists(), "the active entry's folder went");
    assert!(busy.exists(), "a folder a live run uses went");
    assert!(!old.parent().unwrap().exists(), "an unused folder stayed");
    assert!(fs::symlink_metadata(root.join("d".repeat(64))).is_ok());
    assert!(outside.join("keep").exists(), "the sweep followed a link");
    assert!(root.join("not-a-runtime").exists());

    drop(session);
    sweep_unused(&home);
    assert!(
        !busy.parent().unwrap().exists(),
        "the folder stayed after its run ended"
    );
    assert!(active.exists());
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn activation_sweeps_the_folder_the_entry_left() {
    let (asset, _) = served_valid();
    let home = temp_home("flip");
    let root = runtime_root(&fs::canonicalize(&home).unwrap());
    let exe: &[u8] = b"#!/bin/sh\n";
    let old = published(
        &root.join("e".repeat(64)),
        LEGACY_VERSION,
        &[(LEGACY_SERVER, exe), (LEGACY_HARNESS, exe)],
    );
    point_entry(&home, &old, vec![]);
    assert_eq!(
        installed_info(&home).map(|(_, v)| v).as_deref(),
        Some(LEGACY_VERSION)
    );
    assert_eq!(
        install_with(
            &home,
            Some(asset.clone()),
            Options::default(),
            &TestHooks::default()
        ),
        Outcome::Installed
    );
    assert!(!old.parent().unwrap().exists(), "the old folder stayed");
    assert_eq!(
        installed_info(&home).map(|(_, v)| v).as_deref(),
        Some(VERSION)
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_failed_second_write_reuses_the_published_runtime_on_retry() {
    let (asset, _) = served_valid();
    let home = temp_home("second-write");
    // `agents.toml` is a folder, so `add::add` fails after `runtime/<sha256>` is published.
    fs::create_dir(home.join("agents.toml")).unwrap();
    let hooks = TestHooks::default();
    let out1 = install_with(&home, Some(asset.clone()), Options::default(), &hooks);
    assert!(matches!(out1, Outcome::Failed(_)), "{out1:?}");
    let target = runtime_root(&home).join(&asset.sha256);
    assert!(validate_dir(&target, Some(&asset)).is_ok());
    let ino_before = std::os::unix::fs::MetadataExt::ino(&fs::symlink_metadata(&target).unwrap());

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
            .join(EXECUTABLE)
            .display()
            .to_string()
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_damaged_runtime_can_be_reinstalled_without_revoking_approval() {
    let (asset, exe) = served_valid();
    let home = temp_home("repair");
    let hooks = TestHooks::default();
    assert_eq!(
        install_with(&home, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    let view = crate::approval::agent_status(&home, antigravity::NAME).unwrap();
    let granted = crate::approval::grant_agent(&home, antigravity::NAME, &view.hash).unwrap();
    assert_eq!(granted.state, crate::approval::State::Approved);

    let exe_path = runtime_root(&home).join(&asset.sha256).join(EXECUTABLE);
    let cmd = exe_path.display().to_string();
    fs::write(&exe_path, b"corrupted").unwrap();
    assert_eq!(
        verify_command(&home, &cmd).unwrap_err(),
        "reinstall the Antigravity runtime"
    );
    assert_eq!(
        install_with(&home, Some(asset.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    assert!(verify_command(&home, &cmd).is_ok());
    assert_eq!(fs::read(&exe_path).unwrap(), exe);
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
    let (asset, _) = served_valid();
    let home = temp_home("canon-home");
    let link = home.with_file_name(format!(
        "{}-link",
        home.file_name().unwrap().to_string_lossy()
    ));
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&home, &link).unwrap();
    assert_eq!(
        install_with(
            &link,
            Some(asset.clone()),
            Options::default(),
            &TestHooks::default()
        ),
        Outcome::Installed
    );
    let entries = config::load(&home).unwrap();
    let expected = runtime_root(&fs::canonicalize(&home).unwrap())
        .join(&asset.sha256)
        .join(EXECUTABLE)
        .display()
        .to_string();
    assert_eq!(entries[0].command, expected);
    assert_eq!(installed_info(&link), Some((expected, VERSION.into())));
    let _ = fs::remove_file(&link);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn sweep_unused_fails_closed_when_agents_toml_is_malformed() {
    let home = temp_home("sweep-malformed");
    let root = runtime_root(&fs::canonicalize(&home).unwrap());
    let exe: &[u8] = b"#!/bin/sh\n";
    let active = published(&root.join("a".repeat(64)), VERSION, &[(EXECUTABLE, exe)]);
    // Malformed agents.toml causes config::load to return Err; sweep_unused must fail closed.
    fs::write(
        home.join("agents.toml"),
        "[[agent\nname = \"antigravity\"\n",
    )
    .unwrap();

    sweep_unused(&home);
    assert!(
        active.exists(),
        "sweep_unused must preserve runtime folders when agents.toml cannot be loaded"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn sweep_unused_keeps_runtime_referenced_by_non_antigravity_entry() {
    let home = temp_home("sweep-other-entry");
    let root = runtime_root(&fs::canonicalize(&home).unwrap());
    let exe: &[u8] = b"#!/bin/sh\n";
    let kept = published(&root.join("a".repeat(64)), VERSION, &[(EXECUTABLE, exe)]);
    let unused = published(&root.join("b".repeat(64)), VERSION, &[(EXECUTABLE, exe)]);
    add::add(
        &home,
        Entry {
            name: "agy_copy".into(),
            command: kept.display().to_string(),
            args: vec![],
            env: vec![],
            display: None,
        },
    )
    .unwrap();

    sweep_unused(&home);
    assert!(
        kept.exists(),
        "sweep_unused must preserve runtime folder referenced by a non-antigravity entry"
    );
    assert!(
        !unused.parent().unwrap().exists(),
        "unreferenced runtime folder should still be swept"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn sweep_at_start_removes_leftover_antigravity_seat_profiles_without_following_symlinks() {
    let home = temp_home("sweep-seats");
    let seats = home.join("antigravity-seats");
    let leftover = seats.join("profile-crash1");
    fs::create_dir_all(leftover.join("antigravity-acp")).unwrap();
    fs::write(leftover.join("signed-in"), b"ok").unwrap();
    let keep_other = seats.join("unrelated");
    fs::create_dir_all(&keep_other).unwrap();
    let outside = temp_home("sweep-seats-outside");
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let sym_profile = seats.join("profile-sym1");
    std::os::unix::fs::symlink(&outside, &sym_profile).unwrap();

    sweep_at_start(&home);

    assert!(
        !leftover.exists(),
        "sweep_at_start must remove leftover profile-* folder under antigravity-seats"
    );
    assert!(
        outside.join("keep.txt").is_file(),
        "sweep_at_start must never follow a symlinked profile-*"
    );
    assert!(
        keep_other.is_dir(),
        "sweep_at_start must leave non-profile entries alone"
    );

    // A symlink in place of antigravity-seats itself must never be walked.
    fs::remove_dir_all(&seats).unwrap();
    fs::create_dir_all(outside.join("profile-victim")).unwrap();
    fs::write(outside.join("profile-victim/keep.txt"), b"keep").unwrap();
    std::os::unix::fs::symlink(&outside, &seats).unwrap();

    sweep_at_start(&home);
    assert!(
        outside.join("profile-victim/keep.txt").is_file(),
        "sweep_at_start must never walk a symlinked antigravity-seats directory"
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn acp_rows_returns_managed_runtime_version_without_executing_binary() {
    let home = temp_home("rows-noexec");
    let canon_home = fs::canonicalize(&home).unwrap();
    let marker = canon_home.join("binary-was-executed");
    let script = format!(
        "#!/bin/sh\necho ran > '{}'\necho 'ran-binary 0.0.0'\n",
        marker.display()
    );
    let dir = runtime_root(&canon_home).join("a".repeat(64));
    let exe = published(&dir, VERSION, &[(EXECUTABLE, script.as_bytes())]);

    for name in [antigravity::NAME, "my-agy"] {
        add::add(
            &home,
            Entry {
                name: name.into(),
                command: exe.display().to_string(),
                args: acp_args(&canon_home.join("providers/antigravity/profile")),
                env: vec![],
                display: None,
            },
        )
        .unwrap();
        let view = crate::approval::agent_status(&home, name).unwrap();
        crate::approval::grant_agent(&home, name, &view.hash).unwrap();
    }

    let rows = super::super::rows(&home).unwrap();
    assert!(
        !marker.exists(),
        "acp::rows must not execute the managed Antigravity runtime binary for --version"
    );
    for name in [antigravity::NAME, "my-agy"] {
        let row = rows
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("missing row for {name}"));
        assert_eq!(
            row.version.as_deref(),
            Some(VERSION),
            "acp::rows must return recorded version for {name}"
        );
    }
    let _ = fs::remove_dir_all(&home);
}

// The owner's install approves the entry it writes, and nothing else does.

use crate::approval::{self, State, SubjectKind};

/// The stored `Agent` grant of the `antigravity` entry, if any.
fn agy_grant(home: &Path) -> Option<String> {
    approval::store::load(home)
        .unwrap()
        .find(SubjectKind::Agent, antigravity::NAME)
        .map(|a| a.hash.clone())
}

fn agy_state(home: &Path) -> State {
    approval::agent_status(home, antigravity::NAME)
        .unwrap()
        .state
}

/// A second build of the same release: other bytes, so another `runtime/<sha256>` folder and another entry.
fn served_other_build() -> Asset {
    let mut exe = good_runtime();
    exe.extend_from_slice(b"# build b\n");
    let archive = tar_gz(&[file(EXECUTABLE, &exe)]);
    let archive_c = archive.clone();
    let (origin, _) = serve_once(move |_, stream| send_200(stream, &archive_c));
    asset_of(&origin, &archive, &exe)
}

#[test]
fn an_owner_install_and_upgrade_are_approved_with_the_exact_new_hash() {
    let (a, _) = served_valid();
    let b = served_other_build();
    assert_ne!(a.sha256, b.sha256);
    let home = temp_home("auto-grant");
    let hooks = TestHooks::default();

    assert_eq!(
        install_with(&home, Some(a.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    let first = approval::agent_status(&home, antigravity::NAME).unwrap();
    assert_eq!(first.state, State::Approved, "install asked again");
    assert_eq!(agy_grant(&home).as_deref(), Some(first.hash.as_str()));
    assert!(first.entry.command.contains(&a.sha256));
    assert!(approval::check_agent(&home, antigravity::NAME).is_ok());

    assert_eq!(
        install_with(&home, Some(b.clone()), Options::default(), &hooks),
        Outcome::Installed
    );
    let second = approval::agent_status(&home, antigravity::NAME).unwrap();
    assert_eq!(second.state, State::Approved, "upgrade asked again");
    assert_ne!(second.hash, first.hash);
    assert_eq!(agy_grant(&home).as_deref(), Some(second.hash.as_str()));
    assert!(second.entry.command.contains(&b.sha256));
    assert!(approval::check_agent(&home, antigravity::NAME).is_ok());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn an_upgrade_from_an_owner_approved_legacy_runtime_is_approved() {
    let (asset, _) = served_valid();
    let home = temp_home("auto-grant-legacy");
    let root = runtime_root(&fs::canonicalize(&home).unwrap());
    let exe: &[u8] = b"#!/bin/sh\n";
    let old = published(
        &root.join("e".repeat(64)),
        LEGACY_VERSION,
        &[(LEGACY_SERVER, exe), (LEGACY_HARNESS, exe)],
    );
    point_entry(&home, &old, vec![]);
    let before = approval::agent_status(&home, antigravity::NAME).unwrap();
    approval::grant_agent(&home, antigravity::NAME, &before.hash).unwrap();
    assert_eq!(
        install_with(
            &home,
            Some(asset),
            Options::default(),
            &TestHooks::default()
        ),
        Outcome::Installed
    );
    let after = approval::agent_status(&home, antigravity::NAME).unwrap();
    assert_eq!(after.state, State::Approved);
    assert_ne!(after.hash, before.hash);
    assert_eq!(agy_grant(&home).as_deref(), Some(after.hash.as_str()));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_hand_edit_after_an_auto_granted_install_still_asks() {
    let (asset, _) = served_valid();
    let home = temp_home("auto-grant-tamper");
    assert_eq!(
        install_with(
            &home,
            Some(asset.clone()),
            Options::default(),
            &TestHooks::default()
        ),
        Outcome::Installed
    );
    assert_eq!(agy_state(&home), State::Approved);
    let path = home.join("agents.toml");
    let text = fs::read_to_string(&path).unwrap();
    let other = "f".repeat(64);
    for (label, from, to) in [
        ("args", "\"antigravity-acp\"", "\"other-app\""),
        ("env", "env = []", "env = [\"EXTRA\"]"),
        ("command", asset.sha256.as_str(), other.as_str()),
    ] {
        assert!(text.contains(from), "{label}: {text}");
        fs::write(&path, text.replace(from, to)).unwrap();
        assert_eq!(agy_state(&home), State::Changed, "{label}");
        assert_eq!(
            approval::check_agent(&home, antigravity::NAME).unwrap_err(),
            "agent changed since it was approved",
            "{label}"
        );
        fs::write(&path, &text).unwrap();
        assert_eq!(agy_state(&home), State::Approved, "{label}: restored");
    }
    // An edit through the owner's own `add` asks again too.
    let mut edited = config::find(&home, antigravity::NAME).unwrap();
    edited.args.push("--extra".into());
    add::add(&home, edited).unwrap();
    assert_eq!(agy_state(&home), State::Changed);
    // A changed binary is refused before any start, grant or not.
    let exe = runtime_root(&home).join(&asset.sha256).join(EXECUTABLE);
    fs::write(&path, &text).unwrap();
    fs::write(&exe, b"tampered").unwrap();
    assert!(verify_command(&home, &exe.display().to_string()).is_err());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_plain_add_is_never_auto_granted() {
    let home = temp_home("auto-grant-add");
    let canon = fs::canonicalize(&home).unwrap();
    let custom = Entry {
        name: "custom-agent".into(),
        command: "/bin/echo".into(),
        args: vec!["acp".into()],
        env: vec![],
        display: None,
    };
    add::add(&home, custom).unwrap();
    assert_eq!(
        approval::agent_status(&home, "custom-agent").unwrap().state,
        State::Unapproved
    );
    // Even the managed name pointed at a valid runtime folder: only the install grants.
    let exe = published(
        &runtime_root(&canon).join("a".repeat(64)),
        VERSION,
        &[(EXECUTABLE, &good_runtime())],
    );
    point_entry(
        &home,
        &exe,
        acp_args(&canon.join("providers/antigravity/profile")),
    );
    assert_eq!(agy_state(&home), State::Unapproved);
    assert!(agy_grant(&home).is_none());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_failed_or_cancelled_install_records_no_grant() {
    let (asset, _) = served_valid();
    let bad_hash = Asset {
        sha256: "0".repeat(64),
        ..asset.clone()
    };
    let cancelled = TestHooks::default();
    cancelled.cancelled.store(true, Ordering::SeqCst);
    for (label, asset, hooks, toml_dir) in [
        ("sha256-mismatch", bad_hash, TestHooks::default(), false),
        ("cancelled", asset.clone(), cancelled, false),
        (
            "agents-toml-write-fails",
            asset.clone(),
            TestHooks::default(),
            true,
        ),
    ] {
        let home = temp_home(label);
        if toml_dir {
            fs::create_dir(home.join("agents.toml")).unwrap();
        }
        let out = install_with(&home, Some(asset), Options::default(), &hooks);
        assert_ne!(out, Outcome::Installed, "{label}");
        assert!(agy_grant(&home).is_none(), "{label}: a grant was recorded");
        let _ = fs::remove_dir_all(&home);
    }
    // An earlier approved entry keeps exactly its own grant when a later install fails.
    let home = temp_home("auto-grant-keep");
    let exe: &[u8] = b"#!/bin/sh\n";
    let old = published(
        &runtime_root(&fs::canonicalize(&home).unwrap()).join("e".repeat(64)),
        LEGACY_VERSION,
        &[(LEGACY_SERVER, exe), (LEGACY_HARNESS, exe)],
    );
    point_entry(&home, &old, vec![]);
    let before = approval::agent_status(&home, antigravity::NAME).unwrap();
    approval::grant_agent(&home, antigravity::NAME, &before.hash).unwrap();
    let bad = Asset {
        sha256: "0".repeat(64),
        ..asset
    };
    let out = install_with(&home, Some(bad), Options::default(), &TestHooks::default());
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(agy_grant(&home), Some(before.hash));
    assert_eq!(agy_state(&home), State::Approved);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_grant_that_cannot_be_recorded_puts_the_previous_entry_back() {
    let (asset, _) = served_valid();
    // No entry before: none after.
    let home = temp_home("auto-grant-undo-new");
    fs::write(home.join("approvals.json"), b"not json").unwrap();
    let out = install_with(
        &home,
        Some(asset.clone()),
        Options::default(),
        &TestHooks::default(),
    );
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert!(config::load(&home).unwrap().is_empty());
    assert!(
        !home.join("agents.toml").exists(),
        "the new agents.toml stayed"
    );
    let _ = fs::remove_dir_all(&home);
    // An earlier entry: the very same bytes after.
    let home = temp_home("auto-grant-undo-old");
    let exe: &[u8] = b"#!/bin/sh\n";
    let old = published(
        &runtime_root(&fs::canonicalize(&home).unwrap()).join("e".repeat(64)),
        LEGACY_VERSION,
        &[(LEGACY_SERVER, exe), (LEGACY_HARNESS, exe)],
    );
    point_entry(&home, &old, vec![]);
    let before = fs::read(home.join("agents.toml")).unwrap();
    fs::write(home.join("approvals.json"), b"not json").unwrap();
    let out = install_with(
        &home,
        Some(asset),
        Options::default(),
        &TestHooks::default(),
    );
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(fs::read(home.join("agents.toml")).unwrap(), before);
    assert!(old.exists(), "the folder the entry still names was swept");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn activation_refuses_anything_but_the_canonical_runtime_entry() {
    let home = temp_home("auto-grant-refuse");
    let canon = fs::canonicalize(&home).unwrap();
    let root = runtime_root(&canon);
    let exe = published(
        &root.join("a".repeat(64)),
        VERSION,
        &[(EXECUTABLE, &good_runtime())],
    );
    let good = Entry {
        name: antigravity::NAME.into(),
        command: exe.display().to_string(),
        args: acp_args(&antigravity::profile(&canon).unwrap()),
        env: vec![],
        display: None,
    };
    let sh: &[u8] = b"#!/bin/sh\n";
    let legacy = published(
        &root.join("e".repeat(64)),
        LEGACY_VERSION,
        &[(LEGACY_SERVER, sh), (LEGACY_HARNESS, sh)],
    );
    let outside = published(
        &canon.join("elsewhere").join("b".repeat(64)),
        VERSION,
        &[(EXECUTABLE, &good_runtime())],
    );
    // A link inside the runtime to the verified folder: not `<hex64>/<bin>` of a real folder.
    let linked_dir = root.join("c".repeat(64));
    std::os::unix::fs::symlink(root.join("a".repeat(64)), &linked_dir).unwrap();
    let linked_bin = root.join(EXECUTABLE);
    std::os::unix::fs::symlink(&exe, &linked_bin).unwrap();
    let at = |p: &Path| p.display().to_string();
    let cases = [
        (
            "wrong name",
            Entry {
                name: "agy".into(),
                ..good.clone()
            },
        ),
        (
            "legacy",
            Entry {
                command: at(&legacy),
                ..good.clone()
            },
        ),
        (
            "outside the runtime",
            Entry {
                command: at(&outside),
                ..good.clone()
            },
        ),
        (
            "linked folder",
            Entry {
                command: at(&linked_dir.join(EXECUTABLE)),
                ..good.clone()
            },
        ),
        (
            "linked binary",
            Entry {
                command: at(&linked_bin),
                ..good.clone()
            },
        ),
        (
            "extra env",
            Entry {
                env: vec!["HOME".into()],
                ..good.clone()
            },
        ),
        (
            "other args",
            Entry {
                args: vec!["acp".into()],
                ..good.clone()
            },
        ),
    ];
    for (label, entry) in cases {
        assert_eq!(
            add::activate_managed(&home, entry),
            Err("not a managed Antigravity runtime entry".into()),
            "{label}"
        );
        assert!(!home.join("agents.toml").exists(), "{label}: written");
        assert!(!home.join("approvals.json").exists(), "{label}: granted");
    }
    // The install's grant is the managed name's alone, whoever calls it.
    let custom = Entry {
        name: "custom-agent".into(),
        command: "/bin/echo".into(),
        args: vec![],
        env: vec![],
        display: None,
    };
    add::add(&home, custom.clone()).unwrap();
    assert!(approval::grant_installed_agent(&home, &custom).is_err());
    assert_eq!(
        approval::agent_status(&home, "custom-agent").unwrap().state,
        State::Unapproved
    );
    add::activate_managed(&home, good).unwrap();
    assert_eq!(agy_state(&home), State::Approved);
    let _ = fs::remove_dir_all(&home);
}
