//! Shown names of groups, own groups, and the group of a bot that was changed since it was made: `team/groups.json`.
//! Every request goes in as the window sends it.
use super::*;
use serde_json::{Value, json};

type Reg = std::sync::Mutex<crate::sessions::Sessions>;

fn ask(reg: &Reg, home: &Path, op: Value) -> Result<Value, String> {
    let op: Op = serde_json::from_value(op).map_err(|e| e.to_string())?;
    window(reg, home, op).map(|reply| serde_json::to_value(reply).unwrap())
}
fn start() -> (PathBuf, Reg) {
    let home = home();
    let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    (home, reg)
}
/// A bot whose first group is `group`, as the window makes one.
fn bot(reg: &Reg, home: &Path, name: &str, group: Option<&str>) -> String {
    let reply = ask(
        reg,
        home,
        json!({"op": "bot_new", "name": name, "job": "Sorts the bills."}),
    )
    .unwrap();
    let id = reply["made"].as_str().unwrap().to_string();
    if let Some(group) = group {
        fs::write(
            home.join("team").join(&id).join("group.json"),
            json!({"v": 1, "group": group}).to_string(),
        )
        .unwrap();
    }
    id
}
fn list(reg: &Reg, home: &Path) -> Value {
    ask(reg, home, json!({"op": "team_list"})).unwrap()["group_choices"].clone()
}
fn edit(rev: u64, names: Value, own: Value) -> Value {
    json!({"op": "bot_groups", "rev": rev, "names": names, "own": own})
}
fn put(rev: u64, id: &str, group: &str) -> Value {
    json!({"op": "bot_group", "rev": rev, "id": id, "group": group})
}
const CHANGED: &str = "The groups changed. Look again.";

#[test]
fn a_changed_name_and_an_own_group_stay_after_a_restart_and_keep_their_bots() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let seen = ask(
        &reg,
        &home,
        edit(
            0,
            json!({"money": " Shop money ", "work": ""}),
            json!([{"name": "Shop"}]),
        ),
    )
    .unwrap();
    let choices = &seen["group_choices"];
    assert_eq!(
        (&choices["rev"], &choices["names"]),
        (&json!(1), &json!({"money": "Shop money"}))
    );
    let shop = choices["own"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(choices["own"], json!([{"id": shop, "name": "Shop"}]));
    assert_eq!(
        choices["bots"],
        json!({&bills: "money"}),
        "a changed name keeps its bots"
    );
    ask(&reg, &home, put(1, &bills, &shop)).unwrap();
    drop(reg);

    let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let now = list(&reg, &home);
    assert_eq!(
        (&now["rev"], &now["bots"]),
        (&json!(2), &json!({&bills: shop}))
    );
    assert_eq!(now["names"], json!({"money": "Shop money"}));
    // An empty name gives the built-in one back.
    let back = ask(
        &reg,
        &home,
        edit(
            2,
            json!({"money": " "}),
            json!([{"id": shop, "name": "Shop"}]),
        ),
    )
    .unwrap();
    assert_eq!(back["group_choices"]["names"], json!({}));
}

#[test]
fn a_removed_own_group_gives_each_bot_its_first_group_back() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let plain = bot(&reg, &home, "Plain", None);
    let first = |id: &str| fs::read(home.join("team").join(id).join("group.json")).unwrap();
    let before = first(&bills);
    let seen = ask(
        &reg,
        &home,
        edit(0, json!({}), json!([{"name": "Shop"}, {"name": "Garden"}])),
    )
    .unwrap();
    let own = seen["group_choices"]["own"].clone();
    let [shop, garden] = [0, 1].map(|i| own[i]["id"].as_str().unwrap().to_string());
    ask(&reg, &home, put(1, &bills, "code")).unwrap(); // a later choice of a built-in group is a choice too
    ask(&reg, &home, put(2, &bills, &shop)).unwrap();
    ask(&reg, &home, put(3, &plain, &shop)).unwrap();
    assert_eq!(
        first(&bills),
        before,
        "a change never writes the first group"
    );
    let left = ask(
        &reg,
        &home,
        edit(4, json!({}), json!([{"id": garden, "name": "Garden"}])),
    )
    .unwrap();
    let choices = &left["group_choices"];
    assert_eq!(
        choices["bots"],
        json!({&bills: "money"}),
        "the other bot has no first group: the window shows Work"
    );
    assert_eq!(choices["own"], json!([{"id": garden, "name": "Garden"}]));
    assert_eq!(left["bots"].as_array().unwrap().len(), 2, "no bot is lost");
}

/// What the window needs to say where the bots of an own group go when it is removed.
#[test]
fn the_first_group_of_a_bot_in_an_own_group_is_named() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let plain = bot(&reg, &home, "Plain", None);
    let coder = bot(&reg, &home, "Coder", Some("life"));
    let seen = ask(&reg, &home, edit(0, json!({}), json!([{"name": "Shop"}]))).unwrap();
    let choices = &seen["group_choices"];
    assert!(
        choices.get("first").is_none(),
        "no bot is in one: {choices}"
    );
    let shop = choices["own"][0]["id"].as_str().unwrap().to_string();
    ask(&reg, &home, put(1, &bills, &shop)).unwrap();
    ask(&reg, &home, put(2, &plain, &shop)).unwrap();
    ask(&reg, &home, put(3, &coder, "code")).unwrap();
    let now = list(&reg, &home);
    assert_eq!(
        now["bots"],
        json!({&bills: shop, &plain: shop, &coder: "code"})
    );
    assert_eq!(
        now["first"],
        json!({&bills: "money"}),
        "only a bot in an own group, and only one that has a first group"
    );
    let now = ask(&reg, &home, edit(4, json!({}), json!([]))).unwrap()["group_choices"].clone();
    assert_eq!(now["bots"], json!({&bills: "money", &coder: "code"}));
    assert!(now.get("first").is_none(), "{now}");
}

#[test]
fn a_window_that_read_an_older_list_changes_nothing() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let seen = ask(&reg, &home, edit(0, json!({}), json!([{"name": "Shop"}]))).unwrap();
    let shop = seen["group_choices"]["own"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ask(&reg, &home, put(1, &bills, &shop)).unwrap();
    assert_eq!(
        ask(&reg, &home, put(1, &bills, "code")).unwrap_err(),
        CHANGED
    );
    assert_eq!(
        ask(&reg, &home, edit(1, json!({}), json!([]))).unwrap_err(),
        CHANGED
    );
    let now = list(&reg, &home);
    assert_eq!(
        (&now["rev"], &now["bots"]),
        (&json!(2), &json!({&bills: shop}))
    );
}

#[test]
fn names_and_groups_have_limits() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", None);
    let own = |names: &[&str]| Value::Array(names.iter().map(|n| json!({"name": n})).collect());
    let many: Vec<String> = (0..25).map(|i| format!("Group {i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for (names, own) in [
        (json!({}), own(&many)),
        (json!({}), own(&["Shop", " shop "])),
        (json!({}), own(&["Money"])),
        (json!({"money": "Shop"}), own(&["Shop"])),
        (json!({"money": "Work"}), own(&[])),
        (json!({"coding": "Shop"}), own(&[])), // an older word is no name of a group here
        (json!({}), own(&[" "])),
        (json!({}), own(&[&"x".repeat(41)])),
        (json!({}), own(&["Sh\u{202e}op"])),
        (json!({}), own(&["Sh\nop"])),
        (json!({}), json!([{"id": "g-unknown", "name": "Shop"}])),
    ] {
        assert!(
            ask(&reg, &home, edit(0, names.clone(), own.clone())).is_err(),
            "{names} {own}"
        );
    }
    assert!(ask(&reg, &home, put(0, &bills, "g-unknown")).is_err());
    assert!(ask(&reg, &home, put(0, "no-bot", "code")).is_err());
    assert!(
        !home.join("team/groups.json").exists(),
        "a refused change writes nothing"
    );
    // A renamed built-in group leaves its old name free.
    ask(
        &reg,
        &home,
        edit(0, json!({"money": "Shop"}), own(&["Money"])),
    )
    .unwrap();
}

#[test]
fn a_file_that_cannot_be_read_is_said_and_never_written_over() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let path = home.join("team/groups.json");
    for text in [
        "{ broken",
        r#"{"v":2,"rev":1,"names":{},"own":[],"bots":{}}"#,
        r#"{"v":1,"rev":1,"names":{},"own":[],"bots":{},"later":1}"#,
        r#"{"v":1,"rev":1,"names":{},"own":[{"id":"g-1","name":"Shop"},{"id":"g-1","name":"Garden"}],"bots":{}}"#,
        // Lists in the place of objects with field names, and a bot that is there twice.
        "[1,1,{},[],{}]",
        r#"{"v":1,"rev":1,"names":{},"own":[["g-1","Shop"]],"bots":{}}"#,
        r#"{"v":1,"rev":1,"names":{},"own":[],"bots":{"b":"code","b":"life"}}"#,
    ] {
        fs::write(&path, text).unwrap();
        let now = list(&reg, &home);
        assert_eq!(
            (&now["unread"], &now["bots"]),
            (&json!(true), &json!({&bills: "money"})),
            "{text}"
        );
        for op in [
            put(1, &bills, "code"),
            put(0, &bills, "code"),
            edit(1, json!({}), json!([])),
        ] {
            assert!(
                ask(&reg, &home, op).unwrap_err().contains("cannot be read"),
                "{text}"
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn a_failed_write_leaves_the_groups_as_they_were() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    ask(&reg, &home, edit(0, json!({}), json!([{"name": "Shop"}]))).unwrap();
    let path = home.join("team/groups.json");
    let before = fs::read(&path).unwrap();
    // It can be read and not replaced (immutable). A folder without write permission would get it back before the write.
    let flag = |f: &str| {
        let done = std::process::Command::new("chflags")
            .arg(f)
            .arg(&path)
            .status();
        assert!(done.unwrap().success());
    };
    flag("uchg");
    let failed = ask(&reg, &home, put(1, &bills, "code"));
    flag("nouchg");
    assert!(failed.is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    ask(&reg, &home, put(1, &bills, "code")).unwrap();
}

/// An import keeps the name of the own group it came from; the window can offer that group until the user chose one.
#[test]
fn the_group_that_a_bot_came_from_is_named_until_a_choice() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", None);
    fs::write(
        home.join("team").join(&bills).join("group.json"),
        r#"{"v":1,"group":"money","own":"Shop"}"#,
    )
    .unwrap();
    let now = list(&reg, &home);
    assert_eq!(now["bots"], json!({&bills: "money"}));
    assert_eq!(now["came_from"], json!({&bills: "Shop"}));
    let now = ask(&reg, &home, put(0, &bills, "code")).unwrap()["group_choices"].clone();
    assert_eq!(now["bots"], json!({&bills: "code"}));
    assert!(now.get("came_from").is_none(), "{now}");
}

/// The user took it into an own group and removed that group: it is in its first group again, and the old name stays away.
#[test]
fn the_group_that_a_bot_came_from_stays_forgotten_after_a_choice() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", None);
    fs::write(
        home.join("team").join(&bills).join("group.json"),
        r#"{"v":1,"group":"money","own":"Shop"}"#,
    )
    .unwrap();
    let now = ask(&reg, &home, edit(0, json!({}), json!([{"name": "Garden"}]))).unwrap();
    let garden = now["group_choices"]["own"][0]["id"].as_str().unwrap();
    assert_eq!(now["group_choices"]["came_from"], json!({&bills: "Shop"}));
    ask(&reg, &home, put(1, &bills, garden)).unwrap();
    ask(&reg, &home, edit(2, json!({}), json!([]))).unwrap();
    drop(reg);
    let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let now = list(&reg, &home);
    assert_eq!(now["bots"], json!({&bills: "money"}));
    assert!(now.get("came_from").is_none(), "the name came back: {now}");
}

/// Every kind of space is one ordinary space in a name, none stays at its ends, and only then two names are compared.
#[test]
fn a_group_name_keeps_only_single_ordinary_spaces() {
    let (home, reg) = start();
    let names = json!({"money": "\u{a0}Shop \u{2003} money\u{3000}", "work": " \u{a0}"});
    let own = json!([{"name": "My\u{200a}\u{a0}Group\t"}]);
    let seen = ask(&reg, &home, edit(0, names, own)).unwrap()["group_choices"].clone();
    assert_eq!(seen["names"], json!({"money": "Shop money"}));
    assert_eq!(seen["own"][0]["name"], "My Group");
}

#[test]
fn two_group_names_that_differ_only_in_spaces_are_the_same() {
    let (home, reg) = start();
    for (names, own) in [
        (
            json!({}),
            json!([{"name": "My Group"}, {"name": "My  group"}]),
        ),
        (
            json!({}),
            json!([{"name": "My Group"}, {"name": "My\u{a0}Group"}]),
        ),
        (
            json!({"money": "My\u{200a}Group"}),
            json!([{"name": "My Group"}]),
        ),
    ] {
        assert_eq!(
            ask(&reg, &home, edit(0, names.clone(), own.clone())).unwrap_err(),
            "two groups have the same name",
            "{names} {own}"
        );
    }
}

/// An accent alone is a character that stands on nothing.
#[test]
fn a_group_name_needs_a_visible_character() {
    let (home, reg) = start();
    for (names, own) in [
        (json!({}), json!([{"name": "\u{301}"}])),
        (json!({"money": "\u{301} \u{301}"}), json!([])),
    ] {
        assert!(
            ask(&reg, &home, edit(0, names.clone(), own.clone())).is_err(),
            "{names} {own}"
        );
    }
}

const NO_SECRET: &str = "Choose a name without a password or key.";

#[test]
fn a_group_name_with_a_password_is_refused() {
    let (home, reg) = start();
    let seen = ask(&reg, &home, edit(0, json!({}), json!([{"name": "Shop"}]))).unwrap();
    let shop = seen["group_choices"]["own"][0]["id"].clone();
    for name in [
        "DB_PASSWORD=garden",
        "password: garden",
        "http://me:garden@shop.test",
    ] {
        for (names, own) in [
            (
                json!({}),
                json!([{"id": shop, "name": "Shop"}, {"name": name}]),
            ),
            (json!({}), json!([{"id": shop, "name": name}])),
            (
                json!({"money": name}),
                json!([{"id": shop, "name": "Shop"}]),
            ),
        ] {
            assert_eq!(
                ask(&reg, &home, edit(1, names, own)).map(|_| name),
                Err(NO_SECRET.into())
            );
        }
    }
    assert_eq!(
        list(&reg, &home)["rev"],
        1,
        "a refused name changes nothing"
    );
}

/// A file made by hand can hold such a name: no group is lost, and the next edit asks for another name.
#[test]
fn a_file_with_a_password_in_a_name_is_read_until_the_name_changes() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let held = json!([{"id": "g-1", "name": "password: garden"}, {"id": "g-2", "name": "Shop"}]);
    let store = json!({"v": 1, "rev": 1, "names": {}, "own": held, "bots": {&bills: "g-1"}});
    fs::write(home.join("team/groups.json"), store.to_string()).unwrap();
    let now = ask(&reg, &home, put(1, &bills, "g-2")).unwrap()["group_choices"].clone();
    assert_eq!(
        (&now["own"], &now["bots"]),
        (&held, &json!({&bills: "g-2"}))
    );
    assert_eq!(
        ask(&reg, &home, edit(2, json!({}), held.clone())).map(|_| ()),
        Err(NO_SECRET.into())
    );
    let own = json!([{"id": "g-1", "name": "Garden"}, {"id": "g-2", "name": "Shop"}]);
    let now = ask(&reg, &home, edit(2, json!({}), own.clone())).unwrap();
    assert_eq!(now["group_choices"]["own"], own);
}

#[test]
fn a_wrong_name_of_an_earlier_group_does_not_lose_the_built_in_one() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", None);
    fs::write(
        home.join("team").join(&bills).join("group.json"),
        json!({"v": 1, "group": "money", "own": "x".repeat(41)}).to_string(),
    )
    .unwrap();
    let now = list(&reg, &home);
    assert_eq!(now["bots"], json!({&bills: "money"}));
    assert!(now.get("came_from").is_none(), "{now}");
}

/// As its SOUL file and its reach; only the memory stays.
#[test]
fn a_removed_bot_leaves_no_group_file() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    let dir = home.join("team").join(&bills);
    ask(&reg, &home, json!({"op": "team_remove", "id": bills})).unwrap();
    assert!(dir.join("MEMORY.md").exists() && !dir.join("SOUL.md").exists());
    assert!(!dir.join("group.json").exists());
}

/// The way back of an install could not take it out of the roster: a bot without its files could reach more than before.
#[test]
fn a_bot_that_is_still_listed_keeps_its_files() {
    let (home, reg) = start();
    let bills = bot(&reg, &home, "Bills", Some("money"));
    crate::team::reach::remove_fresh_bot_dir(&home, &bills);
    let dir = home.join("team").join(&bills);
    for name in ["MEMORY.md", "SOUL.md", "group.json"] {
        assert!(dir.join(name).exists(), "{name}");
    }
}
