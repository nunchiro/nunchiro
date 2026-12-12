use super::*;

#[test]
fn parse_start_m2_accepts_auto_and_needs() {
    let parsed = parse_start_m2(&[
        "--kind",
        "shell",
        "--project",
        "/tmp",
        "--machine",
        "auto",
        "--needs",
        "os:macos,label:gpu",
        "--",
        "/bin/cat",
    ])
    .unwrap();
    assert_eq!(parsed.machine.as_deref(), Some("auto"));
    assert_eq!(parsed.needs, vec!["os:macos", "label:gpu"]);
}
