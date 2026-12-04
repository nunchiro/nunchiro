//! `serve status --json`: the `record` value keeps its old shape; the delivery detail shows only under `delivery`.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;

#[test]
fn serve_status_keeps_the_record_value_and_adds_delivery() {
    let dir = home::short("delivery-status");
    std::fs::create_dir_all(&dir).unwrap();
    let day = nunchiro_core::loops::today(nunchiro_core::queue::now_ms());
    let mut latency = vec![0u64; 13];
    latency[4] = 2;
    let record = serde_json::json!({
        "days": {day.clone(): {"delivered": 2, "resent": 0, "person": 0}},
        "restarts": [], "lost": [],
        "detail": {day.clone(): {"latency": latency, "drops": {"enter_dropped_blocked": 1, "uncertain_timeout": 1}}},
        "sends": [
            {"send_id": "q1", "session": "s1", "incarnation": "41:7",
             "at_ms": nunchiro_core::queue::now_ms(), "outcome": "delivered", "latency_ms": 2_900,
             "state": "submitted"},
            {"send_id": "q2", "session": "s1", "incarnation": "41:7",
             "at_ms": nunchiro_core::queue::now_ms(), "outcome": "delivered", "latency_ms": 2_900,
             "state": "uncertain", "reason": "timeout"},
        ],
    });
    std::fs::write(
        dir.join("record.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let out = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["serve", "status", "--json"])
        .env("NUNCHIRO_HOME", &dir)
        .env_remove("NUNCHIRO_TOKEN")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        status["record"],
        serde_json::json!({
            "days": {day.clone(): {"delivered": 2, "resent": 0, "person": 0}},
            "restarts": [], "lost": [],
        }),
        "the old value, exactly"
    );
    let today = &status["delivery"]["days"][&day];
    assert_eq!(today["count"], 2);
    assert_eq!(
        (today["p50_ms"].as_u64(), today["p95_ms"].as_u64()),
        (Some(3_000), Some(3_000))
    );
    assert_eq!(today["drops"]["enter_dropped_blocked"], 1);
    assert_eq!(today["drops"]["uncertain_timeout"], 1);
    assert_eq!(today["uncertain"], 1);
    assert_eq!(status["delivery"]["recent"][0]["send_id"], "q1");
    assert_eq!(status["delivery"]["recent"][0]["incarnation"], "41:7");
    assert_eq!(status["delivery"]["recent"][0]["state"], "submitted");
    assert!(status["delivery"]["recent"][0].get("reason").is_none());
    assert_eq!(status["delivery"]["recent"][1]["send_id"], "q2");
    assert_eq!(status["delivery"]["recent"][1]["state"], "uncertain");
    assert_eq!(status["delivery"]["recent"][1]["reason"], "timeout");
    let _ = std::fs::remove_dir_all(dir);
}
