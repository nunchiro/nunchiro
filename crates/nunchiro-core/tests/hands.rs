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

// The helper of these tests is a current one.
const ACT: u32 = nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL;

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

    // Fallback without team_id/leaf_cert_sha1 must FAIL CLOSED (never return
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
    let iso_home = root.join("h");
    std::fs::create_dir_all(iso_home.join("Library/Preferences")).unwrap();
    std::fs::create_dir_all(iso_home.join("Library/Keychains")).unwrap();
    let kc = iso_home.join("Library/Keychains/test.keychain-db");
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args(["create-keychain", "-p", "testpass"])
            .arg(&kc)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args(["set-keychain-settings", "-lut", "21600"])
            .arg(&kc)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args(["unlock-keychain", "-p", "testpass"])
            .arg(&kc)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args(["list-keychains", "-d", "user", "-s"])
            .arg(&kc)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args(["default-keychain", "-d", "user", "-s"])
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

    let p12 = root.join("id.p12");
    assert!(
        Command::new("/usr/bin/openssl")
            .args(["pkcs12", "-export", "-inkey"])
            .arg(&key)
            .arg("-in")
            .arg(&cert)
            .arg("-out")
            .arg(&p12)
            .args(["-passout", "pass:testpass"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args(["import"])
            .arg(&p12)
            .args(["-k",])
            .arg(&kc)
            .args([
                "-P",
                "testpass",
                "-f",
                "pkcs12",
                "-A",
                "-T",
                "/usr/bin/codesign",
                "-T",
                "/usr/bin/security",
            ])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/security")
            .env("HOME", &iso_home)
            .args([
                "set-key-partition-list",
                "-S",
                "apple-tool:,apple:,codesign:",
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
    let sha1_upper = sha1.to_ascii_uppercase();
    let cs1 = Command::new("/usr/bin/codesign")
        .env("HOME", &iso_home)
        .args(["--force", "--options", "runtime", "--keychain"])
        .arg(&kc)
        .args(["-s", &sha1_upper])
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        cs1.status.success(),
        "codesign bin failed: {}",
        String::from_utf8_lossy(&cs1.stderr)
    );
    let cs2 = Command::new("/usr/bin/codesign")
        .env("HOME", &iso_home)
        .args(["--force", "--options", "runtime", "--keychain"])
        .arg(&kc)
        .args(["-s", &sha1_upper])
        .arg(&bundle)
        .output()
        .unwrap();
    assert!(
        cs2.status.success(),
        "codesign bundle failed: {}",
        String::from_utf8_lossy(&cs2.stderr)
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

impl hands::OutboxStageTx for NoopOutbox {
    fn stage_card(
        &mut self,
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
    fn rollback_card(&mut self, _card_id: &str) {}
    fn purge_dead_cards(&mut self) {}
}

impl hands::OutboxBridge for NoopOutbox {
    fn with_stage_tx<T>(
        &self,
        f: impl FnOnce(&mut dyn hands::OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut tx = NoopOutbox;
        f(&mut tx)
    }
    fn spend_card(&self, _effect_id: &str, _op: &str, _args_hash: &str) -> Result<String, String> {
        Ok("c1".into())
    }
    fn ask_hands_step(
        &self,
        ask: nunchiro_core::queue::OwnerAsk,
        _step: nunchiro_core::hands::step::NewStep,
    ) -> Result<String, String> {
        self.ask_hands_card(ask)
    }
    fn ask_hands_card(&self, _ask: nunchiro_core::queue::OwnerAsk) -> Result<String, String> {
        Ok("hcard-1".into())
    }
}

#[test]
fn core_under_holder_refuses_helper_next_and_helper_done() {
    let home = TestDir::new("core-holder");
    let caller = hands::HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: true,
        session_id: None,
        reach: None,
        door: hands::HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    };
    let err_next = hands::handle_request(
        &home,
        &caller,
        HandsReq::HelperNext {
            helper_version: Some("0.1.0".into()),
            granted_apps: vec![],
            protocol_version: Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            kill_switch_ready: None,
            control_only: false,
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
    // Staging parent must be enforced to 0700.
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

    // Ancestor symlink must be refused fail-closed.
    let real_parent = root.join("RealSupport");
    std::fs::create_dir_all(&real_parent).unwrap();
    let sym_ancestor = root.join("SymSupport");
    std::os::unix::fs::symlink(&real_parent, &sym_ancestor).unwrap();
    let under_sym = sym_ancestor.join("Nunchiro/Nunchiro Hands.app");
    assert!(
        stage_bundle_with(&src, &under_sym, &ops).is_err(),
        "ancestor symlink in staging path must be refused"
    );

    // Internal symlink copied into staged temp bundle must be rejected.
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

    // Existing regular file at dest_bundle must rotate/clean backup without ENOTDIR.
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
            let _ = b.next_with_protocol(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Some(ACT),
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
    let offline = broker.run(
        "calendar_list",
        json!({}),
        &nunchiro_core::hands::gate::Authority::Reach,
        Duration::from_millis(50),
    );
    assert_eq!(
        HandsRefusalCode::parse(&offline.unwrap_err()),
        Some(HandsRefusalCode::HelperOffline)
    );

    // Spawn simulated verified helper polling `next` and answering `done`.
    let helper_home = home.path().to_path_buf();
    let helper_thread = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        for _ in 0..2 {
            if let Some(job) = b.next_with_protocol(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Some(ACT),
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
        .run(
            "calendar_list",
            json!({}),
            &nunchiro_core::hands::gate::Authority::Reach,
            Duration::from_secs(2),
        )
        .unwrap();
    assert_eq!(res["events"][0]["title"], "Standup");

    // Write via Effect State Machine: stage -> approve via real Outbox answer -> execute -> Applied.
    // (`approve_and_ready_effect_for_test` is gated `#[cfg(test)]` and not exposed here.)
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
        // Asks until a job comes, as the real helper does.
        let next = || loop {
            let wait = Duration::from_secs(2);
            if let Some(job) = b.next_with_protocol(Some("0.1.0".into()), vec![], Some(ACT), wait) {
                break job.id;
            }
        };
        // Take 8 jobs (QUEUE_MAX) and intentionally stall without replying.
        let stale_ids: Vec<u64> = (0..8)
            .map(|_| {
                let id = next();
                took_h.fetch_add(1, Ordering::SeqCst);
                id
            })
            .collect();
        // Take 9th job and answer it normally.
        let _ = b.done(next(), Ok(json!({"recovered": true})));
        // Late done for an already timed-out job must be rejected (not leaked into done map).
        assert!(
            b.done(stale_ids[0], Ok(json!({"late": true}))).is_err(),
            "late done for timed-out job must be rejected"
        );
    });

    for _ in 0..50 {
        if broker.status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // All at once: the time of a job also covers the helper's way to it, and a busy machine needs more than a moment there.
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                let res = broker.run(
                    "calendar_list",
                    json!({}),
                    &nunchiro_core::hands::gate::Authority::Reach,
                    Duration::from_secs(1),
                );
                assert_eq!(res.unwrap_err(), hands::broker::MAY_HAVE_RUN);
            });
        }
    });
    assert_eq!(took.load(Ordering::SeqCst), 8);

    // 9th job must NOT wedge with "queue is busy"!
    let res = broker
        .run(
            "calendar_list",
            json!({}),
            &nunchiro_core::hands::gate::Authority::Reach,
            Duration::from_secs(2),
        )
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

    let home = TestDir::new("outbox");
    let mut server = spawn_hands_server(&home);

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
                Request::Session(nunchiro_core::api::SessionReq::Read {
                    id: sid.to_string(),
                    after: 0,
                }),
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
            Request::Session(nunchiro_core::api::SessionReq::Start {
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
                    permission_mode: None,
                },
            }),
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
    server = spawn_hands_server(&home);

    // Start simulated helper polling the broker.
    let helper_home = home.path().to_path_buf();
    let exec_count = Arc::new(AtomicUsize::new(0));
    let exec_count_h = Arc::clone(&exec_count);
    let stop_helper = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_helper_h = Arc::clone(&stop_helper);
    let helper_thread = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        while !stop_helper_h.load(Ordering::Relaxed) {
            if let Some(job) = b.next_with_protocol(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Some(ACT),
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

    // Relayed peer (`argv = [..., "machine", "relay"]`) must be refused server-side.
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

    // Token-originated session (even with `private: true` Reach) must be refused when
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

    // Live Reach revocation: update bot-a reach.json to `private: false` -> immediately refused.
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
    // Restore bot-a `private: true` for Outbox approval and concurrency checks.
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

    // Stage as Seat A -> approve via real Window WebSocket Outbox answer -> execute once succeeds ->
    // concurrent/second execute fails -> cross-session execute (Seat B) fails.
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

    // Approve card via real Window WebSocket (`Request::WindowAuth` -> `Answer AllowOnce confirmed`).
    let ws_resp = window_ws_answer(&home, &card_id, json!({"type": "allow_once"}));
    assert!(
        ws_resp.get("Ok").is_some(),
        "expected window answer Ok, got: {ws_resp}"
    );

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

    // CARDS_MAX rollback: fill 20 waiting cards, then 21st BridgeStage fails and leaks 0 Pending records.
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

    // Turning `life.reach` off immediately denies Seat A.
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
    let server = spawn_hands_server(&home);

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
            protocol_version: Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            kill_switch_ready: None,
            control_only: false,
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

fn spawn_hands_server(home: &Path) -> std::thread::JoinHandle<()> {
    let serve_home = home.to_path_buf();
    let handle = std::thread::spawn(move || {
        let _ = nunchiro_core::server::serve_recording(&serve_home);
    });
    for _ in 0..250 {
        if home.join("core.sock").exists()
            && home.join("core.token").exists()
            && nunchiro_core::server::call_hands(home, HandsReq::Ping).is_ok()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    handle
}

fn window_ws_answer(home: &Path, item_id: &str, answer: serde_json::Value) -> serde_json::Value {
    use nunchiro_core::api::{Reply, Request};
    use tungstenite::client::IntoClientRequest;
    let Reply::WindowAuth { port, token: wtok } =
        nunchiro_core::server::call(home, Request::WindowAuth).unwrap()
    else {
        panic!("expected WindowAuth");
    };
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
    let msg = json!({
        "id": 1,
        "request": {
            "op": "answer",
            "item": item_id,
            "answer": answer,
            "confirmed": true
        }
    });
    ws.send(tungstenite::Message::Text(msg.to_string().into()))
        .unwrap();
    loop {
        let frame = ws.read().unwrap();
        if let tungstenite::Message::Text(txt) = frame
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt)
            && v["id"] == 1
        {
            return v["response"].clone();
        }
    }
}

fn raw_queue_has_card(home: &Path, card_id: &str) -> bool {
    let path = home.join("queue.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    val.get("owner")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|arr| arr.iter().any(|item| item["id"].as_str() == Some(card_id)))
}

fn stage_cal_event(home: &Path, args: &serde_json::Value) -> (String, String) {
    let HandsReply::BridgeStaged {
        card_id, effect_id, ..
    } = nunchiro_core::server::call_hands(
        home,
        HandsReq::BridgeStage {
            op: "calendar_create".into(),
            args: args.clone(),
            source: None,
        },
    )
    .unwrap()
    else {
        panic!("expected BridgeStaged");
    };
    (card_id, effect_id)
}

#[test]
fn outbox_restart_clock_step_and_cross_session_stage_recovery() {
    use nunchiro_core::api::Request;
    use nunchiro_core::outbox::effect::{EffectState, EffectStore};
    use nunchiro_core::queue::{OwnerAsk, Queue};

    let home = TestDir::new("recov");
    let mut server = spawn_hands_server(&home);

    let args = json!({"summary": "Restart Recovery", "startTime": "2026-12-16T10:00:00", "endTime": "2026-12-16T11:00:00"});
    let (card_1, eff_1) = stage_cal_event(&home, &args);
    assert!(raw_queue_has_card(&home, &card_1));

    // Simulate restart: core exits, then boots again (`recover_after_restart` + queue reload).
    let _ = nunchiro_core::server::call(&home, Request::Exit);
    let _ = server.join();
    server = spawn_hands_server(&home);

    assert!(matches!(
        EffectStore::open(&home).unwrap().get(&eff_1).map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "restarted"
    ));
    assert!(
        !raw_queue_has_card(&home, &card_1),
        "dead Outbox card whose effect was refused on restart must be purged from queue.json"
    );

    // Re-staging the exact same call must create a fresh live card + effect (not wedge).
    let (card_2, eff_2) = stage_cal_event(&home, &args);
    assert_ne!(card_2, card_1);
    assert_ne!(eff_2, eff_1);
    assert!(matches!(
        EffectStore::open(&home)
            .unwrap()
            .get(&eff_2)
            .map(|r| &r.state),
        Some(EffectState::Pending { .. })
    ));

    // Approve via real Window WebSocket, wait out UndoWindow, and execute through simulated helper.
    assert!(
        window_ws_answer(&home, &card_2, json!({"type": "allow_once"}))
            .get("Ok")
            .is_some()
    );
    std::thread::sleep(Duration::from_millis(nunchiro_core::outbox::UNDO_MS + 300));

    let helper_home = home.path().to_path_buf();
    let helper = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        if let Some(job) = b.next_with_protocol(
            Some("0.1.0".into()),
            vec!["com.apple.iCal".into()],
            Some(ACT),
            Duration::from_secs(3),
        ) {
            let _ = b.done(job.id, Ok(json!({"event": {"id": "ev-recovered"}})));
        }
    });
    for _ in 0..50 {
        if hands::broker::for_home(&home).status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let executed = nunchiro_core::server::call_hands(
        &home,
        HandsReq::BridgeExecute {
            effect_id: eff_2,
            op: "calendar_create".into(),
            args: args.clone(),
        },
    )
    .unwrap();
    assert!(matches!(
        executed,
        HandsReply::BridgeResult { ref data, .. } if data["event"]["id"] == "ev-recovered"
    ));
    let _ = helper.join();

    // Clock-step-back recovery: push `last_wall_ms` into the future so `check_clock` trips on approve.
    let clk_args = json!({"summary": "Clock Step", "startTime": "2026-12-16T12:00:00", "endTime": "2026-12-16T13:00:00"});
    let (card_clk, eff_clk) = stage_cal_event(&home, &clk_args);
    let eff_path = home.join(nunchiro_core::outbox::effect::EFFECTS_FILE);
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&eff_path).unwrap()).unwrap();
    disk["last_wall_ms"] = json!(nunchiro_core::queue::now_ms() + 120_000);
    atomic_write_json(&eff_path, &disk);

    assert!(
        window_ws_answer(&home, &card_clk, json!({"type": "allow_once"}))
            .get("Err")
            .is_some()
    );
    assert!(
        !raw_queue_has_card(&home, &card_clk),
        "clock-step refusal must purge the dead Outbox card from raw queue.json"
    );
    let (card_clk2, eff_clk2) = stage_cal_event(&home, &clk_args);
    assert_ne!(card_clk2, card_clk);
    assert_ne!(eff_clk2, eff_clk);
    assert!(matches!(
        EffectStore::open(&home)
            .unwrap()
            .get(&eff_clk2)
            .map(|r| &r.state),
        Some(EffectState::Pending { .. })
    ));

    // Cross-session dedupe: two distinct sessions staging the same call get distinct cards/effects.
    let q_home = TestDir::new("xdedup");
    let mut q = Queue::open(&q_home).unwrap();
    let shown = nunchiro_core::outbox::check("calendar_create", &args).unwrap();
    let hash = nunchiro_core::approval::outward_call_hash("calendar_create", &args);
    let make_ask = |from: &str, eid: &str| OwnerAsk::Outward {
        tool: "calendar_create".into(),
        args: args.clone(),
        source: None,
        new_domains: vec![],
        from: from.into(),
        hash: hash.clone(),
        yes_at: None,
        lines: shown.lines.clone(),
        effect: Some(shown.effect.clone()),
        effect_id: Some(eid.into()),
    };
    let cid_a = q.ask_owner("seat-a", make_ask("seat-a", "eff-a")).unwrap();
    let cid_b = q.ask_owner("seat-b", make_ask("seat-b", "eff-b")).unwrap();
    assert_ne!(cid_a, cid_b);
    assert_eq!(q.owner_items().len(), 2);

    let _ = nunchiro_core::server::call(&home, Request::Stop);
    let _ = server.join();
}

#[test]
fn linked_outward_card_transitions_undo_late_undo_deny_lapse_and_expiry() {
    use nunchiro_core::api::Request;
    use nunchiro_core::outbox::effect::{EffectState, EffectStore};
    use nunchiro_core::queue::{OwnerAsk, Queue};

    let home = TestDir::new("trans");
    let server = spawn_hands_server(&home);

    // 1. Owner deny -> Refused("owner_denied").
    let (deny_card, deny_eff) = stage_cal_event(
        &home,
        &json!({"summary": "Deny Me", "startTime": "2026-12-17T09:00:00", "endTime": "2026-12-17T10:00:00"}),
    );
    assert!(
        window_ws_answer(&home, &deny_card, json!({"type": "deny"}))
            .get("Ok")
            .is_some()
    );
    assert!(!raw_queue_has_card(&home, &deny_card));
    assert!(matches!(
        EffectStore::open(&home).unwrap().get(&deny_eff).map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "owner_denied"
    ));

    // 2. Normal Undo during UndoWindow -> Refused("undone").
    let (undo_card, undo_eff) = stage_cal_event(
        &home,
        &json!({"summary": "Undo Me", "startTime": "2026-12-17T11:00:00", "endTime": "2026-12-17T12:00:00"}),
    );
    assert!(
        window_ws_answer(&home, &undo_card, json!({"type": "allow_once"}))
            .get("Ok")
            .is_some()
    );
    assert!(matches!(
        EffectStore::open(&home)
            .unwrap()
            .get(&undo_eff)
            .map(|r| &r.state),
        Some(EffectState::UndoWindow { .. })
    ));
    assert!(
        window_ws_answer(&home, &undo_card, json!({"type": "deny"}))
            .get("Ok")
            .is_some()
    );
    assert!(!raw_queue_has_card(&home, &undo_card));
    assert!(matches!(
        EffectStore::open(&home).unwrap().get(&undo_eff).map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "undone"
    ));

    // 3. Late Undo when effect already ticked from UndoWindow -> Ready before Undo runs.
    let (late_card, late_eff) = stage_cal_event(
        &home,
        &json!({"summary": "Late Undo", "startTime": "2026-12-17T13:00:00", "endTime": "2026-12-17T14:00:00"}),
    );
    assert!(
        window_ws_answer(&home, &late_card, json!({"type": "allow_once"}))
            .get("Ok")
            .is_some()
    );
    let eff_path = home.join(nunchiro_core::outbox::effect::EFFECTS_FILE);
    let now = nunchiro_core::queue::now_ms();
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&eff_path).unwrap()).unwrap();
    for r in disk["records"].as_array_mut().unwrap() {
        if r["id"] == late_eff {
            r["state"] = json!({"Ready": {"ready_at": now, "expires_at": now + nunchiro_core::outbox::SPEND_MS}});
        }
    }
    atomic_write_json(&eff_path, &disk);
    let late_resp = window_ws_answer(&home, &late_card, json!({"type": "deny"}));
    assert!(
        late_resp.get("Ok").is_some(),
        "late Undo on Ready effect must succeed: {late_resp}"
    );
    assert!(!raw_queue_has_card(&home, &late_card));
    assert!(matches!(
        EffectStore::open(&home).unwrap().get(&late_eff).map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "undone"
    ));

    let _ = nunchiro_core::server::call(&home, Request::Stop);
    let _ = server.join();

    // 4. Lapse (10 min spend window) & 5. 24 h expiry sync linked EffectStore records.
    let q_home = TestDir::new("lapsex");
    let mut q = Queue::open(&q_home).unwrap();
    let t0 = nunchiro_core::queue::now_ms();
    let make_pair = |q: &mut Queue, summary: &str, eid: &str, at: u64| {
        let a = json!({"summary": summary, "startTime": "2026-12-18T10:00:00", "endTime": "2026-12-18T11:00:00"});
        let shown = nunchiro_core::outbox::check("calendar_create", &a).unwrap();
        let hash = nunchiro_core::approval::outward_call_hash("calendar_create", &a);
        let cid = q
            .ask_owner(
                "owner",
                OwnerAsk::Outward {
                    tool: "calendar_create".into(),
                    args: a,
                    source: None,
                    new_domains: vec![],
                    from: "owner".into(),
                    hash: hash.clone(),
                    yes_at: None,
                    lines: shown.lines,
                    effect: Some(shown.effect.clone()),
                    effect_id: Some(eid.into()),
                },
            )
            .unwrap();
        let bind = hands::effect_binding_hash("owner", &cid, "calendar_create", &hash);
        EffectStore::with_lock(&q_home, |s| {
            s.stage(
                eid.into(),
                shown.effect.target,
                "calendar_create".into(),
                hash.clone(),
                bind,
                1,
                at,
            )
        })
        .unwrap();
        (cid, hash)
    };

    let (lapse_cid, lapse_hash) = make_pair(&mut q, "Lapse Event", "eff-lapse", t0);
    EffectStore::with_lock(&q_home, |s| s.approve("eff-lapse", t0 + 10)).unwrap();
    q.outbox_yes(&lapse_cid, Some(t0 + 10));
    let t_ripe = t0 + 10 + nunchiro_core::outbox::UNDO_MS;
    assert_eq!(
        q.outbox_ripe(
            t_ripe,
            nunchiro_core::outbox::UNDO_MS,
            nunchiro_core::outbox::SPEND_MS,
            |_| vec![]
        )
        .unwrap()
        .len(),
        1
    );
    assert!(matches!(
        EffectStore::open(&q_home)
            .unwrap()
            .get("eff-lapse")
            .map(|r| &r.state),
        Some(EffectState::Ready { .. })
    ));
    let t_lapse = t_ripe + nunchiro_core::outbox::SPEND_MS;
    assert_eq!(q.outbox_lapsed(t_lapse).len(), 1);
    assert!(
        q.outbox_spend_for_effect(
            "owner",
            "eff-lapse",
            "calendar_create",
            &lapse_hash,
            t_lapse
        )
        .is_none()
    );
    assert!(matches!(
        EffectStore::open(&q_home).unwrap().get("eff-lapse").map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "lapsed"
    ));

    let _ = make_pair(&mut q, "Expire Event", "eff-expire", t_lapse + 10);
    let t_exp = t_lapse + nunchiro_core::outbox::EXPIRE_MS + 1_000;
    let gone = q
        .expire_owner(t_exp, nunchiro_core::outbox::EXPIRE_MS, |i| {
            matches!(i.owner, Some(OwnerAsk::Outward { yes_at: None, .. }))
        })
        .unwrap();
    assert_eq!(gone.len(), 1);
    assert!(matches!(
        EffectStore::open(&q_home).unwrap().get("eff-expire").map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "expired"
    ));
}

#[test]
fn shortcut_post_start_failure_transitions_effect_to_unknown_and_blocks_resource() {
    use nunchiro_core::outbox::effect::{EffectState, EffectStore, ReconcileOutcome};

    let home = TestDir::new("sc-unk");
    let sha = "d".repeat(64);
    ShortcutStore::with_lock(&home, |s| s.allow("Deploy", &sha, 1000)).unwrap();
    let args = json!({"name": "Deploy", "content_sha256": sha});

    let helper_home = home.path().to_path_buf();
    let helper = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        for reply in [
            Err("shortcut_run_ambiguous: timed out after 30s".to_string()),
            Err("shortcut_run_ambiguous: failed after start (exit 1): partial".to_string()),
            Err("hands_shortcut_hash_unavailable: sealed behind FDA".to_string()),
        ] {
            if let Some(job) = b.next_with_protocol(
                Some("0.1.0".into()),
                vec!["com.apple.shortcuts".into()],
                Some(ACT),
                Duration::from_secs(3),
            ) {
                let _ = b.done(job.id, reply);
            }
        }
    });
    for _ in 0..50 {
        if hands::broker::for_home(&home).status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let run_one = |t: u64| {
        let staged = hands::stage_effect_only(&home, "shortcut_run", &args, t).unwrap();
        EffectStore::with_lock(&home, |s| {
            s.approve(&staged.effect_id, t + 1)?;
            s.tick(t + 1 + nunchiro_core::outbox::UNDO_MS)?;
            Ok(())
        })
        .unwrap();
        let res = hands::execute_staged_effect(
            &home,
            &staged.effect_id,
            "shortcut_run",
            &args,
            &staged.binding_hash,
            1,
            t + 2 + nunchiro_core::outbox::UNDO_MS,
            Duration::from_secs(2),
        );
        (staged, res)
    };

    for (t, rec_t) in [(10_000, 50_000), (60_000, 100_000)] {
        let (s, r) = run_one(t);
        assert_eq!(
            HandsRefusalCode::parse(&r.unwrap_err()),
            Some(HandsRefusalCode::EffectBlocked)
        );
        let st = EffectStore::open(&home).unwrap();
        assert!(matches!(
            st.get(&s.effect_id).map(|r| &r.state),
            Some(EffectState::Unknown { .. })
        ));
        assert!(st.resource_blocked(&s.resource));
        EffectStore::with_lock(&home, |e| {
            e.reconcile_unknown(&s.effect_id, ReconcileOutcome::Refused, rec_t)
        })
        .unwrap();
    }

    // Pre-start failure (FDA hash unavailable) -> clean Refused (does not block resource).
    let (s3, r3) = run_one(110_000);
    assert!(r3.is_err());
    let st3 = EffectStore::open(&home).unwrap();
    assert!(matches!(
        st3.get(&s3.effect_id).map(|r| &r.state),
        Some(EffectState::Refused { .. })
    ));
    assert!(!st3.resource_blocked(&s3.resource));
    let _ = helper.join();
}

#[test]
fn parallel_bridge_stage_preserves_all_cards_without_clock_false_positives() {
    use nunchiro_core::api::Request;
    use nunchiro_core::outbox::effect::EffectStore;
    use std::sync::{Arc, Barrier};

    const WORKERS: usize = 12;
    const ROUNDS: usize = 4;

    for round in 0..ROUNDS {
        let home = TestDir::new(&format!("par-stage-{round}"));
        let server = spawn_hands_server(&home);
        let barrier = Arc::new(Barrier::new(WORKERS));
        let mut handles = Vec::with_capacity(WORKERS);
        for i in 0..WORKERS {
            let h = home.path().to_path_buf();
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let args = json!({
                    "summary": format!("Parallel Event r{round}-w{i}"),
                    "startTime": format!("2026-12-20T{:02}:00:00", 8 + (i % 12)),
                    "endTime": format!("2026-12-20T{:02}:30:00", 8 + (i % 12)),
                });
                b.wait();
                nunchiro_core::server::call_hands(
                    &h,
                    HandsReq::BridgeStage {
                        op: "calendar_create".into(),
                        args,
                        source: Some(format!("worker-{i}")),
                    },
                )
            }));
        }
        let mut staged = Vec::with_capacity(WORKERS);
        for (i, handle) in handles.into_iter().enumerate() {
            let res = handle.join().unwrap();
            let reply = res.unwrap_or_else(|e| {
                panic!("round {round} worker {i} BridgeStage failed: {e}");
            });
            let HandsReply::BridgeStaged {
                card_id, effect_id, ..
            } = reply
            else {
                panic!("expected BridgeStaged, got {reply:?}");
            };
            staged.push((card_id, effect_id));
        }

        let store = EffectStore::open(&home).unwrap();
        for (i, (card_id, effect_id)) in staged.iter().enumerate() {
            assert!(
                raw_queue_has_card(&home, card_id),
                "round {round} worker {i}: returned card_id {card_id} missing from raw queue.json"
            );
            assert!(
                store.is_live(effect_id),
                "round {round} worker {i}: returned effect_id {effect_id} not live in EffectStore"
            );
        }

        let _ = nunchiro_core::server::call(&home, Request::Stop);
        let _ = server.join();
    }
}

#[test]
fn staging_card_at_undo_window_boundary_has_no_clock_false_positive() {
    use nunchiro_core::api::Request;
    use nunchiro_core::outbox::effect::{EffectState, EffectStore};
    use std::time::Instant;

    let home = TestDir::new("undo-bound");
    let server = spawn_hands_server(&home);

    let args_a = json!({
        "summary": "Boundary Card A",
        "startTime": "2026-12-21T09:00:00",
        "endTime": "2026-12-21T09:30:00"
    });
    let (card_a, eff_a) = stage_cal_event(&home, &args_a);
    assert!(
        window_ws_answer(&home, &card_a, json!({"type": "allow_once"}))
            .get("Ok")
            .is_some()
    );
    let approved_at = Instant::now();

    // Sleep until just before the undo window closes, then stage B cards concurrently across it.
    let target_wait = Duration::from_millis(nunchiro_core::outbox::UNDO_MS.saturating_sub(250));
    if let Some(rem) = target_wait.checked_sub(approved_at.elapsed()) {
        std::thread::sleep(rem);
    }

    let mut staged_b = Vec::new();
    for wave in 0..5 {
        let mut wave_handles = Vec::new();
        for j in 0..2 {
            let h = home.path().to_path_buf();
            let idx = wave * 2 + j;
            wave_handles.push(std::thread::spawn(move || {
                let args_b = json!({
                    "summary": format!("Boundary Card B-{idx}"),
                    "startTime": format!("2026-12-21T{:02}:00:00", 10 + idx),
                    "endTime": format!("2026-12-21T{:02}:30:00", 10 + idx),
                });
                nunchiro_core::server::call_hands(
                    &h,
                    HandsReq::BridgeStage {
                        op: "calendar_create".into(),
                        args: args_b,
                        source: None,
                    },
                )
            }));
        }
        for (j, handle) in wave_handles.into_iter().enumerate() {
            let reply = handle.join().unwrap().unwrap_or_else(|e| {
                panic!("wave {wave} lane {j} BridgeStage at undo boundary failed: {e}");
            });
            let HandsReply::BridgeStaged {
                card_id, effect_id, ..
            } = reply
            else {
                panic!("expected BridgeStaged");
            };
            staged_b.push((card_id, effect_id));
        }
        std::thread::sleep(Duration::from_millis(120));
    }

    // Wait for the 1-second server tick to advance card A to Ready (fail fast if refused).
    for _ in 0..80 {
        let state = EffectStore::open(&home)
            .unwrap()
            .get(&eff_a)
            .map(|r| r.state.clone());
        match state {
            Some(EffectState::Ready { .. }) => break,
            Some(EffectState::Refused { reason, .. }) => {
                panic!("approved card A was unexpectedly refused: {reason}");
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }

    let store = EffectStore::open(&home).unwrap();
    assert!(
        matches!(
            store.get(&eff_a).map(|r| &r.state),
            Some(EffectState::Ready { .. })
        ),
        "approved card A must be Ready after undo window, got: {:?}",
        store.get(&eff_a).map(|r| &r.state)
    );
    for (card_id, effect_id) in &staged_b {
        assert!(
            raw_queue_has_card(&home, card_id),
            "staged card {card_id} missing from raw queue.json"
        );
        assert!(
            matches!(
                store.get(effect_id).map(|r| &r.state),
                Some(EffectState::Pending { .. })
            ),
            "staged effect {effect_id} must remain Pending, got: {:?}",
            store.get(effect_id).map(|r| &r.state)
        );
    }

    let _ = nunchiro_core::server::call(&home, Request::Stop);
    let _ = server.join();
}

#[test]
fn bridge_stage_reuse_accepts_same_binding_and_refuses_mismatched_binding() {
    use nunchiro_core::caps::{Reach, WebReach};
    use nunchiro_core::outbox::effect::EffectStore;
    use std::cell::RefCell;

    struct ReuseBridge {
        reused_card: String,
        reused_effect: String,
        rolled_back: RefCell<Vec<String>>,
    }

    struct ReuseTx<'a>(&'a ReuseBridge);

    impl hands::OutboxStageTx for ReuseTx<'_> {
        fn stage_card(
            &mut self,
            _op: &str,
            _args: &serde_json::Value,
            _source: Option<&str>,
            effect_id: &str,
        ) -> Result<hands::StagedCard, String> {
            if self.0.rolled_back.borrow().is_empty() {
                Ok(hands::StagedCard {
                    card_id: self.0.reused_card.clone(),
                    effect_id: self.0.reused_effect.clone(),
                    reused: true,
                })
            } else {
                Ok(hands::StagedCard {
                    card_id: "card-replacement".into(),
                    effect_id: effect_id.into(),
                    reused: false,
                })
            }
        }
        fn rollback_card(&mut self, card_id: &str) {
            self.0.rolled_back.borrow_mut().push(card_id.to_string());
        }
        fn purge_dead_cards(&mut self) {}
    }

    impl hands::OutboxBridge for ReuseBridge {
        fn with_stage_tx<T>(
            &self,
            f: impl FnOnce(&mut dyn hands::OutboxStageTx) -> Result<T, String>,
        ) -> Result<T, String> {
            let mut tx = ReuseTx(self);
            f(&mut tx)
        }
        fn spend_card(
            &self,
            _effect_id: &str,
            _op: &str,
            _args_hash: &str,
        ) -> Result<String, String> {
            Ok(self.reused_card.clone())
        }
        fn ask_hands_step(
            &self,
            ask: nunchiro_core::queue::OwnerAsk,
            _step: nunchiro_core::hands::step::NewStep,
        ) -> Result<String, String> {
            self.ask_hands_card(ask)
        }
        fn ask_hands_card(&self, _ask: nunchiro_core::queue::OwnerAsk) -> Result<String, String> {
            Ok("hcard-reuse".into())
        }
    }

    let home = TestDir::new("reuse-bind");
    let args = json!({
        "summary": "Reuse Check",
        "startTime": "2026-12-22T10:00:00",
        "endTime": "2026-12-22T11:00:00"
    });
    let op = "calendar_create";
    let args_hash = nunchiro_core::approval::outward_call_hash(op, &args);
    let shown = nunchiro_core::outbox::check(op, &args).unwrap();
    let bind_a = hands::effect_binding_hash("seat-a", "card-1", op, &args_hash);
    EffectStore::with_lock(&home, |s| {
        s.stage(
            "eff-live".into(),
            shown.effect.target,
            op.into(),
            args_hash.clone(),
            bind_a,
            1,
            nunchiro_core::queue::now_ms(),
        )
    })
    .unwrap();

    let make_caller = |sid: &str| hands::HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some(sid.into()),
        reach: Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }),
        door: hands::HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };

    let bridge = ReuseBridge {
        reused_card: "card-1".into(),
        reused_effect: "eff-live".into(),
        rolled_back: RefCell::new(Vec::new()),
    };

    // 1. Same caller & binding: reuses the live card and effect without creating a new record.
    let reused = hands::handle_request(
        &home,
        &make_caller("seat-a"),
        HandsReq::BridgeStage {
            op: op.into(),
            args: args.clone(),
            source: None,
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        reused,
        HandsReply::BridgeStaged { ref card_id, ref effect_id, .. }
            if card_id == "card-1" && effect_id == "eff-live"
    ));
    assert_eq!(EffectStore::open(&home).unwrap().records().len(), 1);

    // 2. Different caller (mismatched binding hash): refused fail-closed with EffectBlocked.
    let mismatch_err = hands::handle_request(
        &home,
        &make_caller("seat-b"),
        HandsReq::BridgeStage {
            op: op.into(),
            args: args.clone(),
            source: None,
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&mismatch_err),
        Some(HandsRefusalCode::EffectBlocked),
        "mismatched binding must be refused, got: {mismatch_err}"
    );

    // 3. Stale/dead reused effect: rolls back old card and stages a fresh replacement.
    EffectStore::with_lock(&home, |s| {
        s.refuse("eff-live", nunchiro_core::queue::now_ms(), "owner_denied")
    })
    .unwrap();
    let replaced = hands::handle_request(
        &home,
        &make_caller("seat-a"),
        HandsReq::BridgeStage {
            op: op.into(),
            args,
            source: None,
        },
        &bridge,
    )
    .unwrap();
    assert_eq!(bridge.rolled_back.borrow().as_slice(), &["card-1"]);
    let HandsReply::BridgeStaged {
        card_id, effect_id, ..
    } = replaced
    else {
        panic!("expected BridgeStaged");
    };
    assert_eq!(card_id, "card-replacement");
    assert_ne!(effect_id, "eff-live");
    assert!(EffectStore::open(&home).unwrap().is_live(&effect_id));
}

#[test]
fn sync_ripe_clock_step_purges_dead_linked_cards_from_queue_json() {
    use nunchiro_core::outbox::effect::{EffectState, EffectStore};
    use nunchiro_core::queue::{OwnerAsk, Queue};

    let home = TestDir::new("ripe-clk");
    let mut q = Queue::open(&home).unwrap();
    let t0 = nunchiro_core::queue::now_ms();
    let stage_pair = |q: &mut Queue, summary: &str, eid: &str, at: u64| {
        let a = json!({"summary": summary, "startTime": "2026-12-23T10:00:00", "endTime": "2026-12-23T11:00:00"});
        let shown = nunchiro_core::outbox::check("calendar_create", &a).unwrap();
        let hash = nunchiro_core::approval::outward_call_hash("calendar_create", &a);
        let cid = q
            .ask_owner(
                "owner",
                OwnerAsk::Outward {
                    tool: "calendar_create".into(),
                    args: a,
                    source: None,
                    new_domains: vec![],
                    from: "owner".into(),
                    hash: hash.clone(),
                    yes_at: None,
                    lines: shown.lines,
                    effect: Some(shown.effect.clone()),
                    effect_id: Some(eid.into()),
                },
            )
            .unwrap();
        let bind = hands::effect_binding_hash("owner", &cid, "calendar_create", &hash);
        EffectStore::with_lock(&home, |s| {
            s.stage(
                eid.into(),
                shown.effect.target,
                "calendar_create".into(),
                hash,
                bind,
                1,
                at,
            )
        })
        .unwrap();
        cid
    };

    let card_ripe = stage_pair(&mut q, "Ripe Card", "eff-ripe-clk", t0);
    let card_wait = stage_pair(&mut q, "Waiting Card", "eff-wait-clk", t0 + 1);
    EffectStore::with_lock(&home, |s| s.approve("eff-ripe-clk", t0 + 2)).unwrap();
    q.outbox_yes(&card_ripe, Some(t0 + 2));

    // Push EffectStore `last_wall_ms` far into the future so `sync_ripe_outward_effects` trips
    // a real backward clock step and expires all live permits.
    let eff_path = home.join(nunchiro_core::outbox::effect::EFFECTS_FILE);
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&eff_path).unwrap()).unwrap();
    disk["last_wall_ms"] = json!(t0 + 600_000);
    std::fs::write(&eff_path, serde_json::to_vec(&disk).unwrap()).unwrap();

    let t_ripe = t0 + 2 + nunchiro_core::outbox::UNDO_MS;
    let ripe = q
        .outbox_ripe(
            t_ripe,
            nunchiro_core::outbox::UNDO_MS,
            nunchiro_core::outbox::SPEND_MS,
            |_| vec![],
        )
        .unwrap();
    assert!(
        ripe.is_empty(),
        "outbox_ripe must not return a card whose linked effect died on clock step"
    );

    // Both effects must be refused with clock_moved_back, and waiting card must already be purged
    // from raw queue.json and ripe card purged from outbox_approved.
    let st = EffectStore::open(&home).unwrap();
    assert!(matches!(
        st.get("eff-wait-clk").map(|r| &r.state),
        Some(EffectState::Refused { reason, .. }) if reason == "clock_moved_back"
    ));
    assert!(!q.outbox_approved(&card_ripe));
    assert!(
        !raw_queue_has_card(&home, &card_wait),
        "sync_ripe clock step must not leave dead waiting card in raw queue.json"
    );
}

fn atomic_write_json(path: &std::path::Path, val: &serde_json::Value) {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(val).unwrap()).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

#[test]
fn unreadable_effect_store_does_not_purge_linked_outward_cards() {
    use nunchiro_core::outbox::effect::EffectStore;
    use nunchiro_core::queue::{OwnerAsk, Queue};

    let home = TestDir::new("unreadable-eff");
    let mut q = Queue::open(&home).unwrap();
    let args = json!({"summary": "Keep Waiting", "startTime": "2026-12-18T10:00:00", "endTime": "2026-12-18T11:00:00"});
    let shown = nunchiro_core::outbox::check("calendar_create", &args).unwrap();
    let hash = nunchiro_core::approval::outward_call_hash("calendar_create", &args);
    let t0 = nunchiro_core::queue::now_ms();
    let card_id = q
        .ask_owner(
            "owner",
            OwnerAsk::Outward {
                tool: "calendar_create".into(),
                args,
                source: None,
                new_domains: vec![],
                from: "owner".into(),
                hash: hash.clone(),
                yes_at: None,
                lines: shown.lines,
                effect: Some(shown.effect.clone()),
                effect_id: Some("eff-unreadable".into()),
            },
        )
        .unwrap();
    let bind = hands::effect_binding_hash("owner", &card_id, "calendar_create", &hash);
    EffectStore::with_lock(&home, |s| {
        s.stage(
            "eff-unreadable".into(),
            shown.effect.target,
            "calendar_create".into(),
            hash,
            bind,
            1,
            t0,
        )
    })
    .unwrap();

    // Simulate a transient torn/corrupt read of outbox-effects.json.
    let eff_path = home.join(nunchiro_core::outbox::effect::EFFECTS_FILE);
    std::fs::write(&eff_path, b"").unwrap();

    assert_eq!(q.tick_and_purge_effect_cards().unwrap(), 0);
    assert_eq!(q.purge_dead_effect_cards().unwrap(), 0);
    assert!(
        raw_queue_has_card(&home, &card_id),
        "unreadable effect store must not drop live waiting Outward cards"
    );
}
