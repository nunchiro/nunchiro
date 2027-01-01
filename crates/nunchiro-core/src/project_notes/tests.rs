use super::*;

#[test]
fn opening_notes_leaves_a_roadmap_found_after_preflight_out_of_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let place = home.join("project");
    fs::create_dir_all(dir(&place)).unwrap();
    assert!(will_start(home, &place));
    let path = dir(&place).join(ROADMAP);
    fs::write(&path, "Original").unwrap();
    let _guard = legacy(home, &place).unwrap();
    let row = Row {
        opening: true,
        line: "Blank".into(),
        ..Row::default()
    };
    write_whole(home, &place, ROADMAP, row).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "Original");
    assert!(record(home, &place).unwrap().is_empty());
}
