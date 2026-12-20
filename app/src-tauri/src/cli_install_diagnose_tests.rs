//! Tests for `diagnose_summary` and `diagnose_bundle` Tauri commands, path containment, and home-path scrubbing.
use crate::cli_install::{scrub_home_paths, validate_bundle_path};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/cli-diagnose-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn diagnose_commands_answer_only_the_main_window() {
    use tauri::ipc::InvokeResponse;
    use tauri::test::{INVOKE_KEY, mock_builder, mock_context, noop_assets};
    use tauri::webview::InvokeRequest;
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![
            crate::cli_install::diagnose_summary,
            crate::cli_install::diagnose_bundle
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let other = tauri::WebviewWindowBuilder::new(&app, "browser-1", Default::default())
        .build()
        .unwrap();
    for cmd in ["diagnose_summary", "diagnose_bundle"] {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        AsRef::<tauri::Webview<_>>::as_ref(&other)
            .clone()
            .on_message(
                InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "tauri://localhost".parse().unwrap(),
                    body: serde_json::json!({}).into(),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
                Box::new(move |_, _, response, _, _| {
                    let _ = tx.send(match response {
                        InvokeResponse::Err(e) => Some(e.0),
                        InvokeResponse::Ok(_) => None,
                    });
                }),
            );
        assert_eq!(
            rx.recv().unwrap(),
            Some(serde_json::json!("not allowed")),
            "{cmd}"
        );
    }
}

#[test]
fn diagnose_bundle_path_validation_enforces_containment_and_no_symlinks() {
    let d = Dir::new();
    let home = d.0.join("home");
    let root = home.join("diagnose");
    let valid = root.join("20261218T000000Z");
    std::fs::create_dir_all(&valid).unwrap();
    let outside = d.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();

    let got = validate_bundle_path(&home, &format!("{}\n", valid.display())).unwrap();
    assert_eq!(got, valid.canonicalize().unwrap());

    // Symlink bundle dir inside diagnose/ is rejected.
    let link_bundle = root.join("20261218T000001Z");
    symlink(&outside, &link_bundle).unwrap();
    assert!(validate_bundle_path(&home, &link_bundle.display().to_string()).is_err());

    // Root diagnose/ itself, a file, missing dir, nested subdir, parent traversal, and outside dir are rejected.
    let file = root.join("not-a-dir");
    std::fs::write(&file, b"x").unwrap();
    let nested_in_valid = valid.join("sub");
    std::fs::create_dir_all(&nested_in_valid).unwrap();
    for bad in [
        root.display().to_string(),
        file.display().to_string(),
        nested_in_valid.display().to_string(),
        root.join("missing").display().to_string(),
        format!("{}/../outside", root.display()),
        format!("{}/./20261218T000000Z", root.display()),
        outside.display().to_string(),
        String::new(),
        "relative/path".to_string(),
    ] {
        assert!(validate_bundle_path(&home, &bad).is_err(), "{bad}");
    }

    // Symlinked diagnose/ root itself is rejected.
    let h2 = d.0.join("home2");
    std::fs::create_dir_all(&h2).unwrap();
    symlink(&outside, h2.join("diagnose")).unwrap();
    let nested = outside.join("20261218T000002Z");
    std::fs::create_dir_all(&nested).unwrap();
    assert!(
        validate_bundle_path(
            &h2,
            &h2.join("diagnose/20261218T000002Z").display().to_string()
        )
        .is_err()
    );

    // Symlinked home itself is rejected by O_NOFOLLOW descriptor open.
    let linked_home = d.0.join("linked-home");
    symlink(&home, &linked_home).unwrap();
    assert!(
        validate_bundle_path(
            &linked_home,
            &linked_home
                .join("diagnose/20261218T000000Z")
                .display()
                .to_string()
        )
        .is_err()
    );

    // Intermediate symlink `/safe/link/home` is rejected by component-by-component O_NOFOLLOW walk.
    let safe = d.0.join("safe");
    std::fs::create_dir_all(&safe).unwrap();
    let real_parent = d.0.join("real-parent");
    let real_nested = real_parent.join("home/diagnose/20261218T000003Z");
    std::fs::create_dir_all(&real_nested).unwrap();
    symlink(&real_parent, safe.join("link")).unwrap();
    let via_link_home = safe.join("link/home");
    assert!(
        validate_bundle_path(
            &via_link_home,
            &via_link_home
                .join("diagnose/20261218T000003Z")
                .display()
                .to_string()
        )
        .is_err()
    );

    // Foreign-owned directory is rejected by ownership check.
    assert!(
        crate::cli_install::check_owned_dir_stat(libc::S_IFDIR | 0o700, 9999, 1000, "test")
            .is_err()
    );
    assert!(
        crate::cli_install::check_owned_dir_stat(libc::S_IFREG | 0o600, 1000, 1000, "test")
            .is_err()
    );
    assert!(
        crate::cli_install::check_owned_dir_stat(libc::S_IFDIR | 0o700, 1000, 1000, "test").is_ok()
    );
}

#[test]
fn diagnose_run_bounded_kills_descendant_process_group_and_joins_reader() {
    let mut cmd = std::process::Command::new("/bin/sh");
    // Spawn a background descendant holding stdout open so only process-group kill closes the pipe.
    cmd.args(["-c", "sleep 20 & echo started; wait"]);
    let started = std::time::Instant::now();
    let res = crate::cli_install::run_bounded(cmd, std::time::Duration::from_millis(200), 4096);
    assert!(res.is_err(), "{res:?}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn diagnose_run_bounded_does_not_hang_when_setsid_grandchild_holds_stdout() {
    struct KillPid(PathBuf);
    impl Drop for KillPid {
        fn drop(&mut self) {
            if let Ok(text) = std::fs::read_to_string(&self.0)
                && let Ok(pid) = text.trim().parse::<libc::pid_t>()
                && pid > 1
            {
                // SAFETY: test cleanup of the setsid grandchild PID recorded by this test.
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
    }
    let d = Dir::new();
    let pidfile = d.0.join("grandchild.pid");
    let _cleanup = KillPid(pidfile.clone());
    let mut cmd = std::process::Command::new("/bin/sh");
    // Child spawns a setsid() grandchild that inherits stdout and sleeps 4s, then child exits 0.
    // A blocking reader thread + join() hangs for the full 4s; non-blocking poll times out at 300ms.
    cmd.args([
        "-c",
        "python3 -c 'import os,sys,time; os.setsid(); open(sys.argv[1],\"w\").write(str(os.getpid())); time.sleep(4)' \"$1\" & echo started; sleep 0.05; exit 0",
        "sh",
        pidfile.to_str().unwrap(),
    ]);
    let started = std::time::Instant::now();
    let res = crate::cli_install::run_bounded(cmd, std::time::Duration::from_millis(300), 4096);
    assert!(res.is_err(), "expected timeout error, got {res:?}");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1500),
        "run_bounded hung waiting on setsid grandchild stdout: {:?}",
        started.elapsed()
    );
}

#[test]
fn diagnose_run_bounded_times_out_on_continuous_stdout() {
    let mut cmd = std::process::Command::new("/bin/sh");
    // Continuously flood stdout with `yes` (capped at 2.5s as a safety net) with a 250ms timeout.
    cmd.args([
        "-c",
        "/usr/bin/yes & p=$!; (sleep 2.5; kill -KILL $p 2>/dev/null) >/dev/null 2>&1 & wait $p",
    ]);
    let started = std::time::Instant::now();
    let res = crate::cli_install::run_bounded(cmd, std::time::Duration::from_millis(250), 4096);
    assert!(
        res.is_err(),
        "expected timeout error on continuous stdout, got {res:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1500),
        "run_bounded outlived timeout while draining continuous stdout: {:?}",
        started.elapsed()
    );
}

#[test]
fn diagnose_drain_nonblocking_stops_at_deadline_on_continuous_bytes_and_eintr() {
    struct FloodReader {
        calls: usize,
        interrupt: bool,
    }
    impl std::io::Read for FloodReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.calls += 1;
            if self.calls > 50 {
                return Err(std::io::Error::other("drain_nonblocking ignored deadline"));
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            if self.interrupt {
                return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
            }
            buf.fill(b'x');
            Ok(buf.len())
        }
    }

    let mut continuous = FloodReader {
        calls: 0,
        interrupt: false,
    };
    let mut kept = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5);
    let eof = crate::cli_install::drain_nonblocking(&mut continuous, &mut kept, 64, deadline)
        .expect("continuous reader should stop cleanly at deadline");
    assert!(!eof, "deadline stop must not report EOF");
    assert_eq!(kept.len(), 64, "kept buffer must respect cap");

    let mut eintr = FloodReader {
        calls: 0,
        interrupt: true,
    };
    let mut kept_eintr = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5);
    let eof = crate::cli_install::drain_nonblocking(&mut eintr, &mut kept_eintr, 64, deadline)
        .expect("repeated EINTR should stop cleanly at deadline");
    assert!(!eof, "deadline stop on EINTR must not report EOF");
    assert!(kept_eintr.is_empty());
}

#[test]
fn diagnose_summary_uses_passive_permissions_without_volumes_probe() {
    let src =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli_install.rs"))
            .unwrap();
    let code = &src[..src.find(concat!("#[cfg", "(test)]")).unwrap()];
    assert!(
        !code.contains("permission_status") && !code.contains("/Volumes"),
        "diagnose_summary must stay strictly passive and never probe /Volumes"
    );
    assert!(
        code.contains("full_disk_passive") && !code.contains("full_disk=unknown,"),
        "passive_permissions_line must report full_disk from permissions::full_disk_passive()"
    );
    assert!(
        code.contains("O_NOFOLLOW") && code.contains("openat"),
        "validate_bundle_path must use descriptor-relative O_NOFOLLOW validation"
    );
    let expected_full_disk = format!(
        "full_disk={}",
        crate::cli_install::full_disk_word(crate::permissions::full_disk_passive())
    );
    let line = crate::cli_install::passive_permissions_line();
    assert!(
        line.contains(&expected_full_disk),
        "expected {expected_full_disk} in {line}"
    );
    assert!(line.contains("notifications="), "{line}");
    assert!(line.contains("camera="), "{line}");
    assert!(line.contains("microphone="), "{line}");
}

#[test]
fn diagnose_cli_cmd_uses_login_path() {
    let src =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli_install.rs"))
            .unwrap();
    let code = &src[..src.find(concat!("#[cfg", "(test)]")).unwrap()];
    let fn_start = code.find("fn diagnose_cli_cmd(").unwrap();
    let fn_body = &code[fn_start..fn_start + 500.min(code.len() - fn_start)];
    assert!(
        fn_body.contains("login_path()"),
        "diagnose_cli_cmd must use login_path() so Finder-launched apps find claude/codex: {fn_body}"
    );
    assert_eq!(
        crate::cli_install::diagnose_path(
            Some("/opt/homebrew/bin:/usr/bin:/bin"),
            Some("/usr/bin:/bin".into()),
        ),
        std::ffi::OsString::from("/opt/homebrew/bin:/usr/bin:/bin")
    );
    assert_eq!(
        crate::cli_install::diagnose_path(Some(""), Some("/usr/local/bin:/usr/bin".into())),
        std::ffi::OsString::from("/usr/local/bin:/usr/bin")
    );
    assert_eq!(
        crate::cli_install::diagnose_path(None, None),
        std::ffi::OsString::from("/usr/bin:/bin")
    );
    assert!(
        crate::cli_install::passive_permissions_line_with(Some(true)).contains("full_disk=granted")
    );
    assert!(
        crate::cli_install::passive_permissions_line_with(Some(false))
            .contains("full_disk=not_granted")
    );
    assert!(crate::cli_install::passive_permissions_line_with(None).contains("full_disk=unknown"));
}

#[test]
fn diagnose_home_path_scrubbing_redacts_personal_paths() {
    let d = Dir::new();
    let user = d.0.join("alice");
    let data = user.join(".nunchiro");
    std::fs::create_dir_all(&data).unwrap();
    let raw = format!(
        "data={}/logs user={}/proj mac=/Users/alice/app lower=/users/Alice/repo esc=\\/Users\\/Alice\\/repo linux=/home/user/src already=/Users/<redacted>/x",
        data.display(),
        user.display()
    );
    let scrubbed = scrub_home_paths(&raw, Some(&data), Some(&user));
    assert!(scrubbed.contains("data=$NUNCHIRO_HOME/logs"), "{scrubbed}");
    assert!(scrubbed.contains("user=~/proj"), "{scrubbed}");
    assert!(scrubbed.contains("mac=/Users/<redacted>/app"), "{scrubbed}");
    assert!(
        scrubbed.contains("lower=/Users/<redacted>/repo"),
        "{scrubbed}"
    );
    assert!(
        scrubbed.contains("esc=\\/Users\\/<redacted>\\/repo"),
        "{scrubbed}"
    );
    assert!(
        scrubbed.contains("linux=/home/<redacted>/src"),
        "{scrubbed}"
    );
    assert!(
        scrubbed.contains("already=/Users/<redacted>/x"),
        "{scrubbed}"
    );
    assert!(
        !scrubbed.to_ascii_lowercase().contains("alice"),
        "{scrubbed}"
    );
    assert!(!scrubbed.contains("/home/user"), "{scrubbed}");
}
