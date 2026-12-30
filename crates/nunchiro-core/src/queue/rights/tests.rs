use super::*;
use std::{fs, os::unix::fs::OpenOptionsExt, sync::mpsc, time::Duration};

/// With no completion hook, only a verified result can free this path for the next edit.
fn next_edit(file: &Path, expected: &[u8]) -> bool {
    let mut queue = Queue::open(file.parent().unwrap()).unwrap();
    let edit = || Edit::of("one", &Value::Null);
    let digest = crate::library::scan::sha256_hex(expected);
    assert!(queue.keep_rights(file.into(), edit(), 1, Some(&digest)));
    queue.rights_asked(file.into(), edit(), "card");
    queue.rights_allowed("card", 2);
    queue.keep_rights(file.into(), Edit::of("two", &Value::Null), 3, None)
}

#[test]
fn rights_hold_stays_above_the_hook_limit_even_with_matching_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut bytes = vec![b' '; 16 << 20];
    fs::write(&file, &bytes).unwrap();
    assert!(next_edit(&file, &bytes));
    bytes.push(b' ');
    fs::write(&file, &bytes).unwrap();
    assert!(!next_edit(&file, &bytes));
}

#[test]
fn rights_hold_stays_on_a_fifo_without_waiting_for_a_writer() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let name = std::ffi::CString::new(file.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let path = file.clone();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || tx.send(next_edit(&path, b"")).unwrap());
    let result = rx.recv_timeout(Duration::from_secs(3));
    if result.is_err() {
        // Let a regressed blocking open finish without leaving the test waiting for it.
        let _ = fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(file);
    }
    assert_eq!(result, Ok(false));
    reader.join().unwrap();
}
