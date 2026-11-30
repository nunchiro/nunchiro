// m5 F2: the role proposal card is retired. One stored by an older core is set aside on load (kept on disk, never
// shown or answered).
use super::*;

fn ask(name: &str) -> OwnerAsk {
    OwnerAsk::Approval {
        subject: crate::approval::SubjectKind::Widget,
        name: name.into(),
        level: crate::approval::Level::Read,
        hash: name.into(),
    }
}

#[test]
fn a_stored_role_proposal_card_is_set_aside() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-retired-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", ask("a")).unwrap();
    q.ask_owner("s2", ask("b")).unwrap();
    drop(q);
    let mut disk: Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    assert_eq!(disk["owner"].as_array().map(Vec::len), Some(2), "{disk}");
    disk["owner"][1]["owner"] = serde_json::json!({"type":"role","role":{"name":"Frontend reviewer","job":"Reviews web/.","kind":"claude","writes":false},"why":"3 of 5","place":"/p"});
    fs::write(home.join("queue.json"), serde_json::to_vec(&disk).unwrap()).unwrap();
    let q = Queue::open(&home).unwrap();
    assert_eq!(q.owner_items().len(), 1);
    assert_eq!(q.owner_items()[0].owner, Some(ask("a")));
    fs::remove_dir_all(home).unwrap();
}
