use super::*;

/// The way back restores only what the move itself wrote.
#[test]
fn a_change_of_another_writer_is_not_taken_back() {
    let dir = std::env::temp_dir().join(format!("nunchiro-locate-back-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (changed, made) = (dir.join("ledger.json"), dir.join("tree.toml"));
    fs::write(&changed, "old").unwrap();
    let mut before = Before(vec![], false);
    before.keep(changed.clone()).unwrap();
    before.keep(made.clone()).unwrap();
    fs::write(&changed, "of another writer").unwrap();
    fs::write(&made, "of another writer").unwrap();
    before.back();
    for file in [changed, made] {
        assert_eq!(fs::read_to_string(&file).unwrap(), "of another writer");
    }
    fs::remove_dir_all(dir).unwrap();
}
