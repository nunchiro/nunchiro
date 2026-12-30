//! In the registry: an edit of a file that holds rights. The core compares the path with its own home and reads the mode
//! itself; the hook's words give no right.
use super::*;
use crate::{api::SessionReq, grants::check_answer};
use serde_json::{Value, json};

fn hook(core: &mut Sessions, id: &str, event: &str, payload: Value) -> Option<Value> {
    let (id, event) = (id.into(), event.into());
    let said = core.handle(Request::Session(SessionReq::Hook { id, event, payload }));
    match said {
        Ok(Reply::HookDecision { decision }) => decision,
        Ok(Reply::Ack) => None,
        other => panic!("{other:?}"),
    }
}
/// The first answer of the core, at once and before any card: `free`, `card`, or why it is refused.
fn asks(core: &mut Sessions, id: &str, name: &str, mode: &str) -> String {
    asks_for(core, id, name, mode, json!({"tool_use_id": call(id)}))
}
/// The one edit of a session in these tests.
fn call(id: &str) -> String {
    format!("edit-{id}")
}
/// `which`: the tool call, and the helper agent that made it.
fn asks_for(core: &mut Sessions, id: &str, name: &str, mode: &str, which: Value) -> String {
    let mut ask = which;
    ask["path"] = json!(core.home.join(name));
    ask["permission_mode"] = mode.into();
    let said = hook(core, id, "RightsEdit", ask).unwrap_or_default();
    match said["rights"].as_str() {
        Some("refused") => said["why"].as_str().unwrap().into(),
        Some(word) => word.into(),
        None => format!("no answer: {said}"),
    }
}
/// The held request for the card; false when nobody can answer it.
fn holds(core: &mut Sessions, id: &str, event: &str, path: &Path) -> bool {
    holds_for(core, id, event, path, json!(call(id)))
}
fn holds_for(core: &mut Sessions, id: &str, event: &str, path: &Path, call: Value) -> bool {
    let input = json!({"file_path": path, "old_string": "/on: false", "new_string": "/on: true"});
    hook(
        core,
        id,
        "PermissionRequest",
        json!({"tool_name": "Edit", "tool_input": input, "tool_use_id": call, "nunchiro_event_id": event, "nunchiro_hold": true}),
    );
    let now = queue::now_ms();
    core.queue.begin_hook(event, now) && core.queue.hold_hook_for(Some(id), event, now)
}
fn card(core: &Sessions, id: &str, event: &str) -> Option<queue::Decision> {
    let mut items = core.queue.items_of(id).into_iter();
    let item = items.find(|i| i.hook_event_id.as_deref() == Some(event))?;
    Some(core.annotated(item))
}

/// A core with Claude sessions that draw no footer: no mode of them is known.
struct Seats {
    core: Sessions,
    ids: Vec<String>,
    home: ScratchDir,
}
impl Seats {
    fn new(name: &str, count: usize) -> Self {
        let home = scratch(name);
        let mut core = Sessions::open(&home).unwrap();
        let ids = (0..count).map(|_| seat(&mut core, &home)).collect();
        core.queue.connect(queue::now_ms());
        Self { core, ids, home }
    }
}
impl Drop for Seats {
    fn drop(&mut self) {
        let _ = self.core.handle(Request::Stop);
        let _ = fs::remove_dir_all(&self.home);
    }
}
fn seat(core: &mut Sessions, home: &Path) -> String {
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.to_path_buf(),
            worktree: false,
            label: String::new(),
            args: vec!["/bin/sleep".into(), "300".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    id
}

const FULL: &str = "\u{23f5}\u{23f5} bypass permissions on";
const EDITS: &str = "\u{23f5}\u{23f5} accept edits on";

/// Full access counts only when the hook and the footer both say it now.
#[test]
fn only_full_access_in_both_records_is_free() {
    let footers = [
        ("full", FULL, true),
        ("auto", "\u{23f5}\u{23f5} auto mode on", false),
        ("manual", "\u{23f8} manual mode on", false),
        ("edits", EDITS, false),
        ("unknown", "\u{23f5}\u{23f5} something new on", false),
        ("dont-ask", "\u{23f5}\u{23f5} don't ask on", false),
    ];
    for (name, footer, full) in footers {
        let mut f = footer_session(&format!("rights-{name}"), footer);
        for mode in [
            "bypassPermissions",
            "auto",
            "default",
            "acceptEdits",
            "dontAsk",
            "",
        ] {
            let free = full && mode == "bypassPermissions";
            let said = asks(&mut f.core, &f.id, "settings.json", mode);
            assert_eq!(said, if free { "free" } else { "card" }, "{name} {mode}");
            // The edit does not come; its place is free again.
            let path = f.core.home.canonicalize().unwrap().join("settings.json");
            let over = json!({"path": path, "tool_use_id": call(&f.id)});
            hook(&mut f.core, &f.id, "RightsDone", over);
        }
    }
}

#[test]
fn a_change_of_the_mode_on_its_way_is_not_full_access() {
    let mut f = footer_session("rights-walk", FULL);
    f.core.entries.get_mut(&f.id).unwrap().walk = Some(walk_to("manual", BYPASS, false));
    let said = asks(&mut f.core, &f.id, "settings.json", "bypassPermissions");
    assert_eq!(said, "card", "it is just lowered");
    let mut f = footer_session("rights-hold", FULL);
    f.core.entries.get_mut(&f.id).unwrap().skip_hold = Some(SkipHold {
        unreadable_since: None,
    });
    let said = asks(&mut f.core, &f.id, "settings.json", "bypassPermissions");
    assert_eq!(said, "card", "the user never confirmed the mode");
}

/// A Home session in Full access runs as "accept edits": its start says Full access, and the footer must still say that.
#[test]
fn a_home_session_in_full_access_is_free_while_its_mode_stands() {
    let manual = "\u{23f8} manual mode on";
    let cases = [
        ("full-access", EDITS, "acceptEdits", "free"),
        ("full-access-shell", EDITS, "acceptEdits", "free"),
        ("full-access", manual, "default", "card"),
        ("full-access", manual, "acceptEdits", "card"),
        ("full-access", EDITS, "default", "card"),
        ("accept-edits", EDITS, "acceptEdits", "card"),
        ("ask", manual, "default", "card"),
    ];
    for (n, (home_mode, footer, mode, want)) in cases.into_iter().enumerate() {
        let mut f = footer_session(&format!("rights-home-{n}"), footer);
        let meta = &mut f.core.entries.get_mut(&f.id).unwrap().meta;
        (meta.home_lock, meta.home_mode) = (true, Some(home_mode.into()));
        let said = asks(&mut f.core, &f.id, "settings.json", mode);
        assert_eq!(said, want, "{home_mode} {footer} {mode}");
    }
    let mut f = footer_session("rights-home-walk", EDITS);
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    (entry.meta.home_lock, entry.meta.home_mode) = (true, Some("full-access".into()));
    entry.walk = Some(walk_to("manual", "accept edits", false));
    let said = asks(&mut f.core, &f.id, "settings.json", "acceptEdits");
    assert_eq!(said, "card", "a change is on its way");
}

/// A yes must never lift a rule that lets the session only read.
#[test]
fn a_session_that_only_reads_gets_no_card() {
    let mut f = footer_session("rights-reader", FULL);
    f.core.entries.get_mut(&f.id).unwrap().meta.read_only = true;
    let said = asks(&mut f.core, &f.id, "settings.json", "bypassPermissions");
    assert!(said.contains("only read"), "{said}");
    // A session that runs already and gets a seat that only reads.
    let mut f = footer_session("rights-seat", FULL);
    let place = f.core.home.canonicalize().unwrap();
    let ledger = crate::ledger::Ledger::open(&f.core.home);
    let (task, _) = ledger.make(&place, None, "Read", &[], false, 1).unwrap();
    ledger
        .seat_on(&task.id, &f.id, "reviewer", None, 1, &|_| true)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.iter_mut().for_each(|seat| seat.writes = false);
            Ok(true)
        })
        .unwrap();
    let said = asks(&mut f.core, &f.id, "settings.json", "bypassPermissions");
    assert!(said.contains("only read"), "{said}");
    let mut f = footer_session("rights-plan", "\u{23f8} plan mode on");
    let said = asks(&mut f.core, &f.id, "settings.json", "plan");
    assert!(said.contains("plan"), "{said}");
}

/// The core's own path sets the mark, so only the user can allow it and never for longer than once.
#[test]
fn the_card_is_for_the_user_alone() {
    let mut s = Seats::new("rights-mark", 1);
    let (id, home) = (s.ids[0].clone(), s.core.home.clone());
    assert!(holds(&mut s.core, &id, "ev", &home.join("settings.json")));
    let item = card(&s.core, &id, "ev").expect("a card");
    assert_eq!(item.outward.as_deref(), Some("rights"));
    assert!(item.risky);
    assert_eq!((&item.allow_always, &item.allow_scope), (&None, &None));
    let agent = check_answer(&item, &queue::Answer::AllowOnce, true);
    assert_eq!(agent, Err("an agent cannot allow a risky request".into()));
}

#[test]
fn a_mark_that_the_hook_sends_counts_for_nothing() {
    let mut s = Seats::new("rights-words", 1);
    let id = s.ids[0].clone();
    let path = s.core.home.join("project/settings.json");
    let ask = json!({
        "tool_name": "Edit",
        "tool_input": {"file_path": path, "old_string": "a", "new_string": "b"},
        "nunchiro_rights": true,
        "outward": "rights",
        "nunchiro_event_id": "ev",
        "nunchiro_hold": true,
    });
    hook(&mut s.core, &id, "PermissionRequest", ask);
    let item = card(&s.core, &id, "ev").expect("a card");
    assert_eq!(item.outward, None, "a file of the project");
    // A path outside the eleven files is no business of this question.
    let said = asks(&mut s.core, &id, "project/settings.json", "auto");
    assert!(!["free", "card"].contains(&&*said), "{said}");
}

const TAKEN: &str = "another change of this file waits";

/// One change of a file at a time, from the question until the edit is over.
#[test]
fn a_file_is_kept_until_its_edit_is_over() {
    // How the first edit ends: it was written, the hook gave it up, or its turn ended without it.
    let ends = [
        ("PostToolUse", false),
        ("RightsDone", false),
        ("Stop", true),
    ];
    for (n, (end, turn)) in ends.into_iter().enumerate() {
        let mut s = Seats::new(&format!("rights-kept-{n}"), 2);
        let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
        let path = s.core.home.join("settings.json");
        assert_eq!(asks(&mut s.core, &one, "settings.json", "auto"), "card");
        assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), TAKEN);
        assert_eq!(asks(&mut s.core, &two, "ledger.json", "auto"), "card");
        assert!(holds(&mut s.core, &one, "ev", &path));
        assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), TAKEN);
        let item = card(&s.core, &one, "ev").expect("a card");
        let (now, yes) = (queue::now_ms(), queue::Answer::AllowOnce);
        s.core
            .answer_inner(&item.id, yes, true, None, false, now)
            .unwrap();
        // The card is gone, the file is not written yet.
        assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), TAKEN);
        let path = s.core.home.canonicalize().unwrap().join("settings.json");
        let over = json!({"path": path, "tool_name": "Edit", "tool_input": {"file_path": path}, "tool_use_id": call(&one)});
        hook(&mut s.core, &two, end, over.clone());
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, TAKEN, "{end} of the other session");
        hook(&mut s.core, &one, end, if turn { json!({}) } else { over });
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, "card", "{end}");
    }
}

#[test]
fn a_refused_card_gives_the_file_back() {
    let mut s = Seats::new("rights-no", 2);
    let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
    let path = s.core.home.join("settings.json");
    assert_eq!(asks(&mut s.core, &one, "settings.json", "auto"), "card");
    assert!(holds(&mut s.core, &one, "ev", &path));
    let item = card(&s.core, &one, "ev").expect("a card");
    let (now, no) = (queue::now_ms(), queue::Answer::Deny);
    s.core
        .answer_inner(&item.id, no, false, None, false, now)
        .unwrap();
    assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), "card");
}

/// However a card ends without a yes, the next change of the file can ask at once.
#[test]
fn each_end_of_a_card_without_a_yes_gives_the_file_back() {
    type End = fn(&mut Sessions, &str);
    let ends: [(&str, End); 4] = [
        ("nobody answered", |core, id| {
            core.queue.end_hook("ev");
            core.unanswered_hold(id, "ev");
        }),
        ("a new prompt", |core, id| {
            hook(core, id, "UserPromptSubmit", json!({"prompt": "go on"}));
        }),
        ("the end of the turn", |core, id| {
            hook(core, id, "Stop", json!({}));
        }),
        ("the end of the session", |core, id| {
            core.queue.close(id, false).unwrap();
        }),
    ];
    for (n, (what, end)) in ends.into_iter().enumerate() {
        let mut s = Seats::new(&format!("rights-end-{n}"), 2);
        let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
        let path = s.core.home.join("settings.json");
        assert_eq!(asks(&mut s.core, &one, "settings.json", "auto"), "card");
        assert!(holds(&mut s.core, &one, "ev", &path));
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, TAKEN, "{what}: the card stands");
        end(&mut s.core, &one);
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, "card", "{what}");
    }
}

/// After a yes only the end of this one edit gives its file back: no other tool and no other agent of the session.
#[test]
fn only_the_end_of_the_edit_itself_gives_the_file_back() {
    for helper in ["", "helper-1"] {
        let mut s = Seats::new(&format!("rights-own-{}", helper.len()), 2);
        let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
        let path = s.core.home.join("settings.json");
        let which = json!({"tool_use_id": call(&one), "agent_id": helper});
        let said = asks_for(&mut s.core, &one, "settings.json", "auto", which.clone());
        assert_eq!(said, "card");
        assert!(holds(&mut s.core, &one, "ev", &path));
        let item = card(&s.core, &one, "ev").expect("a card");
        let (now, yes) = (queue::now_ms(), queue::Answer::AllowOnce);
        s.core
            .answer_inner(&item.id, yes, true, None, false, now)
            .unwrap();
        let done = |tool: &str, call: &str| json!({"tool_name": tool, "tool_input": {"file_path": path}, "tool_use_id": call, "agent_id": helper});
        let other = if helper.is_empty() { "helper-2" } else { "" };
        let ends = [
            ("a read of the file", "PostToolUse", done("Read", "read-1")),
            ("another edit", "PostToolUse", done("Edit", "edit-2")),
            ("another agent's stop", "Stop", json!({"agent_id": other})),
            (
                "another helper",
                "SubagentStop",
                json!({"agent_id": "helper-3"}),
            ),
        ];
        for (what, event, payload) in ends {
            hook(&mut s.core, &one, event, payload);
            let said = asks(&mut s.core, &two, "settings.json", "auto");
            assert_eq!(said, TAKEN, "{helper:?}: {what}");
        }
        hook(&mut s.core, &one, "PostToolUse", done("Edit", &call(&one)));
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, "card", "{helper:?}: the edit is written");
    }
}

/// The id of the tool call can be missing (Claude's own request names none) or stand twice: an edit still gives back only
/// its own file.
#[test]
fn an_edit_never_gives_another_file_back() {
    for (n, which) in [Value::Null, json!(""), json!("same")]
        .into_iter()
        .enumerate()
    {
        let mut s = Seats::new(&format!("rights-other-{n}"), 2);
        let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
        let home = s.core.home.canonicalize().unwrap();
        let (first, second) = (home.join("settings.json"), home.join("ledger.json"));
        assert!(holds_for(&mut s.core, &one, "ev-1", &first, which.clone()));
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, TAKEN, "{which}: its card stands");
        let item = card(&s.core, &one, "ev-1").expect("the first card");
        let (now, yes) = (queue::now_ms(), queue::Answer::AllowOnce);
        s.core
            .answer_inner(&item.id, yes, true, None, false, now)
            .unwrap();
        // An agent has one card at a time, so its second edit asks after the first yes.
        assert!(holds_for(&mut s.core, &one, "ev-2", &second, which.clone()));
        let over = |tool: &str, path: &Path| json!({"path": path, "tool_name": tool, "tool_input": {"file_path": path}, "tool_use_id": which});
        for (event, payload) in [
            ("RightsDone", over("Edit", &second)),
            ("PostToolUse", over("Edit", &second)),
            ("PostToolUse", over("Read", &first)),
        ] {
            hook(&mut s.core, &one, event, payload);
            let said = asks(&mut s.core, &two, "settings.json", "auto");
            assert_eq!(said, TAKEN, "{which}: {event}");
        }
        hook(&mut s.core, &one, "RightsDone", over("Edit", &first));
        let said = asks(&mut s.core, &two, "settings.json", "auto");
        assert_eq!(said, "card", "{which}: its own end");
    }
}

/// A session of an older start has no check of its own: the card that Claude asks for gets the mark by the same path.
#[test]
fn claudes_own_card_knows_each_form_of_the_path() {
    let mut s = Seats::new("rights-old", 1);
    let (id, home) = (s.ids[0].clone(), s.core.home.canonicalize().unwrap());
    let path = home.join("settings.json");
    let user = PathBuf::from(std::env::var_os("HOME").unwrap());
    let up = "../".repeat(user.canonicalize().unwrap().components().count() - 1);
    let from_user = format!("~/{up}{}", path.strip_prefix("/").unwrap().display());
    let calls = [
        (
            "NotebookEdit",
            json!({"notebook_path": path, "new_source": "x"}),
        ),
        (
            "NotebookEdit",
            json!({"file_path": "/tmp/a.txt", "notebook_path": path, "new_source": "x"}),
        ),
        (
            "Edit",
            json!({"file_path": from_user, "old_string": "a", "new_string": "b"}),
        ),
        (
            "Edit",
            json!({"file_path": "settings.json", "old_string": "a", "new_string": "b"}),
        ),
        (
            "Write",
            json!({"file_path": " settings.json ", "content": "{}"}),
        ),
    ];
    fs::write(&path, "{}").unwrap();
    for (n, (tool, input)) in calls.into_iter().enumerate() {
        let event = format!("ev-{n}");
        let ask = json!({"tool_name": tool, "tool_input": input, "cwd": home, "nunchiro_event_id": event, "nunchiro_hold": true});
        hook(&mut s.core, &id, "PermissionRequest", ask);
        let item = card(&s.core, &id, &event).expect("a card");
        assert_eq!(item.outward.as_deref(), Some("rights"), "{tool} {input}");
        assert_eq!((&item.allow_always, &item.allow_scope), (&None, &None));
        s.core.queue.remove(&item.id).unwrap();
    }
}

/// An end that never comes keeps the file for a minute only, but a card that stands keeps it as long as it stands.
#[test]
fn a_kept_file_comes_back_after_a_minute() {
    let mut s = Seats::new("rights-late", 2);
    let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
    let path = s.core.home.join("settings.json");
    let file = crate::rights_files::find(&s.core.home, &path).unwrap();
    let now = queue::now_ms();
    let edit = |id: &str| queue::rights::Edit::of(id, &json!({"tool_use_id": call(id)}));
    let mut keep = |id: &str, at: u64| s.core.queue.keep_rights(file.clone(), edit(id), at, None);
    assert!(keep(&one, now));
    assert!(!keep(&two, now + 59_999));
    assert!(keep(&two, now + 60_000));
    assert!(holds(&mut s.core, &two, "ev", &path));
    let later = now + 3_600_000;
    assert!(
        !s.core.queue.keep_rights(file, edit(&one), later, None),
        "its card stands"
    );
}

/// Without a window nobody can say yes: no wait, also in a place where other cards wait, and no card stays behind.
#[test]
fn without_a_window_the_card_ends_at_once() {
    let mut s = Seats::new("rights-window", 1);
    let (id, home) = (s.ids[0].clone(), s.core.home.clone());
    crate::ledger::Ledger::open(&home)
        .set_rule(&home, |p| {
            p.profile = Some("unattended".into());
            Ok(())
        })
        .unwrap();
    let path = home.join("settings.json");
    assert!(holds(&mut s.core, &id, "with", &path));
    s.core.queue.client_until = 0;
    let now = queue::now_ms();
    assert!(!s.core.queue.hook_waits("with", now), "the window is gone");
    s.core.unattended_denies(now);
    assert!(!s.core.queue.hook_waits("with", now), "after the pass too");
    s.core.queue.end_hook("with");
    s.core.unanswered_hold(&id, "with");
    assert!(card(&s.core, &id, "with").is_none(), "nothing answers it");
    assert!(!holds(&mut s.core, &id, "none", &path), "no window at all");
}

/// Every Claude session has the check, for each edit tool, and a run of it that fails stops the edit.
#[test]
fn each_claude_session_starts_with_the_check() {
    let home = scratch("rights-start");
    let mut core = Sessions::open(&home).unwrap();
    approve_fake_claude(&home, &[]);
    fs::create_dir_all(home.join("team/home")).unwrap();
    let project = home.join("project");
    fs::create_dir_all(&project).unwrap();
    core.settings.disable_hook_injection = true;
    for project in [project, crate::team::Team::open(&home).home()] {
        let mut launch = core
            .launch(StartSession {
                project: project.clone(),
                ..claude_start(&home, &[])
            })
            .owner_start()
            .prepare()
            .unwrap();
        let id = core.start(&launch).unwrap().id;
        launch.committed = true;
        let file = fs::read(home.join(format!("hooks-{id}.json"))).unwrap();
        let file: Value = serde_json::from_slice(&file).unwrap();
        let entries = file["hooks"]["PreToolUse"].as_array().unwrap();
        let own = |e: &&Value| {
            let command = e["hooks"][0]["command"].as_str();
            command.is_some_and(|c| c.ends_with(" hook rights"))
        };
        let entry = entries.iter().find(own).expect("the check");
        assert_eq!(entry["matcher"], "Edit|MultiEdit|Write|NotebookEdit");
        let run = &entry["hooks"][0];
        assert_eq!(run["onFailure"], "block");
        assert_eq!(run["timeout"], queue::HOLD_HOOK_TIMEOUT_SECS);
        assert_eq!(run["if"], Value::Null, "it looks at every edit");
    }
    let _ = core.handle(Request::Stop);
    fs::remove_dir_all(home).unwrap();
}

/// No completion hook is needed once the exact bytes allowed by the user stand on disk.
#[test]
fn an_approved_result_gives_the_file_back_without_completion_hooks() {
    let mut s = Seats::new("rights-written", 2);
    let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
    let path = s.core.home.join("settings.json");
    let before = r#"{"on":false}"#;
    let after = r#"{"on":true}"#;
    fs::write(&path, before).unwrap();
    let which = json!({"tool_use_id": call(&one), "result": crate::library::scan::sha256_hex(after.as_bytes())});
    assert_eq!(
        asks_for(&mut s.core, &one, "settings.json", "auto", which),
        "card"
    );
    assert!(holds(&mut s.core, &one, "ev", &path));
    let item = card(&s.core, &one, "ev").unwrap();
    s.core
        .answer_inner(
            &item.id,
            queue::Answer::AllowOnce,
            true,
            None,
            false,
            queue::now_ms(),
        )
        .unwrap();
    // Unwritten, missing, a different result, and equivalent JSON with different bytes all stay held.
    assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), TAKEN);
    fs::remove_file(&path).unwrap();
    assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), TAKEN);
    for text in [r#"{"on":2}"#, r#"{ "on": true }"#] {
        fs::write(&path, text).unwrap();
        assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), TAKEN);
    }
    fs::write(&path, after).unwrap();
    assert_eq!(asks(&mut s.core, &two, "settings.json", "auto"), "card");
    // Releasing the file gives the next edit a question, never permission.
    assert!(holds(&mut s.core, &two, "ev-2", &path));
    let next = card(&s.core, &two, "ev-2").unwrap();
    assert_eq!(next.outward.as_deref(), Some("rights"));
    assert!(check_answer(&next, &queue::Answer::AllowOnce, true).is_err());
    assert_eq!((&next.allow_always, &next.allow_scope), (&None, &None));
}

#[test]
fn a_result_without_the_users_yes_does_not_give_the_file_back() {
    let mut s = Seats::new("rights-not-allowed", 2);
    let (one, two) = (s.ids[0].clone(), s.ids[1].clone());
    let path = s.core.home.join("settings.json");
    let after = r#"{"on":true}"#;
    fs::write(&path, after).unwrap();
    let which = json!({"tool_use_id": call(&one), "result": crate::library::scan::sha256_hex(after.as_bytes())});
    assert_eq!(
        asks_for(&mut s.core, &one, "settings.json", "auto", which),
        "card"
    );
    assert_eq!(
        asks(&mut s.core, &two, "settings.json", "auto"),
        TAKEN,
        "no card yet"
    );
    assert!(holds(&mut s.core, &one, "ev", &path));
    assert_eq!(
        asks(&mut s.core, &two, "settings.json", "auto"),
        TAKEN,
        "no yes yet"
    );
}
