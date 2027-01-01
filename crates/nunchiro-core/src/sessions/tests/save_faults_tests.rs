use super::*;

#[test]
fn digest_groups_failed_saves_even_after_a_good_write() {
    for count in [1, 10] {
        let home = scratch("digest-failed-save");
        let core = Sessions::open(&home).unwrap();
        let folder = home.join("scrollback");
        fs::write(&folder, b"not a directory").unwrap();
        let batch = [(
            "s1".into(),
            Write::Save {
                bytes: b"private text".to_vec(),
                mask: false,
            },
        )];
        let start = crate::queue::now_ms();
        for _ in 0..count {
            write_scrollback(&home, &batch, std::thread::Builder::new);
        }
        fs::remove_file(folder).unwrap();
        write_scrollback(&home, &batch, std::thread::Builder::new);
        assert_eq!(
            crate::scrollback::load(&home, "s1").unwrap().unwrap(),
            b"private text"
        );
        for _ in 0..2 {
            let digest = crate::digest::build(&[], core.digest_inputs(), 0);
            let faults: Vec<_> = digest
                .lines
                .iter()
                .filter(|line| line.group == "faults")
                .collect();
            assert_eq!(faults.len(), 1);
            assert!(faults[0].wrong && faults[0].at >= start);
            assert_eq!(
                faults[0].text,
                format!("Terminal history could not be saved ({count})")
            );
            assert!(
                !serde_json::to_string(&digest)
                    .unwrap()
                    .contains("private text")
            );
        }
    }
}
