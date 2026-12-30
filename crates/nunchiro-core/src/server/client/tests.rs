use super::*;

fn socket_reply(mib: u64, wire: bool) -> Result<String, String> {
    let (client, mut core) = UnixStream::pair().unwrap();
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        BufReader::new(&core).read_until(b'\n', &mut Vec::new())?;
        core.write_all(b"\"")?;
        std::io::copy(
            &mut std::io::repeat(b'x').take(mib * 1024 * 1024),
            &mut core,
        )?;
        core.write_all(b"\"\n")
    });
    let wait = Duration::from_secs(30);
    let reply = if wire {
        wire_exchange(client, b"{}\n", wait)
    } else {
        call_line_on_with_wait(
            client,
            "token",
            Request::Session(SessionReq::Snapshot),
            None,
            wait,
        )
    };
    // A reader that has reached its limit can close before the last write.
    let _ = writer.join().unwrap();
    reply
}

#[test]
fn both_socket_readers_keep_a_nine_mib_reply_whole() {
    for wire in [true, false] {
        let line = socket_reply(9, wire).unwrap();
        assert_eq!(line.len(), 9 * 1024 * 1024 + 3);
        assert!(line.starts_with('"') && line.ends_with("\"\n"));
        assert!(
            line.as_bytes()[1..line.len() - 2]
                .iter()
                .all(|&b| b == b'x')
        );
    }
}

#[test]
fn both_socket_readers_name_the_limit_for_an_oversized_reply() {
    for wire in [true, false] {
        assert_eq!(
            socket_reply(64, wire).err().as_deref(),
            Some("core reply exceeds the 64 MiB limit")
        );
    }
}
