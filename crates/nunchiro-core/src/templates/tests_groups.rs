//! The group of a bot goes with its export and comes back with its import; the install card shows it and covers it.
use super::tests::scratch_dir;
use super::*;
use crate::api::{Reply, Request};
use crate::sessions::Sessions;
use crate::team::{Team, Teammate};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

const SHOP: &str = r#"{"v":1,"group":"money","own":"Shop"}"#;

struct Mac {
    home: PathBuf,
    sessions: Sessions,
}
fn mac(tag: &str) -> Mac {
    // The real path: the temporary folder of a Mac can lie behind a link, and a project is refused there.
    let home = fs::canonicalize(scratch_dir(tag)).unwrap();
    let sessions = Sessions::open(&home).unwrap();
    fs::create_dir_all(home.join("team")).unwrap();
    Mac { home, sessions }
}
impl Mac {
    fn stage(&mut self, src: &Path) -> String {
        let ask = Request::BotTemplateInstall {
            target: Some(src.to_string_lossy().into_owned()),
            place: None,
            item: None,
            parts: None,
            confirmed: false,
            import: true,
            review_all: false,
        };
        let Reply::BotTemplateInstall { item, .. } = self.sessions.handle(ask).unwrap() else {
            panic!("expected BotTemplateInstall reply");
        };
        item
    }
    fn yes(&mut self, item: &str) -> Result<String, String> {
        let ask = Request::BotTemplateInstall {
            target: None,
            place: None,
            item: Some(item.into()),
            parts: Some(vec!["bot".into()]),
            confirmed: true,
            import: false,
            review_all: true,
        };
        match self.sessions.handle(ask)? {
            Reply::BotTemplateInstall { bot_id, .. } => Ok(bot_id.expect("the new bot")),
            _ => panic!("expected BotTemplateInstall reply"),
        }
    }
    /// The Bot part of the waiting card, as the window reads it, and all parts.
    fn card(&self) -> (String, usize) {
        let disk: Value =
            serde_json::from_slice(&fs::read(self.home.join("queue.json")).unwrap()).unwrap();
        let parts = disk["owner"][0]["owner"]["parts"]
            .as_array()
            .unwrap()
            .clone();
        (parts[0]["detail"].as_str().unwrap().into(), parts.len())
    }
    fn groups(&self) -> Value {
        fs::read(self.home.join("team/groups.json"))
            .map_or(Value::Null, |b| serde_json::from_slice(&b).unwrap())
    }
    fn first(&self, bot: &str) -> Value {
        fs::read(self.home.join("team").join(bot).join("group.json"))
            .map_or(Value::Null, |b| serde_json::from_slice(&b).unwrap())
    }
}
fn source(tag: &str, group: Option<&str>) -> PathBuf {
    let src = scratch_dir(tag).join("bill-keeper");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("SOUL.md"), "You keep the bills in order.\n").unwrap();
    if let Some(text) = group {
        fs::write(src.join("group.json"), text).unwrap();
    }
    src
}

#[test]
fn the_exact_group_comes_back_with_an_import_and_the_own_one_as_a_name() {
    let mut a = mac("groups-export-home");
    let bot = {
        let item = a.stage(&source(
            "groups-first-src",
            Some(r#"{"v":1,"group":"money"}"#),
        ));
        a.yes(&item).unwrap()
    };
    let store =
        json!({"v":1,"rev":1,"names":{},"own":[{"id":"g-1","name":"Shop"}],"bots":{&bot:"g-1"}});
    fs::write(a.home.join("team/groups.json"), store.to_string()).unwrap();
    let out = scratch_dir("groups-export-out").join("bill-keeper");
    export::export_bot(&a.home, &bot, &out, false, None).unwrap();
    let file: Value = serde_json::from_slice(&fs::read(out.join("group.json")).unwrap()).unwrap();
    assert_eq!(file, json!({"v":1,"group":"money","own":"Shop"}));
    let toml = fs::read_to_string(out.join("bot.toml")).unwrap();
    assert!(
        toml.contains("group = \"daily\""),
        "an older core reads its own words: {toml}"
    );

    let mut b = mac("groups-import-home");
    // A group of that name is here: the import does not put the bot into it, and makes none.
    let here = json!({"v":1,"rev":4,"names":{},"own":[{"id":"g-9","name":"Shop"}],"bots":{}});
    fs::write(b.home.join("team/groups.json"), here.to_string()).unwrap();
    let item = b.stage(&out);
    let (bot_part, parts) = b.card();
    assert!(bot_part.contains("came from the group Shop"), "{bot_part}");
    assert_eq!(parts, 1, "the group is no part of its own");
    let bot = b.yes(&item).unwrap();
    assert_eq!(b.groups(), here, "an import changes no group");
    assert_eq!(
        b.first(&bot),
        json!({"v":1,"group":"money","own":"Shop"}),
        "it is in Money, and knows the name"
    );
}

#[test]
fn a_group_that_changed_after_the_card_needs_a_new_card() {
    let mut m = mac("groups-changed-home");
    let src = source("groups-changed-src", Some(SHOP));
    let item = m.stage(&src);
    // Another own group, and another built-in one.
    for file in [
        r#"{"v":1,"group":"money","own":"Travel"}"#,
        r#"{"v":1,"group":"life","own":"Shop"}"#,
    ] {
        fs::write(src.join("group.json"), file).unwrap();
        let err = m.yes(&item).unwrap_err();
        assert!(err.contains("changed after this card"), "{file}: {err}");
        assert!(Team::open(&m.home).list().unwrap().is_empty());
    }
    fs::write(src.join("group.json"), SHOP).unwrap();
    m.yes(&item).unwrap();
}

#[test]
fn a_failed_install_leaves_no_group_file() {
    let mut m = mac("groups-rollback-home");
    let item = m.stage(&source("groups-rollback-src", Some(SHOP)));
    // The answered card cannot be saved: the last step of the install fails.
    let queue = m.home.join("queue.json");
    let flag = |f: &str| {
        let done = std::process::Command::new("chflags")
            .arg(f)
            .arg(&queue)
            .status();
        assert!(done.unwrap().success());
    };
    flag("uchg");
    let failed = m.yes(&item);
    flag("nouchg");
    assert!(failed.is_err());
    let left: Vec<_> = fs::read_dir(m.home.join("team"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("group.json").exists())
        .collect();
    assert!(left.is_empty(), "the folder of the bot is gone: {left:?}");
}

/// The volume may take "group.json" for GROUP.JSON; the name in the folder decides, for the card and for the bot.
#[test]
fn a_group_file_with_another_spelling_is_left_out() {
    let src = source("groups-spelling-src", None);
    fs::write(src.join("GROUP.JSON"), SHOP).unwrap();
    assert_eq!(import::load_dir(&src).unwrap().dropped, ["GROUP.JSON"]);
    let mut m = mac("groups-spelling-home");
    let item = m.stage(&src);
    assert!(!m.card().0.contains("Shop"), "{}", m.card().0);
    let bot = m.yes(&item).unwrap();
    assert_eq!(m.first(&bot), json!({"v":1,"group":"work"}));
}

/// The volume decides the order of a folder, so the limit is the number of entries that stand before the group file.
#[test]
fn a_group_file_behind_the_scan_limit_is_read() {
    let src = source("groups-many-src", Some(SHOP));
    for n in 0..6 {
        fs::write(src.join(format!("other-{n}")), "").unwrap();
    }
    let before = fs::read_dir(&src)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .filter(|name| name != "SOUL.md")
        .position(|name| name == "group.json")
        .unwrap();
    let loaded = import::load_dir_within(&src, before).unwrap();
    assert_eq!(loaded.dropped.len(), before + 1, "{:?}", loaded.dropped);
    assert_eq!(loaded.dropped.last().unwrap(), "and more");
    let file = loaded.group.expect("the group file");
    assert_eq!(file.own.as_deref(), Some("Shop"));
}

#[test]
fn a_group_file_that_is_wrong_is_left_out() {
    let outside = scratch_dir("groups-wrong-outside").join("group.json");
    fs::write(&outside, SHOP).unwrap();
    for (i, text) in [
        "{ broken",
        r#"{"v":2,"group":"money"}"#,
        r#"{"v":1,"group":"money","more":1}"#,
        r#"{"v":1,"group":"garden"}"#,
        r#"[1,"money","Shop"]"#,
        r#"{"v":1,"group":"money","group":"life"}"#,
        r#"{"v":1,"group":"money","own":"Sh\nop"}"#,
        &format!("{}{SHOP}", " ".repeat(1100)),
        "a link",
        "a hard link",
        "a folder",
    ]
    .into_iter()
    .enumerate()
    {
        let src = source(&format!("groups-wrong-{i}"), None);
        let path = src.join("group.json");
        match text {
            "a link" => symlink(&outside, &path).unwrap(),
            "a hard link" => fs::hard_link(&outside, &path).unwrap(),
            "a folder" => fs::create_dir(&path).unwrap(),
            _ => fs::write(&path, text).unwrap(),
        }
        let loaded = import::load_dir(&src).unwrap();
        assert!(
            loaded.dropped.iter().any(|d| d.starts_with("group.json")),
            "{text}: {:?}",
            loaded.dropped
        );
        let mut m = mac(&format!("groups-wrong-home-{i}"));
        let item = m.stage(&src);
        let bot = m.yes(&item).unwrap();
        assert_eq!(
            (m.groups(), m.first(&bot)),
            (Value::Null, json!({"v":1,"group":"work"})),
            "{text}"
        );
    }
}

#[test]
fn an_import_beside_a_store_that_cannot_be_read_leaves_it() {
    let mut m = mac("groups-unread-home");
    let path = m.home.join("team/groups.json");
    fs::write(&path, r#"{"v":2}"#).unwrap();
    let item = m.stage(&source("groups-unread-src", Some(SHOP)));
    let bot = m.yes(&item).unwrap();
    assert_eq!(m.first(&bot)["group"], "money");
    assert_eq!(fs::read_to_string(path).unwrap(), r#"{"v":2}"#);
}

#[test]
fn a_built_in_template_saves_its_own_group_and_makes_none() {
    let mut m = mac("groups-template-home");
    let info = catalog::list_info()
        .into_iter()
        .find(|t| t.group == TemplateGroup::Life)
        .unwrap();
    let ask = Request::BotTemplateInstall {
        target: Some(info.key),
        place: None,
        item: None,
        parts: Some(vec!["bot".into()]),
        confirmed: true,
        import: false,
        review_all: false,
    };
    let Reply::BotTemplateInstall { bot_id, .. } = m.sessions.handle(ask).unwrap() else {
        panic!("expected BotTemplateInstall reply");
    };
    assert_eq!(m.first(&bot_id.unwrap()), json!({"v":1,"group":"life"}));
    assert_eq!(m.groups(), Value::Null);
}

#[test]
fn an_export_leaves_out_an_own_group_with_a_password_in_its_name() {
    let mut m = mac("groups-secret-home");
    let item = m.stage(&source("groups-secret-src", Some(SHOP)));
    let bot = m.yes(&item).unwrap();
    let own = json!([{"id": "g-1", "name": "DB_PASSWORD=garden"}]);
    let store = json!({"v": 1, "rev": 1, "names": {}, "own": own, "bots": {&bot: "g-1"}});
    fs::write(m.home.join("team/groups.json"), store.to_string()).unwrap();
    let out = scratch_dir("groups-secret-out").join("bill-keeper");
    export::export_bot(&m.home, &bot, &out, false, None).unwrap();
    let file: Value = serde_json::from_slice(&fs::read(out.join("group.json")).unwrap()).unwrap();
    assert_eq!(
        file,
        json!({"v": 1, "group": "money"}),
        "the built-in group stays"
    );
}

#[test]
fn an_import_cleans_the_spaces_in_the_name_of_a_group() {
    let mut m = mac("groups-spaces-home");
    let file = json!({"v": 1, "group": "money", "own": "My\u{200a}\u{a0} Shop "}).to_string();
    let item = m.stage(&source("groups-spaces-src", Some(&file)));
    let (bot_part, _) = m.card();
    assert!(
        bot_part.contains("came from the group My Shop"),
        "{bot_part}"
    );
    let bot = m.yes(&item).unwrap();
    assert_eq!(m.first(&bot)["own"], "My Shop");
}

/// As every other wrong file: it is left out and named, and the bot is in Work.
#[test]
fn an_import_leaves_out_a_group_file_with_a_password_in_its_name() {
    let src = source(
        "groups-secret-import",
        Some(r#"{"v":1,"group":"money","own":"DB_PASSWORD=garden"}"#),
    );
    let loaded = import::load_dir(&src).unwrap();
    assert!(loaded.group.is_none(), "{:?}", loaded.group);
    assert_eq!(loaded.dropped, ["group.json"]);
}

/// The folders of bots, also of one that is in no roster.
fn bot_folders(home: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(home.join("team")).unwrap();
    all.map(|e| e.unwrap().path())
        .filter(|p| p.join("MEMORY.md").exists() || p.join("group.json").exists())
        .collect()
}

/// A core that stops between the two files leaves no bot without its group: a second install would be refused.
#[test]
fn an_import_writes_the_first_group_before_the_bot_is_in_the_roster() {
    let mut m = mac("groups-order-home");
    let item = m.stage(&source("groups-order-src", Some(SHOP)));
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (home, there) = (m.home.clone(), seen.clone());
    crate::team::AT_ROSTER_WRITE.set(Some(Box::new(move || {
        let files = bot_folders(&home).into_iter().map(|p| p.join("group.json"));
        let read = files.filter_map(|p| fs::read(p).ok());
        let groups: Vec<Value> = read.map(|b| serde_json::from_slice(&b).unwrap()).collect();
        there.replace(Some(groups));
        Ok(())
    })));
    let bot = m.yes(&item).unwrap();
    let shop: Value = serde_json::from_str(SHOP).unwrap();
    assert_eq!(seen.take(), Some(vec![shop.clone()]));
    assert_eq!(m.first(&bot), shop);
}

const FAILED: &str = "the disk failed";

#[test]
fn an_import_whose_roster_is_not_saved_leaves_no_folder() {
    let mut m = mac("groups-no-roster-home");
    let item = m.stage(&source("groups-no-roster-src", Some(SHOP)));
    crate::team::AT_ROSTER_WRITE.set(Some(Box::new(|| Err(FAILED.into()))));
    assert_eq!(m.yes(&item).unwrap_err(), FAILED);
    assert_eq!(bot_folders(&m.home), Vec::<PathBuf>::new());
    m.yes(&item).unwrap();
}

/// Without its own group the bot is in Work in the window, whatever its project is.
#[test]
fn an_export_of_a_project_bot_without_a_first_group_says_work() {
    for (i, (name, file)) in [
        ("Shop", json!({"v": 1, "group": "work", "own": "Shop"})),
        ("DB_PASSWORD=garden", json!({"v": 1, "group": "work"})),
    ]
    .into_iter()
    .enumerate()
    {
        let m = mac(&format!("groups-project-home-{i}"));
        let mate = Teammate {
            id: String::new(),
            name: "Bill Keeper".into(),
            job: "Sorts the bills.".into(),
            kind: crate::api::AgentKind::Claude,
            model: None,
            effort: None,
            project: Some(fs::canonicalize(scratch_dir(&format!("groups-project-{i}"))).unwrap()),
            lead: false,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        };
        let bot = Team::open(&m.home).make(mate, None, None).unwrap().id;
        let own = json!([{"id": "g-1", "name": name}]);
        let store = json!({"v": 1, "rev": 1, "names": {}, "own": own, "bots": {&bot: "g-1"}});
        fs::write(m.home.join("team/groups.json"), store.to_string()).unwrap();
        let out = scratch_dir(&format!("groups-project-out-{i}")).join("bill-keeper");
        export::export_bot(&m.home, &bot, &out, false, None).unwrap();
        let written = fs::read(out.join("group.json")).map(|b| serde_json::from_slice(&b).unwrap());
        assert_eq!(written.unwrap_or(Value::Null), file, "{name}");
    }
}
