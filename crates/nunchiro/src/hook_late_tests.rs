//! The time that the outward hook takes when the core is late.
use serde_json::json;
use std::{io::*, os::unix::net::UnixListener, path::Path, process::Command, thread};
use std::{time::Duration, time::Instant};

/// Codex runs the tool when its hook is late. So the question to the core and the held card together end when a card
/// alone would: with a core that answers late, and with one that never does. The hold is 2 s here, not 12 hours.
/// The hook reads its session from the environment, so it runs in a child: this same test, with that home set.
#[test]
fn a_late_core_does_not_make_the_hook_late() {
    const HOLD: Duration = Duration::from_secs(2);
    if let Some(home) = std::env::var_os("NUNCHIRO_HELD_TEST") {
        let call = json!({"tool_name": "Bash", "tool_input": {"command": "true; npm publish"}});
        let kind = nunchiro_core::outward::Kind::Publish;
        let limit = (Instant::now(), HOLD);
        let out = super::stopped(Path::new(&home), &call, kind, (false, true), limit);
        println!("{}", out.expect("nothing runs"));
        return;
    }
    for late in [Some(Duration::from_millis(1_400)), None] {
        let home = std::env::temp_dir().join(format!("nht-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let listener = UnixListener::bind(home.join("core.sock")).unwrap();
        let core = thread::spawn(move || {
            let mut asked = vec![];
            let mut open = vec![];
            for n in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                asked.push(serde_json::from_str::<serde_json::Value>(&line).unwrap());
                if let Some(late) = late.filter(|_| n == 0) {
                    thread::sleep(late);
                    let card = json!({"type": "hook_decision", "decision": {"outward": "card"}});
                    writeln!(&stream, "{}", json!({"Ok": card})).unwrap();
                }
                open.push(stream);
            }
            (asked, open)
        });
        let started = Instant::now();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("hook::late_tests::a_late_core_does_not_make_the_hook_late")
            .env("NUNCHIRO_HELD_TEST", &home)
            .env("NUNCHIRO_SESSION", "s1")
            .env("NUNCHIRO_TOKEN", "t")
            .output()
            .unwrap();
        let took = started.elapsed();
        let (asked, _open) = core.join().unwrap();
        let said = String::from_utf8_lossy(&child.stdout).into_owned();
        assert!(
            said.contains(r#""deny""#) && said.contains("got no yes"),
            "{said}"
        );
        let whole = HOLD + Duration::from_millis(super::EXCHANGE_BASE_MS);
        assert!(took < whole + Duration::from_secs(1), "{late:?}: {took:?}");
        assert_eq!(asked[0]["request"]["event"], "OutwardStopped");
        assert_eq!(asked[1]["request"]["event"], "PermissionRequest");
        // The core counts its own hold from the same start.
        let began = |n: usize| asked[n]["started_ms"].as_u64().unwrap();
        assert!(began(1).abs_diff(began(0)) < 100, "{asked:?}");
        let _ = std::fs::remove_dir_all(&home);
    }
}
