use super::*;

#[test]
fn start_agent_refuses_non_empty_needs() {
    let home = Path::new("/tmp/ns-needs-cli-unused");
    assert_eq!(
        start_agent(
            home,
            "w1",
            &[
                "--kind",
                "shell",
                "--project",
                "/tmp",
                "--needs",
                "os:macos",
                "--",
                "/bin/cat",
            ],
        ),
        Err("not available yet".into())
    );
}
