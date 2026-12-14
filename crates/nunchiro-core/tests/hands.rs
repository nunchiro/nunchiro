//! Integration tests for Nunchiro Hands helper security, staging, shortcuts pinning, Layer 1
//! bridge broker, and main-app TCC warning.
use nunchiro_core::hands::{
    self, Channel,
    peer_sig::{
        HelperIdentityPolicy, channel_bundle_id, designated_requirement_for,
        verify_stream_peer_signature,
    },
    shortcuts::ShortcutStore,
    stage::{
        LaunchCommand, StageOps, build_headless_launch_command, stage_bundle_with, staged_path,
    },
};
use nunchiro_core::permissions::{MainAppTccGrants, evaluate_tcc_report, probe_main_app_tcc};
use nunchiro_wire::{HandsRefusalCode, HandsReply, HandsReq};
use serde_json::json;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Self {
        use std::io::Read;
        let mut rand_bytes = [0u8; 4];
        std::fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut rand_bytes)
            .unwrap();
        let nonce: String = rand_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let base = std::env::temp_dir().canonicalize().unwrap();
        let short_tag: String = tag.chars().take(6).collect();
        let dir = base.join(format!("nh-{short_tag}-{nonce}"));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn peer_signature_check_refuses_untrusted_local_binary_on_real_unix_socket() {
    let (a, _b) = UnixStream::pair().unwrap();
    let policy = HelperIdentityPolicy::for_channel(Channel::Release, Some("TEAM123456".into()));
    let dr = designated_requirement_for(&policy).unwrap();
    assert!(dr.contains("identifier \"dev.nunchiro.app.hands\""));
    assert!(dr.contains("subject.OU"));
    assert!(dr.contains("TEAM123456"));

    // M2: fallback without team_id/local_cn/leaf_cert_sha1 must FAIL CLOSED (never return
    // an unanchored `anchor apple generic` without subject.OU).
    let unanchored = HelperIdentityPolicy::for_channel(Channel::Release, None);
    let unanchored_err = designated_requirement_for(&unanchored).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&unanchored_err),
        Some(HandsRefusalCode::PeerUntrusted),
        "unanchored policy without Team ID must fail closed, got: {unanchored_err}"
    );

    // Real macOS Security.framework check via LOCAL_PEERTOKEN + SecCodeCopyGuestWithAttributes
    // + SecCodeCheckValidity must reject this unsigned/ad-hoc Rust test process.
    let err = verify_stream_peer_signature(&a, &policy).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::PeerUntrusted),
        "expected PeerUntrusted refusal, got: {err}"
    );
}

#[test]
fn peer_signature_accepts_real_signed_helper_bundle_and_refuses_swapped_adhoc_bundle() {
    let root = TestDir::new("signed-peer");
    let kc = root.join("test.keychain-db");
    assert!(
        Command::new("/usr/bin/security")
            .args(["create-keychain", "-p", "testpass"])
            .arg(&kc)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .args(["unlock-keychain", "-p", "testpass"])
            .arg(&kc)
            .status()
            .unwrap()
            .success()
    );
    let cnf = root.join("c.cnf");
    std::fs::write(
        &cnf,
        "[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n[dn]\nCN=Nunchiro Peer Test\n[ext]\nbasicConstraints=critical,CA:false\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,codeSigning\n",
    )
    .unwrap();
    let key = root.join("k.pem");
    let cert = root.join("c.pem");
    assert!(
        Command::new("/usr/bin/openssl")
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-config"
            ])
            .arg(&cnf)
            .arg("-keyout")
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .output()
            .unwrap()
            .status
            .success()
    );
    let fp_out = Command::new("/usr/bin/openssl")
        .args(["x509", "-in"])
        .arg(&cert)
        .args(["-noout", "-fingerprint", "-sha1"])
        .output()
        .unwrap();
    assert!(fp_out.status.success());
    let sha1 = String::from_utf8(fp_out.stdout)
        .unwrap()
        .split('=')
        .nth(1)
        .unwrap()
        .trim()
        .replace(':', "")
        .to_ascii_lowercase();
    assert_eq!(sha1.len(), 40);

    assert!(
        Command::new("/usr/bin/security")
            .args(["import"])
            .arg(&key)
            .args(["-k"])
            .arg(&kc)
            .args(["-t", "priv", "-T", "/usr/bin/codesign"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .args(["import"])
            .arg(&cert)
            .args(["-k"])
            .arg(&kc)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .args([
                "set-key-partition-list",
                "-S",
                "apple-tool:,apple:",
                "-s",
                "-k",
                "testpass",
            ])
            .arg(&kc)
            .output()
            .unwrap()
            .status
            .success()
    );

    // Build a real helper .app bundle whose binary connects to a Unix socket and waits for EOF.
    let bundle = root.join("Nunchiro Hands.app");
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    std::fs::write(
        bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.nunchiro.app.hands</string>
<key>CFBundleExecutable</key><string>Nunchiro Hands</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>"#,
    )
    .unwrap();
    let src_c = root.join("peer.c");
    std::fs::write(
        &src_c,
        r#"#include <sys/socket.h>
#include <sys/un.h>
#include <string.h>
#include <unistd.h>
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return 3;
    struct sockaddr_un a;
    memset(&a, 0, sizeof(a));
    a.sun_family = AF_UNIX;
    strncpy(a.sun_path, argv[1], sizeof(a.sun_path) - 1);
    if (connect(fd, (struct sockaddr *)&a, sizeof(a)) != 0) return 4;
    char b;
    (void)read(fd, &b, 1);
    close(fd);
    return 0;
}
"#,
    )
    .unwrap();
    let bin = bundle.join("Contents/MacOS/Nunchiro Hands");
    assert!(
        Command::new("/usr/bin/clang")
            .arg(&src_c)
            .arg("-o")
            .arg(&bin)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--options", "runtime", "--keychain"])
            .arg(&kc)
            .args(["-s", &sha1])
            .arg(&bin)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--options", "runtime", "--keychain"])
            .arg(&kc)
            .args(["-s", &sha1])
            .arg(&bundle)
            .output()
            .unwrap()
            .status
            .success()
    );

    let sock_path = root.join("peer.sock");
    let listener = UnixListener::bind(&sock_path).unwrap();
    let mut child = Command::new(&bin).arg(&sock_path).spawn().unwrap();
    let (stream, _) = listener.accept().unwrap();

    // Accepted peer test: exercises BOTH SecStaticCodeCheckValidity on `bundle` AND
    // LOCAL_PEERTOKEN + SecCodeCopyGuestWithAttributes + SecCodeCheckValidity on live peer!
    let mut policy = HelperIdentityPolicy::from_bundled_helper(Channel::Release, bundle.clone());
    policy.leaf_cert_sha1 = Some(sha1.clone());
    verify_stream_peer_signature(&stream, &policy).expect(
        "real signed helper peer must pass SecStaticCodeCheckValidity + SecCodeCheckValidity",
    );

    // Wrong bundle_id must be rejected even with same cert!
    let mut wrong_id_policy =
        HelperIdentityPolicy::from_bundled_helper(Channel::Rc, bundle.clone());
    wrong_id_policy.leaf_cert_sha1 = Some(sha1.clone());
    assert_eq!(
        HandsRefusalCode::parse(
            &verify_stream_peer_signature(&stream, &wrong_id_policy).unwrap_err()
        ),
        Some(HandsRefusalCode::PeerUntrusted)
    );

    // Wrong cert hash must be rejected!
    let mut wrong_cert_policy =
        HelperIdentityPolicy::from_bundled_helper(Channel::Release, bundle.clone());
    wrong_cert_policy.leaf_cert_sha1 = Some("0".repeat(40));
    assert_eq!(
        HandsRefusalCode::parse(
            &verify_stream_peer_signature(&stream, &wrong_cert_policy).unwrap_err()
        ),
        Some(HandsRefusalCode::PeerUntrusted)
    );

    drop(stream);
    let _ = child.wait();

    // Swapped ad-hoc bundle must be refused by anchored requirement_from_bundle even if signed ad-hoc.
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--options", "runtime", "-s", "-"])
            .arg(&bin)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--options", "runtime", "-s", "-"])
            .arg(&bundle)
            .output()
            .unwrap()
            .status
            .success()
    );
    let mut child2 = Command::new(&bin).arg(&sock_path).spawn().unwrap();
    let (stream2, _) = listener.accept().unwrap();
    let adhoc_err = verify_stream_peer_signature(&stream2, &policy).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&adhoc_err),
        Some(HandsRefusalCode::PeerUntrusted),
        "swapped ad-hoc bundle must be refused, got: {adhoc_err}"
    );
    drop(stream2);
    let _ = child2.wait();
}

struct NoopOutbox;

impl hands::OutboxBridge for NoopOutbox {
    fn stage_card(
        &self,
        _op: &str,
        _args: &serde_json::Value,
        _source: Option<&str>,
        effect_id: &str,
    ) -> Result<hands::StagedCard, String> {
        Ok(hands::StagedCard {
            card_id: "c1".into(),
            effect_id: effect_id.into(),
            reused: false,
        })
    }
    fn rollback_card(&self, _card_id: &str) {}
    fn spend_card(
        &self,
        _effect_id: &str,
        _op: &str,
        _args_hash: &str,
        _now_ms: u64,
    ) -> Result<String, String> {
        Ok("c1".into())
    }
}

#[test]
fn core_under_holder_refuses_helper_next_and_helper_done() {
    let home = TestDir::new("core-holder");
    let caller = hands::HandsCaller {
        owner: true,
        under_holder: false,
        core_under_holder: true,
        session_id: None,
        reach: None,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
    };
    let err_next = hands::handle_request(
        &home,
        &caller,
        HandsReq::HelperNext {
            helper_version: Some("0.1.0".into()),
            granted_apps: vec![],
        },
        &NoopOutbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_next),
        Some(HandsRefusalCode::PermissionDenied)
    );
    let err_done = hands::handle_request(
        &home,
        &caller,
        HandsReq::HelperDone {
            id: 1,
            ok: true,
            result: None,
            error: None,
        },
        &NoopOutbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_done),
        Some(HandsRefusalCode::PermissionDenied)
    );
}

#[test]
fn channel_bundle_ids_and_staged_paths_are_isolated_outside_outer_app() {
    assert_eq!(
        channel_bundle_id(Channel::Release),
        "dev.nunchiro.app.hands"
    );
    assert_eq!(channel_bundle_id(Channel::Dev), "dev.nunchiro.app.hands");
    assert_eq!(channel_bundle_id(Channel::Rc), "dev.nunchiro.app.rc.hands");

    let user_home = Path::new("/Users/tester");
    let rel = staged_path(user_home, Channel::Release);
    let rc = staged_path(user_home, Channel::Rc);
    assert_eq!(
        rel,
        PathBuf::from("/Users/tester/Library/Application Support/Nunchiro/Nunchiro Hands.app")
    );
    assert_eq!(
        rc,
        PathBuf::from("/Users/tester/Library/Application Support/Nunchiro RC/Nunchiro Hands.app")
    );
    assert!(!rel.to_string_lossy().contains("Nunchiro.app/"));
    assert!(!rc.to_string_lossy().contains("Nunchiro RC.app/"));

    let cmd: LaunchCommand = build_headless_launch_command(&rel);
    assert_eq!(cmd.program, "/usr/bin/open");
    assert_eq!(
        cmd.args,
        vec![
            "-g",
            "-j",
            "-a",
            "/Users/tester/Library/Application Support/Nunchiro/Nunchiro Hands.app",
        ]
    );
}

#[test]
fn stage_bundle_atomically_stages_and_rejects_symlinks_and_bad_signatures() {
    let root = TestDir::new("stage");
    let src = root.join("Outer.app/Contents/Helpers/Nunchiro Hands.app");
    std::fs::create_dir_all(src.join("Contents/MacOS")).unwrap();
    std::fs::write(src.join("Contents/Info.plist"), "plist-v1").unwrap();
    let dest = root.join("Support/Nunchiro/Nunchiro Hands.app");

    let ops = StageOps {
        copy: Box::new(|from, to| {
            std::fs::create_dir_all(to.join("Contents/MacOS")).map_err(|e| e.to_string())?;
            let data =
                std::fs::read(from.join("Contents/Info.plist")).map_err(|e| e.to_string())?;
            std::fs::write(to.join("Contents/Info.plist"), data).map_err(|e| e.to_string())?;
            Ok(())
        }),
        verify: Box::new(|bundle| {
            if bundle.join("Contents/Info.plist").is_file() {
                Ok(())
            } else {
                Err("invalid bundle".into())
            }
        }),
    };

    stage_bundle_with(&src, &dest, &ops).unwrap();
    assert_eq!(
        std::fs::read_to_string(dest.join("Contents/Info.plist")).unwrap(),
        "plist-v1"
    );
    // M3: staging parent must be enforced to 0700.
    let parent_mode = std::fs::symlink_metadata(dest.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(parent_mode, 0o700, "staging parent must be 0700");

    // Re-staging v2 atomically replaces v1 with no leftover temp sibling dirs.
    std::fs::write(src.join("Contents/Info.plist"), "plist-v2").unwrap();
    stage_bundle_with(&src, &dest, &ops).unwrap();
    assert_eq!(
        std::fs::read_to_string(dest.join("Contents/Info.plist")).unwrap(),
        "plist-v2"
    );
    let siblings: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(siblings, vec!["Nunchiro Hands.app"]);

    // Symlink at dest must be refused fail-closed.
    let link_dest = root.join("Support/Nunchiro/Linked.app");
    std::os::unix::fs::symlink(&src, &link_dest).unwrap();
    assert!(stage_bundle_with(&src, &link_dest, &ops).is_err());

    // M3: ancestor symlink must be refused fail-closed.
    let real_parent = root.join("RealSupport");
    std::fs::create_dir_all(&real_parent).unwrap();
    let sym_ancestor = root.join("SymSupport");
    std::os::unix::fs::symlink(&real_parent, &sym_ancestor).unwrap();
    let under_sym = sym_ancestor.join("Nunchiro/Nunchiro Hands.app");
    assert!(
        stage_bundle_with(&src, &under_sym, &ops).is_err(),
        "ancestor symlink in staging path must be refused"
    );

    // M3: internal symlink copied into staged temp bundle must be rejected!
    let evil_copy_ops = StageOps {
        copy: Box::new(|from, to| {
            std::fs::create_dir_all(to.join("Contents/Resources")).map_err(|e| e.to_string())?;
            let data =
                std::fs::read(from.join("Contents/Info.plist")).map_err(|e| e.to_string())?;
            std::fs::write(to.join("Contents/Info.plist"), data).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink("/etc/hosts", to.join("Contents/Resources/escape"))
                .map_err(|e| e.to_string())?;
            Ok(())
        }),
        verify: Box::new(|_| Ok(())),
    };
    let clean_dest = root.join("Support/Nunchiro/Clean.app");
    assert!(
        stage_bundle_with(&src, &clean_dest, &evil_copy_ops).is_err(),
        "internal symlink inside staged bundle must be rejected"
    );
    assert!(!clean_dest.exists());

    // M3: existing regular file at dest_bundle must rotate/clean backup without ENOTDIR.
    let file_dest = root.join("Support/Nunchiro/WasFile.app");
    std::fs::write(&file_dest, "not-a-dir").unwrap();
    stage_bundle_with(&src, &file_dest, &ops).unwrap();
    assert!(file_dest.is_dir());

    // Signature verification failure must refuse before swapping.
    let failing_ops = StageOps {
        copy: Box::new(|_, _| Ok(())),
        verify: Box::new(|_| Err("codesign verify failed".into())),
    };
    assert!(stage_bundle_with(&src, &dest, &failing_ops).is_err());
    assert_eq!(
        std::fs::read_to_string(dest.join("Contents/Info.plist")).unwrap(),
        "plist-v2"
    );
}

#[test]
fn on_demand_staging_launches_once_when_offline_and_never_swaps_attached_helper() {
    let home = TestDir::new("ondemand");
    let launches = Arc::new(AtomicUsize::new(0));
    let launches_a = Arc::clone(&launches);
    let home_a = home.path().to_path_buf();

    // First call when offline invokes launcher once and waits for helper attachment.
    hands::stage::ensure_helper_running_with(&home, Duration::from_secs(2), move || {
        launches_a.fetch_add(1, Ordering::SeqCst);
        let b = hands::broker::for_home(&home_a);
        std::thread::spawn(move || {
            let _ = b.next(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Duration::from_millis(300),
            );
        });
        Ok(())
    })
    .unwrap();
    assert_eq!(launches.load(Ordering::SeqCst), 1);
    assert!(hands::broker::for_home(&home).status().available);

    // Second call while helper is already attached must NOT stage or relaunch!
    let launches_b = Arc::clone(&launches);
    hands::stage::ensure_helper_running_with(&home, Duration::from_secs(1), move || {
        launches_b.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        launches.load(Ordering::SeqCst),
        1,
        "must never re-stage or swap out an already-attached helper"
    );
}

#[test]
fn shortcuts_allowlist_pins_sha256_and_auto_revokes_on_edit() {
    let home = TestDir::new("shortcuts");
    let sha_v1 = "a".repeat(64);
    let sha_v2 = "b".repeat(64);

    let mut store = ShortcutStore::open(&home).unwrap();
    // Unlisted shortcut is refused.
    let err = store
        .verify_or_revoke("Daily Note", &sha_v1, 1000)
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::PermissionDenied)
    );

    // Owner pins shortcut to v1 hash.
    store.allow("Daily Note", &sha_v1, 1000).unwrap();
    store.verify_or_revoke("Daily Note", &sha_v1, 1001).unwrap();

    // Editing the shortcut (v2 != v1) auto-revokes on disk and refuses with ShortcutRevoked.
    let err = store
        .verify_or_revoke("Daily Note", &sha_v2, 2000)
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::ShortcutRevoked)
    );

    // Persisted across reload: even reverting back to v1 stays revoked until owner re-allows.
    let mut reloaded = ShortcutStore::open(&home).unwrap();
    let err2 = reloaded
        .verify_or_revoke("Daily Note", &sha_v1, 3000)
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err2),
        Some(HandsRefusalCode::ShortcutRevoked)
    );
    let entries = reloaded.entries();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].revoked);

    // Symlinked store file is refused via O_NOFOLLOW.
    let sym_home = TestDir::new("shortcuts-sym");
    std::os::unix::fs::symlink(
        home.join("hands-shortcuts.json"),
        sym_home.join("hands-shortcuts.json"),
    )
    .unwrap();
    assert!(ShortcutStore::open(&sym_home).is_err());
}

#[test]
fn bridge_broker_executes_reads_and_effect_state_machine_writes_end_to_end() {
    let home = TestDir::new("broker");
    let broker = hands::broker::for_home(&home);

    // Helper offline -> HelperOffline refusal.
    let offline = broker.run("calendar_list", json!({}), Duration::from_millis(50));
    assert_eq!(
        HandsRefusalCode::parse(&offline.unwrap_err()),
        Some(HandsRefusalCode::HelperOffline)
    );

    // Spawn simulated verified helper polling `next` and answering `done`.
    let helper_home = home.path().to_path_buf();
    let helper_thread = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        for _ in 0..2 {
            if let Some(job) = b.next(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Duration::from_secs(2),
            ) {
                if job.op == "calendar_list" {
                    let _ = b.done(
                        job.id,
                        Ok(json!({"events": [{"id": "e1", "title": "Standup"}]})),
                    );
                } else if job.op == "calendar_create" {
                    let _ = b.done(job.id, Ok(json!({"event": {"id": "e2"}})));
                }
            }
        }
    });

    // Wait briefly for helper heartbeat.
    for _ in 0..50 {
        if broker.status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(broker.status().available);

    let res = broker
        .run("calendar_list", json!({}), Duration::from_secs(2))
        .unwrap();
    assert_eq!(res["events"][0]["title"], "Standup");

    // Write via Effect State Machine: stage -> approve via real Outbox answer -> execute -> Applied.
    // (M4: `approve_and_ready_effect_for_test` is gated `#[cfg(test)]` and not exposed here.)
    let create_args = json!({
        "summary": "Dentist",
        "startTime": "2026-12-14T14:00:00",
        "endTime": "2026-12-14T15:00:00"
    });
    let staged = hands::stage_effect_only(&home, "calendar_create", &create_args, 10_000).unwrap();
    let binding =
        hands::effect_binding_hash("owner", "card-1", "calendar_create", &staged.args_hash);
    assert!(
        hands::execute_staged_effect(
            &home,
            &staged.effect_id,
            "calendar_create",
            &create_args,
            &binding,
            1,
            10_005,
            Duration::from_secs(2),
        )
        .is_err(),
        "must refuse executing Pending effect before owner approval"
    );

    // Transition through EffectStore::with_lock (matching real Sessions::answer_outward + expire_outbox).
    nunchiro_core::outbox::effect::EffectStore::with_lock(&home, |s| {
        s.approve(&staged.effect_id, 10_010)?;
        s.tick(10_010 + nunchiro_core::outbox::UNDO_MS)?;
        Ok(())
    })
    .unwrap();
    let applied = hands::execute_staged_effect(
        &home,
        &staged.effect_id,
        "calendar_create",
        &create_args,
        &staged.binding_hash,
        1,
        10_010 + nunchiro_core::outbox::UNDO_MS + 1,
        Duration::from_secs(2),
    )
    .unwrap();
    assert_eq!(applied["event"]["id"], "e2");

    let _ = helper_thread.join();
}

#[test]
fn broker_reaps_timed_out_taken_jobs_and_prunes_late_done() {
    let home = TestDir::new("reap");
    let broker = hands::broker::for_home(&home);
    let helper_home = home.path().to_path_buf();
    let took = Arc::new(AtomicUsize::new(0));
    let took_h = Arc::clone(&took);

    let helper = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        // Take 8 jobs (QUEUE_MAX) and intentionally stall without replying.
        let mut stale_ids = Vec::new();
        for _ in 0..8 {
            if let Some(job) = b.next(Some("0.1.0".into()), vec![], Duration::from_secs(2)) {
                stale_ids.push(job.id);
                took_h.fetch_add(1, Ordering::SeqCst);
            }
        }
        // Take 9th job and answer it normally.
        if let Some(job) = b.next(Some("0.1.0".into()), vec![], Duration::from_secs(2)) {
            let _ = b.done(job.id, Ok(json!({"recovered": true})));
        }
        // Late done for an already timed-out job must be rejected (not leaked into done map).
        if let Some(first_id) = stale_ids.first().copied() {
            assert!(
                b.done(first_id, Ok(json!({"late": true}))).is_err(),
                "late done for timed-out job must be rejected"
            );
        }
    });

    for _ in 0..50 {
        if broker.status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..8 {
        let (started, res) =
            broker.run_detailed("calendar_list", json!({}), Duration::from_millis(40));
        assert!(started);
        assert_eq!(res.unwrap_err(), hands::broker::MAY_HAVE_RUN);
    }
    assert_eq!(took.load(Ordering::SeqCst), 8);

    // 9th job must NOT wedge with "queue is busy"!
    let res = broker
        .run("calendar_list", json!({}), Duration::from_secs(2))
        .unwrap();
    assert_eq!(res["recovered"], true);
    let _ = helper.join();
}

#[test]
fn caller_supplied_bad_shortcut_hash_refuses_without_revoking_pin() {
    let home = TestDir::new("sc-norev");
    let sha_v1 = "a".repeat(64);
    let sha_wrong = "f".repeat(64);
    ShortcutStore::with_lock(&home, |s| s.allow("Daily Note", &sha_v1, 1000)).unwrap();

    // Caller supplies wrong content_sha256: must refuse WITHOUT revoking owner's pin!
    let stage_err = hands::stage_effect_only(
        &home,
        "shortcut_run",
        &json!({"name": "Daily Note", "content_sha256": sha_wrong}),
        2000,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&stage_err),
        Some(HandsRefusalCode::PermissionDenied),
        "caller-supplied mismatch must be refused without revoking, got: {stage_err}"
    );
    let after = ShortcutStore::open(&home).unwrap();
    assert!(
        !after.entries()[0].revoked,
        "caller-supplied hash mismatch must NEVER revoke owner's shortcut pin"
    );
}

#[test]
fn tcc_probe_reports_unchecked_not_running_distinct_from_clean() {
    let report = evaluate_tcc_report(MainAppTccGrants {
        accessibility: false,
        automation_notes: false,
        automation_system_events: false,
        calendar: false,
        reminders: false,
        unchecked: vec!["automation_notes".into()],
    });
    assert!(!report.warning);
    assert!(report.held.is_empty());
    assert_eq!(report.unchecked, vec!["automation_notes"]);
}

#[test]
fn outbox_answer_effect_fsm_concurrency_cross_session_and_transport_invariants() {
    use nunchiro_core::api::{AgentKind, Reply, Request, StartSession};
    use nunchiro_core::caps::{Reach, WebReach};

    let home = TestDir::new("m4m7");
    let start_server = |h: &Path| {
        let serve_home = h.to_path_buf();
        let handle = std::thread::spawn(move || {
            let _ = nunchiro_core::server::serve(&serve_home);
        });
        for _ in 0..250 {
            if h.join("core.sock").exists()
                && h.join("core.token").exists()
                && nunchiro_core::server::call_hands(h, HandsReq::Ping).is_ok()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        handle
    };
    let mut server = start_server(&home);

    // Enable `life.reach = "on"`.
    nunchiro_core::server::call(
        &home,
        Request::QuitSettings {
            patch: nunchiro_core::api::LifetimePatch {
                features: Some([("life.reach".into(), json!("on"))].into()),
                ..Default::default()
            },
        },
    )
    .unwrap();

    let project = home.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let read_token = |sid: &str| -> String {
        for _ in 0..200 {
            if let Ok(Reply::Output { data, .. }) = nunchiro_core::server::call(
                &home,
                Request::Read {
                    id: sid.to_string(),
                    after: 0,
                },
            ) && let Some(t) = String::from_utf8_lossy(&data)
                .lines()
                .find_map(|l| l.split_once("TOKEN:").map(|(_, t)| t.trim().to_string()))
                && !t.is_empty()
            {
                return t;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("session {sid} never emitted NUNCHIRO_TOKEN");
    };

    let shell_args = || -> Vec<String> {
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "printf 'TOKEN:%s\\n' \"$NUNCHIRO_TOKEN\"; exec cat".into(),
        ]
    };

    let start_seat = |label: &str| -> (String, String) {
        let Reply::Started { session, .. } = nunchiro_core::server::call(
            &home,
            Request::Start {
                receipt: None,
                env: Default::default(),
                folder: None,
                session: StartSession {
                    account: None,
                    kind: AgentKind::Shell,
                    project: project.clone(),
                    worktree: false,
                    label: label.into(),
                    args: shell_args(),
                    model: None,
                    effort: None,
                    resume: None,
                },
            },
        )
        .unwrap() else {
            panic!("expected Started");
        };
        let tok = read_token(&session.id);
        (session.id, tok)
    };

    let (seat_a, tok_a) = start_seat("seat-a");
    let (seat_b, tok_b) = start_seat("seat-b");
    let (seat_tok, tok_sess_token) = start_seat("seat-tok");

    // Bind `reach = private: true` on seat_a, seat_b, and seat_tok; bind `teammate = "bot-a"`
    // on seat_a and `token_origin = "token-test"` on seat_tok across a core `Exit` restart so
    // we prove real `core.sock` Outbox + live `reach.json` revocation + `TokenAccess::Never`.
    let bot_id = "bot-a";
    nunchiro_core::team::reach::save(
        &home,
        bot_id,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        },
    )
    .unwrap();
    let _ = nunchiro_core::server::call(&home, Request::Exit);
    let _ = server.join();
    let sessions_path = home.join("sessions.json");
    let mut store_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&sessions_path).unwrap()).unwrap();
    let priv_reach = serde_json::to_value(Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    })
    .unwrap();
    for s in store_val["sessions"].as_array_mut().unwrap() {
        let sid = s["id"].as_str().unwrap_or_default();
        if sid == seat_a {
            s["teammate"] = json!(bot_id);
            s["reach"] = priv_reach.clone();
        } else if sid == seat_b {
            s["reach"] = priv_reach.clone();
        } else if sid == seat_tok {
            s["token_origin"] = json!("token-test");
            s["reach"] = priv_reach.clone();
        }
    }
    std::fs::write(&sessions_path, serde_json::to_vec(&store_val).unwrap()).unwrap();
    server = start_server(&home);

    // Start simulated helper polling the broker.
    let helper_home = home.path().to_path_buf();
    let exec_count = Arc::new(AtomicUsize::new(0));
    let exec_count_h = Arc::clone(&exec_count);
    let stop_helper = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_helper_h = Arc::clone(&stop_helper);
    let helper_thread = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        while !stop_helper_h.load(Ordering::Relaxed) {
            if let Some(job) = b.next(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Duration::from_millis(200),
            ) {
                if job.op == "calendar_create" {
                    exec_count_h.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(80));
                    let _ = b.done(job.id, Ok(json!({"event": {"id": "ev-real-1"}})));
                } else {
                    let _ = b.done(job.id, Ok(json!({"events": []})));
                }
            }
        }
    });
    for _ in 0..100 {
        if hands::broker::for_home(&home).status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    // M7a: Relayed peer (`argv = [..., "machine", "relay"]`) must be REFUSED server-side!
    let relay_c = home.join("relay_probe.c");
    std::fs::write(
        &relay_c,
        r#"#include <sys/socket.h>
#include <sys/un.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
int main(int argc, char **argv) {
    if (argc < 5) return 2;
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un a;
    memset(&a, 0, sizeof(a));
    a.sun_family = AF_UNIX;
    strncpy(a.sun_path, argv[3], sizeof(a.sun_path) - 1);
    if (connect(fd, (struct sockaddr *)&a, sizeof(a)) != 0) return 3;
    char req[512];
    snprintf(req, sizeof(req), "{\"token\":\"%s\",\"request\":{\"op\":\"hands_ping\"}}\n", argv[4]);
    write(fd, req, strlen(req));
    char buf[512];
    ssize_t n = read(fd, buf, sizeof(buf) - 1);
    if (n > 0) { buf[n] = 0; printf("%s", buf); }
    close(fd);
    return 0;
}
"#,
    )
    .unwrap();
    let relay_bin = home.join("relay_probe");
    assert!(
        Command::new("/usr/bin/clang")
            .arg(&relay_c)
            .arg("-o")
            .arg(&relay_bin)
            .status()
            .unwrap()
            .success()
    );
    let owner_tok = std::fs::read_to_string(home.join("core.token")).unwrap();
    let relay_out = Command::new(&relay_bin)
        .args(["machine", "relay"])
        .arg(home.join("core.sock"))
        .arg(owner_tok.trim())
        .output()
        .unwrap();
    let relay_resp = String::from_utf8_lossy(&relay_out.stdout);
    assert!(
        relay_resp.contains("hands_local_only"),
        "relayed peer must be refused with hands_local_only, got: {relay_resp}"
    );

    // M7b: Token-originated session (even with `private: true` Reach!) must be REFUSED when
    // authenticating with its session token (`TokenAccess::Never` via `reg.token_of`).
    let tok_sess_err = nunchiro_core::server::call_hands_with_token(
        &home,
        &tok_sess_token,
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&tok_sess_err),
        Some(HandsRefusalCode::PermissionDenied),
        "token-originated session must be refused (TokenAccess::Never), got: {tok_sess_err}"
    );

    // Seat A with `private: true` succeeds on CalendarList.
    assert!(matches!(
        nunchiro_core::server::call_hands_with_token(
            &home,
            &tok_a,
            HandsReq::CalendarList {
                from: None,
                to: None,
                calendar: None,
            },
        )
        .unwrap(),
        HandsReply::BridgeResult { .. }
    ));

    // M7c: Live Reach revocation! Update bot-a reach.json to `private: false` -> immediately refused!
    nunchiro_core::team::reach::save(
        &home,
        bot_id,
        Reach {
            private: false,
            web: WebReach::None,
            hands: false,
        },
    )
    .unwrap();
    let revoked_err = nunchiro_core::server::call_hands_with_token(
        &home,
        &tok_a,
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&revoked_err),
        Some(HandsRefusalCode::ReachDenied),
        "live reach.json revocation must immediately deny session, got: {revoked_err}"
    );
    // Restore bot-a `private: true` for M4 Outbox approval + concurrency test.
    nunchiro_core::team::reach::save(
        &home,
        bot_id,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        },
    )
    .unwrap();

    // M4: Stage as Seat A -> approve via real Window WebSocket Outbox answer -> execute once succeeds ->
    // concurrent/second execute fails -> cross-session execute (Seat B) fails!
    let create_args = json!({
        "summary": "Review",
        "startTime": "2026-12-14T16:00:00",
        "endTime": "2026-12-14T17:00:00"
    });
    let HandsReply::BridgeStaged {
        card_id, effect_id, ..
    } = nunchiro_core::server::call_hands_with_token(
        &home,
        &tok_a,
        HandsReq::BridgeStage {
            op: "calendar_create".into(),
            args: create_args.clone(),
            source: Some("seat a".into()),
        },
    )
    .unwrap()
    else {
        panic!("expected BridgeStaged");
    };

    // Approve card via REAL Window WebSocket (`Request::WindowAuth` -> `Answer AllowOnce confirmed`).
    let Reply::WindowAuth { port, token: wtok } =
        nunchiro_core::server::call(&home, Request::WindowAuth).unwrap()
    else {
        panic!("expected WindowAuth");
    };
    use tungstenite::client::IntoClientRequest;
    let mut ws_req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    ws_req
        .headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    ws_req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{wtok}")
            .parse()
            .unwrap(),
    );
    let (mut ws, _) = tungstenite::connect(ws_req).unwrap();
    let answer_msg = json!({
        "id": 1,
        "request": {
            "op": "answer",
            "item": card_id,
            "answer": {"type": "allow_once"},
            "confirmed": true
        }
    });
    ws.send(tungstenite::Message::Text(answer_msg.to_string().into()))
        .unwrap();
    loop {
        let msg = ws.read().unwrap();
        if let tungstenite::Message::Text(txt) = msg
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt)
            && v["id"] == 1
        {
            assert!(
                v["response"].get("Ok").is_some(),
                "expected window answer Ok, got: {v}"
            );
            break;
        }
    }

    // During UndoWindow (< 10s), execute must STILL be refused.
    assert!(
        nunchiro_core::server::call_hands_with_token(
            &home,
            &tok_a,
            HandsReq::BridgeExecute {
                effect_id: effect_id.clone(),
                op: "calendar_create".into(),
                args: create_args.clone(),
            },
        )
        .is_err(),
        "must refuse BridgeExecute during UndoWindow"
    );

    // Wait out the real 10s UndoWindow so `expire_outbox` / `BridgeExecute` sees it Ready.
    std::thread::sleep(Duration::from_millis(nunchiro_core::outbox::UNDO_MS + 300));

    // Cross-session attack: Seat B (ALSO `private: true`) MUST NOT execute Seat A's effect_id!
    let cross_err = nunchiro_core::server::call_hands_with_token(
        &home,
        &tok_b,
        HandsReq::BridgeExecute {
            effect_id: effect_id.clone(),
            op: "calendar_create".into(),
            args: create_args.clone(),
        },
    )
    .unwrap_err();
    assert!(
        !cross_err.is_empty(),
        "cross-session execute must be refused"
    );

    // Concurrent double-spend: race two threads executing Seat A's Ready effect_id simultaneously!
    let h1 = home.path().to_path_buf();
    let h2 = home.path().to_path_buf();
    let t1 = tok_a.clone();
    let t2 = tok_a.clone();
    let e1 = effect_id.clone();
    let e2 = effect_id.clone();
    let a1 = create_args.clone();
    let a2 = create_args.clone();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let b1 = Arc::clone(&barrier);
    let b2 = Arc::clone(&barrier);
    let r1 = std::thread::spawn(move || {
        b1.wait();
        nunchiro_core::server::call_hands_with_token(
            &h1,
            &t1,
            HandsReq::BridgeExecute {
                effect_id: e1,
                op: "calendar_create".into(),
                args: a1,
            },
        )
    });
    let r2 = std::thread::spawn(move || {
        b2.wait();
        nunchiro_core::server::call_hands_with_token(
            &h2,
            &t2,
            HandsReq::BridgeExecute {
                effect_id: e2,
                op: "calendar_create".into(),
                args: a2,
            },
        )
    });
    let res1 = r1.join().unwrap();
    let res2 = r2.join().unwrap();
    let ok_count = usize::from(res1.is_ok()) + usize::from(res2.is_ok());
    assert_eq!(
        ok_count, 1,
        "exactly ONE concurrent BridgeExecute must succeed; r1={res1:?} r2={res2:?}"
    );
    assert_eq!(
        exec_count.load(Ordering::SeqCst),
        1,
        "helper must execute the write at most once"
    );

    // Subsequent replay must fail.
    assert!(
        nunchiro_core::server::call_hands_with_token(
            &home,
            &tok_a,
            HandsReq::BridgeExecute {
                effect_id: effect_id.clone(),
                op: "calendar_create".into(),
                args: create_args.clone(),
            },
        )
        .is_err()
    );

    // M4 CARDS_MAX rollback: fill 20 waiting cards, then 21st BridgeStage fails and leaks 0 Pending records!
    let before_count = nunchiro_core::outbox::effect::EffectStore::open(&home)
        .unwrap()
        .records()
        .len();
    for i in 0..nunchiro_core::outbox::CARDS_MAX {
        let _ = nunchiro_core::server::call_hands_with_token(
            &home,
            &tok_a,
            HandsReq::BridgeStage {
                op: "calendar_create".into(),
                args: json!({
                    "summary": format!("Fill {i}"),
                    "startTime": "2026-12-15T10:00:00",
                    "endTime": "2026-12-15T11:00:00"
                }),
                source: None,
            },
        )
        .unwrap();
    }
    let after_fill = nunchiro_core::outbox::effect::EffectStore::open(&home)
        .unwrap()
        .records()
        .len();
    assert_eq!(after_fill, before_count + nunchiro_core::outbox::CARDS_MAX);
    assert!(
        nunchiro_core::server::call_hands_with_token(
            &home,
            &tok_a,
            HandsReq::BridgeStage {
                op: "calendar_create".into(),
                args: json!({
                    "summary": "Overflow 21",
                    "startTime": "2026-12-15T12:00:00",
                    "endTime": "2026-12-15T13:00:00"
                }),
                source: None,
            },
        )
        .is_err()
    );
    let after_overflow = nunchiro_core::outbox::effect::EffectStore::open(&home)
        .unwrap()
        .records()
        .len();
    assert_eq!(
        after_overflow, after_fill,
        "CARDS_MAX failure must NOT leak a Pending record into EffectStore"
    );

    // M7c (part 2): turning `life.reach` off immediately denies Seat A!
    nunchiro_core::server::call(
        &home,
        Request::QuitSettings {
            patch: nunchiro_core::api::LifetimePatch {
                features: Some([("life.reach".into(), json!("off"))].into()),
                ..Default::default()
            },
        },
    )
    .unwrap();
    let off_err = nunchiro_core::server::call_hands_with_token(
        &home,
        &tok_a,
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&off_err),
        Some(HandsRefusalCode::ReachDenied)
    );

    stop_helper.store(true, Ordering::Relaxed);
    let _ = helper_thread.join();
    let _ = nunchiro_core::server::call(&home, Request::Stop);
    let _ = server.join();
}

#[test]
fn main_app_tcc_warning_flags_any_held_grant_and_stays_read_only() {
    let clean = evaluate_tcc_report(MainAppTccGrants {
        accessibility: false,
        automation_notes: false,
        automation_system_events: false,
        calendar: false,
        reminders: false,
        unchecked: vec![],
    });
    assert!(!clean.warning);
    assert!(clean.held.is_empty());

    let leaky = evaluate_tcc_report(MainAppTccGrants {
        accessibility: true,
        automation_notes: true,
        automation_system_events: false,
        calendar: true,
        reminders: false,
        unchecked: vec![],
    });
    assert!(leaky.warning);
    assert_eq!(
        leaky.held,
        vec!["accessibility", "automation_notes", "calendar"]
    );

    // Live read-only probe must succeed without panicking or prompting.
    let live = probe_main_app_tcc();
    assert_eq!(live.warning, !live.held.is_empty());
}

#[test]
fn hands_reach_gate_enforces_private_reach_fail_closed() {
    use nunchiro_core::caps::{Reach, WebReach};
    let no_private = Reach {
        private: false,
        web: WebReach::Sealed,
        hands: false,
    };
    let err = hands::check_private_reach(Some(no_private)).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::ReachDenied)
    );
    assert!(hands::check_private_reach(None).is_err());

    let with_private = Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    };
    assert!(hands::check_private_reach(Some(with_private)).is_ok());

    // Sanity check HandsReply TccCheck serialization shape.
    let reply = HandsReply::TccCheck {
        warning: leaky_flag(),
        held: vec!["accessibility".into()],
        grants: json!({"accessibility": true}),
    };
    let val = serde_json::to_value(&reply).unwrap();
    assert_eq!(val["type"], "hands_tcc_check");
    assert_eq!(HandsReq::TccCheck.op_name(), "hands_tcc_check");
}

fn leaky_flag() -> bool {
    true
}

#[test]
fn real_unix_socket_routes_hands_requests_and_enforces_peer_signature_and_token_denials() {
    let home = TestDir::new("real-sock");
    let serve_home = home.path().to_path_buf();
    let server = std::thread::spawn(move || {
        let _ = nunchiro_core::server::serve(&serve_home);
    });
    for _ in 0..250 {
        if home.join("core.sock").exists()
            && home.join("core.token").exists()
            && nunchiro_core::server::call_hands(&home, HandsReq::Ping).is_ok()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // 1. Owner Ping, Status, Capabilities, TccCheck succeed over live core.sock.
    assert_eq!(
        nunchiro_core::server::call_hands(&home, HandsReq::Ping).unwrap(),
        HandsReply::Pong {
            protocol_version: nunchiro_wire::HANDS_PROTOCOL_VERSION
        }
    );
    assert!(matches!(
        nunchiro_core::server::call_hands(&home, HandsReq::Status).unwrap(),
        HandsReply::Status {
            available: false,
            ..
        }
    ));
    assert!(matches!(
        nunchiro_core::server::call_hands(&home, HandsReq::TccCheck).unwrap(),
        HandsReply::TccCheck { .. }
    ));

    // 2. HelperNext & HelperDone from non-helper peer are strictly REFUSED by code-signature check.
    let poll_err = nunchiro_core::server::call_hands(
        &home,
        HandsReq::HelperNext {
            helper_version: Some("0.1.0".into()),
            granted_apps: vec![],
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&poll_err),
        Some(HandsRefusalCode::PeerUntrusted),
        "expected PeerUntrusted on HelperNext from non-helper binary, got: {poll_err}"
    );
    let done_err = nunchiro_core::server::call_hands(
        &home,
        HandsReq::HelperDone {
            id: 1,
            ok: true,
            result: None,
            error: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&done_err),
        Some(HandsRefusalCode::PeerUntrusted),
        "expected PeerUntrusted on HelperDone from non-helper binary, got: {done_err}"
    );

    // 3. Outside tokens (even Full scope) are refused on all HandsReq ops.
    let (_tok, full_secret) =
        nunchiro_core::tokens::create(&home, nunchiro_core::tokens::Scope::Full, None, None)
            .unwrap();
    let tok_err = nunchiro_core::server::call_hands_with_token(
        &home,
        &full_secret,
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&tok_err),
        Some(HandsRefusalCode::PermissionDenied)
    );

    // 4. Owner shortcut allowlist round-trip and BridgeStage Exact card creation over live socket.
    let sha = "c".repeat(64);
    assert_eq!(
        nunchiro_core::server::call_hands(
            &home,
            HandsReq::ShortcutAllow {
                name: "Morning Note".into(),
                content_sha256: sha.clone(),
            },
        )
        .unwrap(),
        HandsReply::Ack
    );
    let staged = nunchiro_core::server::call_hands(
        &home,
        HandsReq::BridgeStage {
            op: "shortcut_run".into(),
            args: json!({"name": "Morning Note", "content_sha256": sha, "input": "hello"}),
            source: Some("owner cli".into()),
        },
    )
    .unwrap();
    assert!(matches!(
        staged,
        HandsReply::BridgeStaged { ref op, .. } if op == "shortcut_run"
    ));

    let _ = nunchiro_core::server::call(&home, nunchiro_core::api::Request::Stop);
    let _ = server.join();
}
