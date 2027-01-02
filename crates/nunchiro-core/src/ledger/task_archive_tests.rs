//! Exercise the clean-up through the ledger writer, including failures between the two files.
use super::*;
use crate::team::Source;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use tempfile::{TempDir, tempdir};

const FILE: &str = "task-archive.jsonl";

#[test]
fn road_archive_drops_before_both_prunes() {
    for guarded in [false, true] {
        let home = tempdir().unwrap();
        let ledger = Ledger::open(home.path());
        ledger
            .make(home.path(), None, "Auto", &[], true, 10)
            .unwrap();
        if guarded {
            guarded_drop(&ledger);
        } else {
            ledger.close("t1", "dropped", 23).unwrap();
        }
        assert!(ledger.list().unwrap().is_empty());
        let lines = rows(&home);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["created"], 10);
        assert_eq!(lines[0]["closed"], json!({"how":"dropped","at":23}));
    }
}

fn guarded_drop(ledger: &Ledger) {
    close::close_item_with_hooks(
        ledger,
        close::CloseRequest {
            task_id: "t1",
            how: "dropped",
            is_owner: true,
            enforce_close_guard: false,
            caller_session: None,
            caller_name: "Owner",
            receipt: None,
            now: 23,
        },
        None,
        &|_| Default::default(),
        &|_| Ok(Default::default()),
    )
    .unwrap();
}

#[test]
fn road_archive_failure_keeps_one_row_even_after_reinstatement() {
    for evidence in [true, false] {
        let home = tempdir().unwrap();
        let ledger = Ledger::open(home.path());
        ledger
            .make(home.path(), None, "Auto", &[], true, 10)
            .unwrap();
        if evidence {
            ledger
                .change(|s| {
                    s.tasks[0].proof_lines = Some(1);
                    Ok(((), true))
                })
                .unwrap();
        }
        fs::create_dir(home.path().join(FILE)).unwrap();
        guarded_drop(&ledger);
        let tasks = ledger.list().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].closed.as_ref().unwrap().how, "dropped");
        assert_eq!(tasks[0].proof_lines, evidence.then_some(1));
    }
}

#[test]
fn road_archive_reopen_invalidates_once_and_keeps_auto() {
    let (home, ledger) = fixture();
    pressure(&ledger, false).unwrap();
    ledger
        .change(|s| {
            let t = &mut s.tasks[0];
            t.auto = true;
            t.closed = None;
            t.accept.clear();
            Ok(((), true))
        })
        .unwrap();
    assert!(ledger.list().unwrap()[0].auto);
    ledger
        .change(|s| {
            s.tasks[0].updated += 1;
            Ok(((), true))
        })
        .unwrap();
    let lines = rows(&home);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].get("closed"), Some(&Value::Null));
    assert_eq!(lines[1]["id"], "t1");
}

fn fixture() -> (TempDir, Ledger) {
    let home = tempdir().unwrap();
    let ledger = Ledger::open(home.path());
    ledger
        .make(home.path(), None, "Choose", &[], false, 1)
        .unwrap();
    ledger
        .change(|s| {
            let t = &mut s.tasks[0];
            t.links.push(Link::Pr {
                repo: "example/project".into(),
                number: 7,
                seen: PrSeen::Merged,
                seen_at: 4,
            });
            let note = CardText {
                text: "Two choices".into(),
                by: "lead".into(),
                name: "Lead".into(),
                role: "lead".into(),
                at: 2,
                outside: None,
            };
            t.lines.goal = Some(note.clone());
            t.notes.push(note);
            let ask = Ask {
                conversation: None,
                id: "ask-1".into(),
                by: "lead".into(),
                text: "Which?".into(),
                at: 2,
                options: vec![],
            };
            card::save_answer(t, &ask, ("Right", None), 3, Some(Source::Web));
            t.updated = 4;
            t.closed = Some(Closed {
                at: 4,
                how: "merged".into(),
                open_work: false,
            });
            Ok(((), true))
        })
        .unwrap();
    assert!(!home.path().join(FILE).exists());
    (home, ledger)
}

/// Every line that a reader of version 1 can read.
fn rows(home: &TempDir) -> Vec<Value> {
    let bytes = fs::read(home.path().join(FILE)).unwrap_or_default();
    bytes
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|row| row["v"] == 1)
        .collect()
}

/// The rule for readers, as the format in archive.rs says it: what a user would get back.
fn cards(home: &TempDir) -> Vec<Value> {
    let mut cards: Vec<Value> = vec![];
    for mut row in rows(home) {
        let same = |c: &Value| c["id"] == row["id"] && c["created"] == row["created"];
        let Some(at) = cards.iter().position(same) else {
            cards.push(row);
            continue;
        };
        if row["lines"] == json!({}) {
            row["lines"] = cards[at]["lines"].clone();
        }
        let mut notes = cards[at]["notes"].as_array().unwrap().clone();
        for note in row["notes"].as_array().unwrap() {
            if !notes.contains(note) {
                notes.push(note.clone());
            }
        }
        row["notes"] = json!(notes);
        cards[at] = row;
    }
    cards
}

fn card(home: &TempDir, id: &str) -> Value {
    let found = cards(home).into_iter().find(|c| c["id"] == id);
    found.unwrap_or_else(|| panic!("{id} is not in {FILE}: its words are lost"))
}

fn overflow(s: &mut Stored) -> Result<((), bool), String> {
    while s.tasks.len() <= CLOSED_KEPT {
        let mut t = s.tasks[0].clone();
        t.id = format!("t{}", s.next);
        s.next += 1;
        s.tasks.push(t);
    }
    Ok(((), true))
}

fn check_words(home: &TempDir) {
    let t = card(home, "t1");
    assert_eq!(t["created"], 1);
    assert_eq!(t["updated"], 4);
    assert_eq!(t["title"], "Choose");
    assert_eq!(t["closed"], json!({"at":4,"how":"merged"}));
    assert_eq!(t["links"][0]["repo"], "example/project");
    assert_eq!(t["links"][0]["number"], 7);
    assert_eq!(t["lines"]["goal"]["text"], "Two choices");
    assert_eq!(t["notes"].as_array().unwrap().len(), 2);
    assert_eq!(t["notes"][0]["text"], "Two choices");
    assert_eq!(
        t["notes"][1],
        json!({"text":"Which? → Right","by":"user","name":"user","role":"answer","at":3,"outside":Source::Web})
    );
}

#[test]
fn user_answer_survives_closed_card_cleanup() {
    let (home, ledger) = fixture();
    let place = ledger.list().unwrap()[0].place.clone();
    ledger.change(overflow).unwrap();
    assert_eq!(ledger.list().unwrap()[0].id, "t2");
    check_words(&home);
    assert_eq!(card(&home, "t1")["project"], json!(place));
    assert_eq!(cards(&home).len(), 1);
    let mode = fs::metadata(home.path().join(FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

// One byte over the cap, either with the words or even after stripping them.
fn pressure(ledger: &Ledger, whole: bool) -> Result<(), String> {
    ledger.change(|s| {
        let t = &mut s.tasks[0];
        t.accept = vec![String::new()];
        let words = (t.lines.clone(), t.notes.clone());
        if whole {
            (t.lines, t.notes) = Default::default();
        }
        let size = serde_json::to_vec_pretty(&s).unwrap().len();
        let t = &mut s.tasks[0];
        (t.lines, t.notes) = words;
        t.accept[0] = "x".repeat(FILE_MAX as usize + 1 - size);
        Ok(((), true))
    })
}

#[test]
fn make_room_archives_user_answer_even_when_card_leaves_later() {
    let (home, ledger) = fixture();
    pressure(&ledger, false).unwrap();
    assert!(card::blank(&ledger.list().unwrap()[0]));
    check_words(&home);
    pressure(&ledger, true).unwrap();
    assert!(ledger.list().unwrap().is_empty());
    check_words(&home);
}

#[test]
fn whole_task_at_byte_cap_keeps_words_before_make_room() {
    let (home, ledger) = fixture();
    pressure(&ledger, true).unwrap();
    assert!(ledger.list().unwrap().is_empty());
    check_words(&home);
}

/// t1 is closed, its folder is gone and its commit is not in the project yet. t2 is an ordinary closed task.
fn with_a_mark() -> (TempDir, Ledger) {
    let (home, ledger) = fixture();
    let file = home.path().join("ledger.json");
    ledger
        .change(|s| {
            let mut other = s.tasks[0].clone();
            other.id = "t2".into();
            s.next += 1;
            (other.lines, other.notes) = Default::default();
            s.tasks.push(other);
            Ok(((), true))
        })
        .unwrap();
    // The form of an older core: the next save writes the mark as this build does.
    let mut old: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    old["tasks"][0]["closed"] = json!({"at":4,"how":"done","open_work":true});
    old["pending_heads"] = json!({"t1":[["/gone/work","abc123"]]});
    fs::write(&file, old.to_string()).unwrap();
    (home, ledger)
}

/// The mark stands nowhere but in the ledger, so the next closed task goes in place of t1.
#[test]
fn the_number_limit_never_takes_a_task_whose_work_left_its_folder() {
    let (home, ledger) = with_a_mark();
    ledger
        .change(|s| {
            while s.tasks.len() <= CLOSED_KEPT {
                let mut t = s.tasks[1].clone();
                t.id = format!("t{}", s.next);
                s.next += 1;
                s.tasks.push(t);
            }
            Ok(((), true))
        })
        .unwrap();
    let tasks = ledger.list().unwrap();
    assert_eq!(tasks.len(), CLOSED_KEPT);
    assert_eq!((&*tasks[0].id, &*tasks[1].id), ("t1", "t3"));
    let saved = fs::read_to_string(home.path().join("ledger.json")).unwrap();
    assert!(saved.contains("abc123"), "the commit of t1 is lost");
    assert_eq!(card(&home, "t2")["title"], "Choose");
}

/// When only tasks with a mark are left, the change is refused and the file stays as it is.
#[test]
fn the_size_limit_never_takes_a_task_whose_work_left_its_folder() {
    let (home, ledger) = with_a_mark();
    let file = home.path().join("ledger.json");
    pressure(&ledger, true).unwrap();
    let ids: Vec<_> = ledger.list().unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["t1"], "the size limit took the task with the mark");
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("abc123"), "the commit of t1 is lost");
    assert_eq!(card(&home, "t1")["lines"]["goal"]["text"], "Two choices");
    assert_eq!(card(&home, "t2")["title"], "Choose");

    let said = ledger
        .change(|s| {
            s.tasks[0].accept[0].push_str(&"x".repeat(1 << 16));
            Ok(((), true))
        })
        .unwrap_err();
    assert!(said.contains("the ledger is full"), "{said}");
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
}

/// Something at the archive's path refuses the write: the ledger keeps every task while it fits, and says why when not.
fn blocked(ledger: &Ledger, why: &str) {
    let before = ledger.list().unwrap();
    let said = pressure(ledger, false).expect_err("the ledger dropped words that stand nowhere");
    assert!(said.contains(FILE) && said.contains(why), "{said}");
    assert_eq!(ledger.list().unwrap(), before);
    ledger.change(overflow).unwrap();
    let tasks = ledger.list().unwrap();
    assert_eq!(tasks.len(), CLOSED_KEPT + 1);
    assert_eq!(tasks[0], before[0]);
}

#[test]
fn a_folder_at_the_path_keeps_the_tasks_until_it_goes() {
    let (home, ledger) = fixture();
    let path = home.path().join(FILE);
    fs::create_dir(&path).unwrap();
    blocked(&ledger, "directory");
    fs::remove_dir(&path).unwrap();
    ledger.change(|_| Ok(((), true))).unwrap();
    assert_eq!(ledger.list().unwrap().len(), CLOSED_KEPT);
    check_words(&home);
}

#[test]
fn a_pipe_or_a_link_at_the_path_neither_hangs_nor_gets_words() {
    let (home, ledger) = fixture();
    let path = home.path().join(FILE);
    let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    blocked(&ledger, "not a plain file");

    let (home, ledger) = fixture();
    let other = home.path().join("other");
    fs::write(&other, "mine").unwrap();
    std::os::unix::fs::symlink(&other, home.path().join(FILE)).unwrap();
    blocked(&ledger, "symbolic link");
    assert_eq!(fs::read_to_string(other).unwrap(), "mine");
}

#[test]
fn a_crash_between_the_two_writes_repeats_the_line_and_loses_nothing() {
    let (home, ledger) = fixture();
    let file = home.path().join("ledger.json");
    let saved = home.path().join("saved");
    let result = ledger.change(|s| {
        fs::rename(&file, &saved).unwrap();
        fs::create_dir(&file).unwrap();
        overflow(s)
    });
    assert!(result.is_err());
    check_words(&home);
    fs::remove_dir(&file).unwrap();
    fs::rename(saved, file).unwrap();
    ledger.change(overflow).unwrap();
    assert_eq!(ledger.list().unwrap().len(), CLOSED_KEPT);
    assert_eq!((rows(&home).len(), cards(&home).len()), (2, 1));
    check_words(&home);
}

#[test]
fn user_deletion_stays_out_of_archive() {
    let (home, ledger) = fixture();
    ledger
        .change(|s| {
            let mut manual = s.tasks[0].clone();
            manual.id = "manual".into();
            manual.links.clear();
            manual.title = "Deleted".into();
            s.tasks.push(manual);
            Ok(((), true))
        })
        .unwrap();
    assert!(ledger.remove_manual_item("manual").unwrap().is_some());
    assert!(!home.path().join(FILE).exists());
    ledger.change(overflow).unwrap();
    check_words(&home);
    assert_eq!(cards(&home).len(), 1);
}

#[test]
fn a_cut_last_line_spoils_only_itself() {
    let (home, ledger) = fixture();
    let path = home.path().join(FILE);
    let whole = r#"{"v":1,"id":"t0","title":"질"#.as_bytes();
    let cut = &whole[..whole.len() - 1]; // inside the letter
    fs::write(&path, cut).unwrap();
    ledger.change(overflow).unwrap();
    check_words(&home);
    let now = fs::read(path).unwrap();
    assert_eq!((&now[..cut.len()], now[cut.len()]), (cut, b'\n'));
}

#[test]
fn damaged_and_newer_lines_stay_and_stop_nothing() {
    let (home, ledger) = fixture();
    let path = home.path().join(FILE);
    ledger.change(overflow).unwrap();
    check_words(&home);
    let mut old = fs::read(&path).unwrap();
    old.extend_from_slice(b"not json\n{\"v\":2,\"tasks\":[]}\n");
    fs::write(&path, &old).unwrap();
    ledger.change(overflow).unwrap();
    assert_eq!(ledger.list().unwrap().len(), CLOSED_KEPT);
    check_words(&home);
    assert_eq!(card(&home, "t2")["notes"], card(&home, "t1")["notes"]);
    assert!(fs::read(&path).unwrap().starts_with(&old));
}

#[test]
fn an_archive_over_16_mib_takes_the_next_line() {
    let (home, ledger) = fixture();
    let file = fs::File::create(home.path().join(FILE)).unwrap();
    file.set_len((16 << 20) + 1).unwrap();
    ledger.change(overflow).unwrap();
    assert_eq!(ledger.list().unwrap().len(), CLOSED_KEPT);
    check_words(&home);
}

#[test]
fn a_task_opened_and_closed_again_keeps_all_its_notes() {
    let (home, ledger) = fixture();
    pressure(&ledger, false).unwrap();
    assert!(card::blank(&ledger.list().unwrap()[0]));
    ledger
        .change(|s| {
            let t = &mut s.tasks[0];
            t.accept.clear();
            t.closed = None;
            t.notes.push(CardText {
                text: "Third reason".into(),
                by: "lead".into(),
                name: "Lead".into(),
                role: "lead".into(),
                at: 8,
                outside: None,
            });
            Ok(((), true))
        })
        .unwrap();
    ledger
        .change(|s| {
            s.tasks[0].closed = Some(Closed {
                at: 9,
                how: "done".into(),
                open_work: false,
            });
            overflow(s)
        })
        .unwrap();
    let t = card(&home, "t1");
    let notes = t["notes"].as_array().unwrap().iter();
    let texts: Vec<_> = notes.map(|n| n["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["Two choices", "Which? → Right", "Third reason"]);
    assert_eq!(t["lines"]["goal"]["text"], "Two choices");
    assert_eq!(t["closed"], json!({"at":9,"how":"done"}));
}

#[test]
fn merged_folder_after_stripping_cannot_block_another_projects_cleanup() {
    let (home, ledger) = fixture();
    let folder = home.path().join("work");
    let mut other = ledger.list().unwrap().remove(0);
    other.place = home.path().join("other");
    other.id = "t2".into();
    ledger
        .change(|s| {
            let t = &mut s.tasks[0];
            t.worktrees.push(folder.clone());
            t.closed = Some(Closed {
                at: 4,
                how: "done".into(),
                open_work: true,
            });
            Ok(((), true))
        })
        .unwrap();
    pressure(&ledger, false).unwrap();
    assert!(card::blank(&ledger.list().unwrap()[0]));
    let first = card(&home, "t1");
    assert_eq!(first["closed"]["open_work"], true);
    let landed = ledger.worktree_gone(&folder, Some(true), 5).unwrap();
    assert_eq!(landed.as_deref(), Some("t1"));

    // Remove the padding, then evict both projects' oldest cards in one write.
    ledger
        .change(|s| {
            s.tasks[0].accept.clear();
            s.next += 1; // reserve t2 for the other project
            overflow(s)?;
            s.tasks.insert(1, other);
            Ok(((), true))
        })
        .unwrap();
    assert_eq!(ledger.list().unwrap().len(), CLOSED_KEPT);
    let (t1, t2) = (card(&home, "t1"), card(&home, "t2"));
    assert_eq!(t1["updated"], 5);
    assert_eq!(t1["closed"], json!({"at":4,"how":"done"}));
    assert_eq!(t1["notes"], first["notes"]);
    assert_eq!(t1["lines"], first["lines"]);
    assert_eq!(t2["notes"], first["notes"]);
    assert_eq!(t2["project"], json!(home.path().join("other")));
}

#[test]
fn export_and_import_carry_the_archive() {
    let (home, ledger) = fixture();
    ledger.change(overflow).unwrap();
    let out = tempdir().unwrap();
    let bundle = out.path().join("export.json");
    crate::export::export(home.path(), &bundle).unwrap();
    let fresh = tempdir().unwrap();
    crate::export::import(fresh.path(), &bundle).unwrap();
    check_words(&fresh);
}
