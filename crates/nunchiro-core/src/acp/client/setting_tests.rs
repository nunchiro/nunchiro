use super::*;

#[test]
fn acp_setting_reader_refuses_writes_and_terminals_during_load() {
    let (mut reader, _) = tests::open_reader();
    reader.opened = false;
    let (out, replies) = mpsc::sync_channel(2);
    reader.out = out;
    for method in ["fs/write_text_file", "terminal/create"] {
        reader.request(json!(1), method, json!({"sessionId":"s"}));
        let reply = replies.try_recv().unwrap();
        assert_eq!(reply["error"]["message"], "agent is busy");
    }
}
