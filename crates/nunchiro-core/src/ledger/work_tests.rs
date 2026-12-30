//! The kind of work on a task: who must name it, who may change it, and what it never changes. The requests are JSON, as
//! each program sends them.
use super::item_ops_tests::{scratch, start_shell};
use super::*;
use crate::api::Reply;
use crate::grants::Caller;
use crate::sessions::Sessions;
use serde_json::{Value, json};

/// A place with its coordinator, a live session.
struct World {
    home: PathBuf,
    place: PathBuf,
    lead: String,
    registry: std::sync::Mutex<Sessions>,
}

impl World {
    fn new(name: &str) -> Self {
        let home = scratch(name);
        let place = home.join("proj");
        std::fs::create_dir_all(&place).unwrap();
        let mut core = Sessions::open(&home).unwrap();
        let lead = start_shell(&mut core, &home, &place, "Lead");
        Ledger::open(&home)
            .set_rule(&place, |p| {
                p.coordinator = Some(lead.clone());
                Ok(())
            })
            .unwrap();
        Self {
            home,
            place,
            lead,
            registry: std::sync::Mutex::new(core),
        }
    }

    fn ask(
        &self,
        agent: bool,
        op: &str,
        id: &str,
        text: &str,
        item: Value,
    ) -> Result<Value, String> {
        let request = json!({"op": "task", "operation": op, "id": id, "text": text,
            "project": self.place, "item": item});
        let caller = Caller {
            id: self.lead.clone(),
            project: self.place.clone(),
        };
        let request = serde_json::from_value(request).unwrap();
        match dispatch(&self.registry, agent.then_some(&caller), request)? {
            Reply::Tasks { tasks, .. } => Ok(json!(tasks)),
            other => panic!("tasks expected, got {other:?}"),
        }
    }

    fn agent(&self, title: &str, item: Value) -> Result<Value, String> {
        Ok(self.ask(true, "new", "", title, item)?[0].take())
    }

    fn user(&self, title: &str, item: Value) -> Result<Value, String> {
        Ok(self.ask(false, "new", "", title, item)?[0].take())
    }

    /// `task work <id> <kind>`.
    fn change(&self, agent: bool, task: &Value, kind: &str) -> Result<Value, String> {
        let id = task["id"].as_str().unwrap();
        Ok(self.ask(agent, "work", id, kind, Value::Null)?[0].take())
    }

    fn tasks(&self) -> Vec<Task> {
        Ledger::open(&self.home).list().unwrap()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if let Ok(mut core) = self.registry.lock() {
            let _ = core.handle(crate::api::Request::Stop);
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

const KINDS: [&str; 13] = [
    "code",
    "small",
    "review",
    "security",
    "security_review",
    "screens",
    "web",
    "writing",
    "research",
    "read",
    "stuck",
    "apps",
    "other",
];

fn names_every_kind(refusal: &str) {
    for kind in KINDS {
        assert!(
            refusal.contains(&format!("\n  {kind}: ")),
            "{kind}: {refusal}"
        );
    }
}

#[test]
fn agent_without_a_kind_is_refused_with_the_list() {
    let w = World::new("work-needed");
    let refused = w.agent("Fix the lexer", json!({"work": ""})).unwrap_err();
    assert!(refused.starts_with("work_needed: "), "{refused}");
    assert!(refused.contains("--work"), "{refused}");
    names_every_kind(&refused);
    assert!(w.tasks().is_empty(), "nothing is created");
    let made = w.agent("Fix the lexer", json!({"work": "code"})).unwrap();
    assert_eq!(made["work"], json!({"row": "code"}));
}

#[test]
fn a_repeated_request_is_never_refused() {
    let w = World::new("work-repeat");
    let first = w
        .agent("Fix the lexer", json!({"work": "code", "request_id": "r1"}))
        .unwrap();
    let again = w
        .agent("Fix the lexer", json!({"work": "", "request_id": "r1"}))
        .unwrap();
    assert_eq!(first["id"], again["id"]);
    assert_eq!(again["work"]["row"], "code");
}

#[test]
fn unknown_work_is_refused_with_the_list() {
    let w = World::new("work-unknown");
    for refused in [
        w.agent("Fix the lexer", json!({"work": "codes"})),
        w.user("Fix the lexer", json!({"work": "codes"})),
    ] {
        let refused = refused.unwrap_err();
        assert!(refused.contains("codes"), "{refused}");
        names_every_kind(&refused);
    }
    assert!(w.tasks().is_empty());
    let made = w.user("Fix the lexer", json!({"work": "code"})).unwrap();
    assert!(w.change(false, &made, "codes").is_err());
}

#[test]
fn other_is_a_valid_kind() {
    let w = World::new("work-other");
    for kind in KINDS {
        let made = w.agent(&format!("A task of {kind}"), json!({"work": kind}));
        assert_eq!(made.unwrap()["work"]["row"], kind);
    }
}

#[test]
fn user_task_without_a_kind_is_never_refused() {
    let w = World::new("work-user");
    for (title, item) in [
        ("one", Value::Null),
        ("two", json!({})),
        ("three", json!({"work": ""})),
    ] {
        assert!(w.user(title, item).unwrap()["work"].is_null());
    }
    let named = w.user("four", json!({"work": "code"})).unwrap();
    assert_eq!(named["work"], json!({"row": "code", "by_owner": true}));
}

#[test]
fn older_command_line_is_accepted_without_a_kind() {
    let w = World::new("work-older");
    for (title, item) in [("one", Value::Null), ("two", json!({"request_id": "r1"}))] {
        assert!(w.agent(title, item).unwrap()["work"].is_null());
    }
}

#[test]
fn core_made_task_is_never_refused() {
    let w = World::new("work-core");
    let ledger = Ledger::open(&w.home);
    let made = ledger
        .worktree_made(&w.place, "lead", &w.home.join("tree"), "lexer", 1)
        .unwrap();
    assert!(json!(made)["work"].is_null());
    // The Lead names that task later: the kind comes with the name.
    let named = w.agent("lexer", json!({"work": "code"})).unwrap();
    assert_eq!(
        (&named["id"], &named["work"]["row"]),
        (&json!(made.id), &json!("code"))
    );
}

#[test]
fn the_same_outcome_again_follows_the_rule_of_a_change() {
    let w = World::new("work-again");
    w.agent("Fix the lexer", json!({"work": "code"})).unwrap();
    let up = w
        .agent("Fix the lexer", json!({"work": "security"}))
        .unwrap();
    assert_eq!(up["work"]["row"], "security");
    assert!(w.agent("Fix the lexer", json!({"work": "code"})).is_err());
    let kept = w.user("Fix the lexer", json!({"work": ""})).unwrap();
    assert_eq!(kept["work"]["row"], "security");
    assert_eq!(w.tasks().len(), 1);
}

#[test]
fn agent_cannot_lower_security() {
    let w = World::new("work-lower");
    for kind in ["security", "security_review"] {
        let made = w.agent(kind, json!({"work": "code"})).unwrap();
        assert_eq!(w.change(true, &made, kind).unwrap()["work"]["row"], kind);
        let refused = w.change(true, &made, "code").unwrap_err();
        assert!(refused.contains("only the user"), "{refused}");
        let lowered = w.change(false, &made, "code").unwrap();
        assert_eq!(lowered["work"], json!({"row": "code", "by_owner": true}));
    }
}

#[test]
fn agent_cannot_change_the_users_kind() {
    let w = World::new("work-users");
    let made = w.user("Fix the lexer", json!({"work": "writing"})).unwrap();
    assert!(w.change(true, &made, "code").is_err());
    assert_eq!(
        w.change(true, &made, "writing").unwrap()["work"],
        made["work"]
    );
    let up = w.change(true, &made, "security").unwrap();
    assert_eq!(up["work"]["row"], "security");
    let free = w.agent("Write the guide", json!({"work": "code"})).unwrap();
    assert_eq!(
        w.change(true, &free, "writing").unwrap()["work"]["row"],
        "writing"
    );
}

#[test]
fn only_an_open_task_and_only_its_coordinator_or_the_user() {
    let w = World::new("work-who");
    let made = w.user("Fix the lexer", Value::Null).unwrap();
    let worker = {
        let mut core = w.registry.lock().unwrap();
        start_shell(&mut core, &w.home, &w.place, "Worker")
    };
    let request = json!({"op": "task", "operation": "work", "id": made["id"], "text": "code"});
    let caller = Caller {
        id: worker,
        project: w.place.clone(),
    };
    let request = serde_json::from_value(request).unwrap();
    let refused = dispatch(&w.registry, Some(&caller), request).unwrap_err();
    assert!(refused.contains("coordinator"), "{refused}");
    w.ask(false, "drop", made["id"].as_str().unwrap(), "", Value::Null)
        .unwrap();
    let closed = w.change(false, &made, "code").unwrap_err();
    assert!(closed.contains("is closed"), "{closed}");
}

#[test]
fn work_and_touched_files_are_two_fields() {
    let w = World::new("work-two-fields");
    let made = w.agent("Fix the lexer", json!({"work": "code"})).unwrap();
    let id = made["id"].as_str().unwrap();
    let changed = Ledger::open(&w.home)
        .change_task_with_wakes(id, |t, _| {
            t.kind = Some("Rust".into());
            Ok(true)
        })
        .unwrap();
    let changed = json!(changed);
    assert_eq!(
        (&changed["kind"], &changed["work"]["row"]),
        (&json!("Rust"), &json!("code"))
    );
}

#[test]
fn a_stored_word_of_a_newer_app_is_kept() {
    let w = World::new("work-newer");
    let made = w.agent("Fix the lexer", json!({"work": "code"})).unwrap();
    let file = w.home.join("ledger.json");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("\"row\": \"code\"", "\"row\": \"music\""),
    )
    .unwrap();
    w.user("Another", Value::Null).unwrap();
    let kept = w.tasks().into_iter().find(|t| made["id"] == t.id.as_str());
    assert_eq!(json!(kept)["work"]["row"], "music");
}

#[test]
fn child_takes_the_kind_of_its_parent() {
    let w = World::new("work-child");
    let parent = w.user("Parent", json!({"work": "writing"})).unwrap();
    for (title, item) in [
        ("one", json!({"parent": parent["id"], "work": ""})),
        ("two", json!({"parent": parent["id"]})),
    ] {
        let child = w.agent(title, item).unwrap();
        assert_eq!(child["work"], json!({"row": "writing"}));
    }
    let own = json!({"parent": parent["id"], "work": "code"});
    assert_eq!(
        w.agent("three", own).unwrap()["work"],
        json!({"row": "code"})
    );
}

/// With `--work code` in the first call the same child is allowed (`child_takes_the_kind_of_its_parent`).
#[test]
fn kind_that_a_child_only_inherited_is_not_the_users_word() {
    let w = World::new("work-inherited");
    let parent = w.user("Parent", json!({"work": "writing"})).unwrap();
    let item = json!({"parent": parent["id"], "work": ""});
    let child = w.agent("Child", item).unwrap();
    let changed = w.change(true, &child, "code");
    assert_eq!(changed.unwrap()["work"]["row"], "code");
}

#[test]
fn inherited_security_stays_security_for_an_agent() {
    let w = World::new("work-inherited-security");
    let parent = w.user("Parent", json!({"work": "security"})).unwrap();
    let below = |parent: &Value, kind: &str| {
        let item = json!({"parent": parent["id"], "work": kind});
        w.agent(&format!("{kind} below {}", parent["id"]), item)
    };
    let child = below(&parent, "").unwrap();
    assert_eq!(child["work"], json!({"row": "security"}));
    for refused in [
        w.change(true, &child, "small"),
        below(&child, "small"),
        below(&parent, "small"),
    ] {
        let refused = refused.unwrap_err();
        assert!(refused.contains("only the user"), "{refused}");
    }
    assert_eq!(
        below(&child, "").unwrap()["work"],
        json!({"row": "security"})
    );
}

/// The parent became security after the child was made.
#[test]
fn agent_cannot_lower_a_task_whose_parent_is_security_now() {
    let w = World::new("work-parent-now");
    let parent = w.agent("Parent", json!({"work": "code"})).unwrap();
    let item = |kind: &str| json!({"parent": parent["id"], "work": kind});
    let child = w.agent("Child", item("code")).unwrap();
    let old = w.agent("Old", json!({"parent": parent["id"]})).unwrap();
    let id = old["id"].as_str().unwrap();
    let bare = Ledger::open(&w.home).change_task_with_wakes(id, |t, _| {
        t.work = None;
        Ok(true)
    });
    bare.unwrap();
    w.change(false, &parent, "security").unwrap();
    for refused in [
        w.change(true, &child, "small"),
        w.agent("Child", item("small")),
        w.change(true, &old, "code"),
        w.agent("Old", item("code")),
    ] {
        let refused = refused.unwrap_err();
        assert!(refused.contains("only the user"), "{refused}");
    }
    // Its own word stays until somebody changes it.
    for same in [
        w.change(true, &child, "code"),
        w.agent("Child", item("code")),
        w.agent("Child", item("")),
    ] {
        assert_eq!(same.unwrap()["work"], json!({"row": "code"}));
    }
    let up = w.change(true, &old, "security_review").unwrap();
    assert_eq!(up["work"]["row"], "security_review");
    assert_eq!(
        w.change(false, &child, "small").unwrap()["work"]["row"],
        "small"
    );
}

#[test]
fn old_task_without_a_kind_comes_back_as_it_was() {
    let w = World::new("work-old-task");
    let old = w.user("Fix the lexer", Value::Null).unwrap();
    let again = w.agent("Fix the lexer", json!({"work": ""})).unwrap();
    assert_eq!((&again["id"], &again["work"]), (&old["id"], &Value::Null));
    assert_eq!(w.tasks().len(), 1);
}

#[test]
fn child_of_a_parent_without_a_kind_must_name_one() {
    let w = World::new("work-child-none");
    let parent = w.user("Parent", Value::Null).unwrap();
    let item = json!({"parent": parent["id"], "work": ""});
    let refused = w.agent("Child", item.clone()).unwrap_err();
    assert!(refused.starts_with("work_needed: "), "{refused}");
    assert_eq!(w.tasks().len(), 1);
    assert!(w.user("Child", item).unwrap()["work"].is_null());
}

#[test]
fn agent_cannot_split_security_into_a_lower_kind() {
    let w = World::new("work-split");
    let parent = w.agent("Parent", json!({"work": "security"})).unwrap();
    let item = |kind: &str| json!({"parent": parent["id"], "work": kind});
    let refused = w.agent("Child", item("small")).unwrap_err();
    assert!(refused.contains("only the user"), "{refused}");
    assert_eq!(w.tasks().len(), 1);
    let review = w.agent("Review", item("security_review")).unwrap();
    assert_eq!(review["work"]["row"], "security_review");
}

#[test]
fn user_can_split_security_into_a_lower_kind() {
    let w = World::new("work-split-user");
    let parent = w.agent("Parent", json!({"work": "security"})).unwrap();
    let item = json!({"parent": parent["id"], "work": "small"});
    let child = w.user("Child", item).unwrap();
    assert_eq!(child["work"], json!({"row": "small", "by_owner": true}));
}

#[test]
fn only_the_users_change_of_an_agents_kind_is_counted() {
    let w = World::new("work-corrected");
    let load = || super::results::load(&w.home).unwrap().unwrap();
    let counted = || load().kind_corrected;
    let named = w.agent("Fix the lexer", json!({"work": "code"})).unwrap();
    w.change(true, &named, "small").unwrap();
    assert!(counted().is_empty(), "the agent changed its own word");
    w.change(false, &named, "review").unwrap();
    w.change(false, &named, "stuck").unwrap();
    assert_eq!(counted(), [("small".to_string(), 1)].into());
}

/// A Lead copies these commands: one without its kind costs a refused call each time.
#[test]
fn every_guide_command_that_makes_a_task_names_a_kind() {
    let guides = Path::new(env!("CARGO_MANIFEST_DIR")).join("../nunchiro/guides");
    let mut texts = vec![crate::sessions::answer::GOAL_NEXT.to_string()];
    let mut folders = vec![guides.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "md") {
                texts.push(std::fs::read_to_string(path).unwrap());
            }
        }
    }
    let makes = |command: &str| {
        [
            "nunchiro task new ",
            "nunchiro board add ",
            "nunchiro board create ",
        ]
        .iter()
        .any(|start| command.starts_with(start))
            || command.starts_with("nunchiro agent start ") && command.contains("--item new:")
    };
    let commands: Vec<&str> = (texts.iter())
        .flat_map(|text| text.split(['`', '\n']))
        .filter(|command| makes(command))
        .collect();
    assert!(commands.len() >= 4, "{commands:?}");
    for command in commands {
        assert!(command.contains("--work <kind>"), "{command}");
    }
    let guide = std::fs::read_to_string(guides.join("orchestration/guide.md")).unwrap();
    for kind in KINDS {
        assert!(guide.contains(&format!("`{kind}`")), "{kind}");
    }
}

/// A plan of three: `b` stands before its parent `a`, and `c` has none.
fn plan(a: &str, b: &str, c: &str) -> String {
    format!(
        "[[agent]]\nid='b'\nprompt='Second'\nparent='a'\n{b}\n[[agent]]\nid='a'\nprompt='First'\n{a}\n\
         [[agent]]\nid='c'\nprompt='Third'\n{c}\n"
    )
}

#[test]
fn fanout_names_the_entry_without_a_kind_and_creates_nothing() {
    let w = World::new("work-fanout");
    let asked = json!({"work": ""});
    let send =
        |agent: bool, plan: String, item: &Value| w.ask(agent, "fanout", "", &plan, item.clone());
    let refused = send(true, plan("work='code'", "", ""), &asked).unwrap_err();
    assert!(
        refused.contains("agent \"c\"") && refused.contains("work_needed: "),
        "{refused}"
    );
    names_every_kind(&refused);
    let lower = plan("work='security'", "work='small'", "work='code'");
    let refused = send(true, lower.clone(), &asked).unwrap_err();
    assert!(
        refused.contains("agent \"b\"") && refused.contains("only the user"),
        "{refused}"
    );
    for agent in [true, false] {
        assert!(send(agent, plan("work='codes'", "", ""), &asked).is_err());
    }
    assert!(w.tasks().is_empty(), "nothing is created");
    let made = send(true, plan("work='writing'", "", "work='code'"), &asked).unwrap();
    let kinds: Vec<_> = (0..3).map(|i| made[i]["work"]["row"].clone()).collect();
    assert_eq!(kinds, ["writing", "writing", "code"]);
    // The user, and the command line of an older app, which sends no word at all.
    let free = send(false, plan("", "", ""), &asked).unwrap();
    assert!(free[0]["work"].is_null());
    assert!(send(true, plan("", "", ""), &Value::Null).unwrap()[0]["work"].is_null());
    assert_eq!(
        send(false, lower, &asked).unwrap()[0]["work"]["row"],
        "small"
    );
}

#[test]
fn every_kind_has_a_row_of_models() {
    let none = std::collections::BTreeMap::new();
    for (kind, _) in super::work::KINDS {
        assert_eq!(crate::staffing::rows::row_id(kind, false, false), kind);
        assert!(crate::staffing::rows::row(&none, kind).is_ok(), "{kind}");
    }
}

#[test]
fn preview_of_a_fanout_refuses_what_the_real_one_refuses() {
    let w = World::new("work-preview");
    let who = Who {
        conversation: None,
        place: Some(w.place.clone()),
        lead: None,
        decides: true,
        session: Some(w.lead.clone()),
        name: "Lead".into(),
    };
    let asked = super::work::Named {
        word: Some(""),
        owner: false,
    };
    let preview = |plan: String| Ledger::open(&w.home).fanout(&who, &plan, true, asked, 1);
    let refused = preview(plan("work='code'", "", "")).unwrap_err();
    assert!(refused.contains("agent \"c\": work_needed: "), "{refused}");
    let lower = plan("work='security'", "work='small'", "work='code'");
    assert!(preview(lower).unwrap_err().contains("agent \"b\""));
    assert!(preview(plan("work='code'", "", "work='code'")).is_ok());
    assert!(w.tasks().is_empty());
}

#[test]
fn work_changes_no_permission_and_no_review_need() {
    let w = World::new("work-no-rights");
    let ledger = Ledger::open(&w.home);
    let rules = ledger.place(&w.place);
    let builder = crate::roles::Roles::open(&w.home).get("builder").unwrap();
    let mut seen = vec![];
    for kind in ["", "code", "security", "other"] {
        let item = if kind.is_empty() {
            Value::Null
        } else {
            json!({"work": kind})
        };
        let made = w.user(&format!("A task of {kind:?}"), item).unwrap();
        let task = w
            .tasks()
            .into_iter()
            .find(|t| made["id"] == t.id.as_str())
            .unwrap();
        assert_eq!(made["work"]["row"].as_str().unwrap_or_default(), kind);
        let diff = Diff::Known { files: vec![] };
        let limit = crate::api::PermissionChoice::Auto;
        seen.push((
            format!(
                "{:?}",
                review::need(&task, &rules, Some("r"), &diff, Some(0), None)
            ),
            staff_args(&w.home, &ledger, &task, &builder, limit),
        ));
    }
    assert!(seen.windows(2).all(|two| two[0] == two[1]), "{seen:?}");
}
