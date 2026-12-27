//! A program that ended has given its whole output, whoever else still holds the write end of its pipes.
use super::*;

/// Runs a program that prints `size` bytes and ends, while a process outside its group keeps its pipes open for
/// longer than the timeout.
pub(crate) fn whole_reply_while_the_pipe_is_held(
    size: usize,
    run: impl Fn(Command, Duration) -> Result<Output, String>,
) {
    let pid = tempfile::NamedTempFile::new().unwrap();
    // Job control gives the holder a group of its own, so the end of the program's group does not reach it.
    let script = "set -m; sleep 60 & echo $! > \"$1\"; set +m; \
        head -c \"$2\" /dev/zero | tr '\\0' x; printf diagnostic >&2";
    let mut program = command("/bin/bash");
    program.args(["-c", script, "bash"]).arg(pid.path());
    program.arg(size.to_string());
    let result = run(program, Duration::from_secs(10));
    let holder: i32 = std::fs::read_to_string(pid.path())
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let held = unsafe { libc::kill(holder, libc::SIGKILL) } == 0;
    let output = result.unwrap();
    assert!(held, "the holder outlives the program");
    assert!(output.status.success());
    assert_eq!(output.stdout.len(), size);
    assert!(output.stdout.iter().all(|b| *b == b'x'));
    assert_eq!(output.stderr, b"diagnostic");
}

#[test]
fn output_does_not_wait_for_another_holder_of_the_pipe() {
    // The second reply is longer than one pipe buffer.
    for size in [5, 1 << 20] {
        whole_reply_while_the_pipe_is_held(size, |program, timeout| {
            output_capped(program, timeout, 2 << 20)
        });
    }
}
