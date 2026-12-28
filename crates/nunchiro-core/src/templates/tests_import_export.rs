use super::tests::scratch_dir;
use super::*;
use crate::api::{AgentKind, Reply, Request};
use crate::caps::{Reach, WebReach};
use crate::grants::Caller;
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::Sessions;
use crate::team::{Level, Source, Team, Teammate};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

fn import_request(dir: &Path, place: Option<PathBuf>) -> Request {
    Request::BotTemplateInstall {
        target: Some(dir.to_string_lossy().into_owned()),
        place,
        item: None,
        parts: None,
        confirmed: false,
        import: true,
        review_all: false,
    }
}

fn confirm_request(item: String, review_all: bool) -> Request {
    Request::BotTemplateInstall {
        target: None,
        place: None,
        item: Some(item),
        parts: Some(vec!["bot".into()]),
        confirmed: true,
        import: false,
        review_all,
    }
}

fn setup_noisy_import_dir(src: &Path) -> PathBuf {
    fs::create_dir_all(src.join("hooks")).unwrap();
    fs::create_dir_all(src.join("scripts")).unwrap();
    fs::write(
        src.join("SOUL.md"),
        "You write crisp technical summaries.\n",
    )
    .unwrap();
    fs::write(src.join("TOOLS.md"), "tool rules\n").unwrap();
    fs::write(src.join("HEARTBEAT.md"), "every 5m\n").unwrap();
    fs::write(src.join(".mcp.json"), "{}\n").unwrap();
    fs::write(src.join("hooks/pre.sh"), "#!/bin/sh\necho nope\n").unwrap();
    fs::write(src.join("scripts/run.sh"), "#!/bin/sh\necho nope\n").unwrap();
    let unreadable = src.join("unreadable.sh");
    fs::write(&unreadable, "never read\n").unwrap();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
    unreadable
}

fn dir_is_case_insensitive(dir: &Path) -> bool {
    let probe = dir.join("case-probe.tmp");
    fs::write(&probe, b"x").unwrap();
    let same = dir.join("CASE-PROBE.TMP").exists();
    let _ = fs::remove_file(&probe);
    same
}

fn seed_bot_with_memory(home: &Path, name: &str) -> String {
    let team = Team::open(home);
    let mate = Teammate {
        id: String::new(),
        name: name.into(),
        job: "Summarizes daily notes clearly.".into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: None,
        lead: false,
        level: Some(Level::Standard),
        level_max: None,
        next_level: None,
        agent: None,
    };
    let mate = team.make(mate, None, None).unwrap();
    team.soul_save(&mate.id, "You write clear, brief daily notes.\n")
        .unwrap();
    let mem = team.bot_memory(&mate.id).unwrap();
    let now = crate::queue::now_ms();
    mem.add("Owner prefers bullet lists.", Source::You, None, now)
        .unwrap();
    mem.add("Use ISO dates in tables.", Source::You, Some("style"), now)
        .unwrap();
    mate.id
}

#[test]
fn import_lists_what_it_drops() {
    let home = scratch_dir("import-drops-home");
    let src_parent = scratch_dir("import-drops-src");
    let src = src_parent.join("OpenClaw Writer!");
    let unreadable = setup_noisy_import_dir(&src);

    let mut sessions = Sessions::open(&home).unwrap();
    let Reply::BotTemplateInstall {
        item,
        installed,
        bot_id,
        dropped,
        ..
    } = sessions.handle(import_request(&src, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(!installed);
    assert!(bot_id.is_none());
    assert!(Team::open(&home).list().unwrap().is_empty());

    for expected in [
        ".mcp.json",
        "HEARTBEAT.md",
        "TOOLS.md",
        "hooks/",
        "hooks/pre.sh",
        "scripts/",
        "scripts/run.sh",
        "unreadable.sh",
    ] {
        assert!(
            dropped.iter().any(|d| d == expected),
            "missing {expected}: {dropped:?}"
        );
    }
    assert!(!dropped.iter().any(|d| d == "SOUL.md"));

    let card = sessions.queue.owner_decision(&item).unwrap();
    let Some(OwnerAsk::Install {
        key,
        imported,
        dropped: card_dropped,
        reach,
        details,
        ..
    }) = card.owner
    else {
        panic!("expected OwnerAsk::Install card");
    };
    assert!(imported);
    assert_eq!(key, "openclaw-writer");
    assert_eq!(card_dropped, dropped);
    assert_eq!(reach, Reach::default());
    assert_eq!(details.seat, SeatHint::None);
    assert!(
        details
            .soul
            .contains("You write crisp technical summaries.")
    );
    assert!(
        details.routines.is_empty() && details.triggers.is_empty() && details.skills.is_empty()
    );

    let many = src_parent.join("many-files");
    fs::create_dir_all(&many).unwrap();
    fs::write(many.join("SOUL.md"), "Concise helper.\n").unwrap();
    for i in 0..70 {
        fs::write(many.join(format!("extra-{i:03}.txt")), "ignored").unwrap();
    }
    let Reply::BotTemplateInstall {
        dropped: capped, ..
    } = sessions.handle(import_request(&many, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert_eq!(capped.len(), 65);
    assert_eq!(capped.last().map(String::as_str), Some("and 6 more"));

    let _ = fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o600));
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&src_parent);
}

#[test]
fn import_needs_review_all() {
    let home = scratch_dir("import-review-home");
    let project = scratch_dir("import-review-proj");
    let src = project.join("calm-editor");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("SOUL.md"), "Edit prose with a light touch.\n").unwrap();
    fs::write(src.join("TOOLS.md"), "dropped tool list\n").unwrap();

    let mut sessions = Sessions::open(&home).unwrap();
    let Reply::BotTemplateInstall { item, .. } =
        sessions.handle(import_request(&src, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };

    let err = sessions
        .handle(confirm_request(item.clone(), false))
        .unwrap_err();
    assert!(err.contains("review"), "unexpected err: {err}");
    assert!(Team::open(&home).list().unwrap().is_empty());
    assert!(sessions.queue.owner_decision(&item).is_some());

    let err = sessions
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: item.clone(),
            answer: Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap_err();
    assert!(err.contains("review"), "unexpected err: {err}");
    assert!(Team::open(&home).list().unwrap().is_empty());

    let caller = Caller {
        id: "agent-1".into(),
        project: project.clone(),
    };
    let agent_stage = import_request(&src, None);
    assert!(sessions.check_agent(&caller, &agent_stage).is_ok());
    let Reply::BotTemplateInstall {
        item: agent_item,
        installed,
        ..
    } = crate::templates::dispatch::handle_agent(&mut sessions, &caller, &agent_stage).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(!installed);
    let agent_confirm = confirm_request(agent_item, true);
    assert!(sessions.check_agent(&caller, &agent_confirm).is_err());
    assert!(
        crate::templates::dispatch::handle_agent(&mut sessions, &caller, &agent_confirm).is_err()
    );

    let Reply::BotTemplateInstall {
        installed, bot_id, ..
    } = sessions.handle(confirm_request(item, true)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(installed);
    let bot_id = bot_id.expect("installed bot id");
    let team = Team::open(&home);
    let mate = team
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == bot_id)
        .unwrap();
    assert_eq!(mate.name, "Calm Editor");
    assert!(!mate.lead);
    assert_eq!(mate.level, Some(Level::Standard));
    assert!(team.soul_text(&bot_id).unwrap().contains("light touch"));
    let reach = crate::team::reach::load(&home, &bot_id).unwrap().unwrap();
    assert!(!reach.private && reach.web == WebReach::None && !reach.hands);

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&project);
}

#[test]
fn import_refuses_symlink_oversize_and_missing_soul() {
    let home = scratch_dir("import-refuse-home");
    let base = scratch_dir("import-refuse-src");
    let mut sessions = Sessions::open(&home).unwrap();

    let missing = base.join("missing");
    fs::create_dir_all(&missing).unwrap();
    fs::write(missing.join("TOOLS.md"), "only tools\n").unwrap();
    let err = sessions.handle(import_request(&missing, None)).unwrap_err();
    assert!(err.contains("SOUL.md"), "unexpected err: {err}");

    let sym_soul = base.join("sym-soul");
    fs::create_dir_all(&sym_soul).unwrap();
    let outside = base.join("outside.md");
    fs::write(&outside, "outside secret\n").unwrap();
    symlink(&outside, sym_soul.join("SOUL.md")).unwrap();
    let err = sessions
        .handle(import_request(&sym_soul, None))
        .unwrap_err();
    assert!(err.contains("symlink"), "unexpected err: {err}");

    let hard_soul = base.join("hard-soul");
    fs::create_dir_all(&hard_soul).unwrap();
    fs::hard_link(&outside, hard_soul.join("SOUL.md")).unwrap();
    let err = sessions
        .handle(import_request(&hard_soul, None))
        .unwrap_err();
    assert!(err.contains("hard link"), "unexpected err: {err}");

    let err = sessions.handle(import_request(&outside, None)).unwrap_err();
    assert!(err.contains("not a directory"), "unexpected err: {err}");

    let real_dir = base.join("real-dir");
    fs::create_dir_all(&real_dir).unwrap();
    fs::write(real_dir.join("SOUL.md"), "real\n").unwrap();
    let sym_dir = base.join("sym-dir");
    symlink(&real_dir, &sym_dir).unwrap();
    let err = sessions.handle(import_request(&sym_dir, None)).unwrap_err();
    assert!(err.contains("symlink"), "unexpected err: {err}");

    let big = base.join("big-soul");
    fs::create_dir_all(&big).unwrap();
    fs::write(big.join("SOUL.md"), "x".repeat(SOUL_MAX + 1)).unwrap();
    let err = sessions.handle(import_request(&big, None)).unwrap_err();
    assert!(err.contains("16 KiB"), "unexpected err: {err}");

    assert!(Team::open(&home).list().unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn import_skips_lowercase_soul_on_case_insensitive_volume() {
    let home = scratch_dir("import-case-home");
    let base = scratch_dir("import-case-src");
    if !dir_is_case_insensitive(&base) {
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&base);
        return;
    }
    let src = base.join("lower-soul");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("soul.md"), "Lowercase soul text.\n").unwrap();
    fs::write(src.join("TOOLS.md"), "ignored tools\n").unwrap();

    let mut sessions = Sessions::open(&home).unwrap();
    let Reply::BotTemplateInstall { item, dropped, .. } =
        sessions.handle(import_request(&src, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert_eq!(dropped, vec!["TOOLS.md"]);
    let card = sessions.queue.owner_decision(&item).unwrap();
    let Some(OwnerAsk::Install { details, .. }) = card.owner else {
        panic!("expected OwnerAsk::Install card");
    };
    assert!(details.soul.contains("Lowercase soul text."));

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn export_leaves_memory_out() {
    let home = scratch_dir("export-nomem-home");
    let out_base = scratch_dir("export-nomem-out");
    let out = out_base.join("note-scribe");
    let bot_id = seed_bot_with_memory(&home, "Note Scribe");
    let mut sessions = Sessions::open(&home).unwrap();

    let Reply::BotExport {
        bot_id: got_id,
        files,
        ..
    } = sessions
        .handle(Request::BotExport {
            bot: bot_id.clone(),
            out_dir: out.clone(),
            with_memory: false,
        })
        .unwrap()
    else {
        panic!("expected BotExport reply");
    };
    assert_eq!(got_id, bot_id);
    assert_eq!(files, vec!["SOUL.md", "bot.toml"]);
    assert!(out.join("bot.toml").is_file());
    assert!(out.join("SOUL.md").is_file());
    assert!(!out.join("MEMORY.md").exists());
    assert!(!out.join("memory").exists());

    let manifest: Manifest =
        toml::from_str(&fs::read_to_string(out.join("bot.toml")).unwrap()).unwrap();
    assert_eq!(manifest.bot.name, "Note Scribe");
    assert_eq!(manifest.bot.soul, "soul.md");
    assert_eq!(manifest.bot.seat, SeatHint::None);
    assert!(
        fs::read_to_string(out.join("SOUL.md"))
            .unwrap()
            .contains("brief daily notes")
    );

    // Round-trip: exported folder re-imports via bot import (SOUL.md only).
    let home2 = scratch_dir("export-roundtrip-home");
    let mut sessions2 = Sessions::open(&home2).unwrap();
    let Reply::BotTemplateInstall { item, dropped, .. } =
        sessions2.handle(import_request(&out, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert_eq!(dropped, vec!["bot.toml"]);
    let Reply::BotTemplateInstall {
        installed,
        bot_id: imported_id,
        ..
    } = sessions2.handle(confirm_request(item, true)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(installed);
    let imported_id = imported_id.unwrap();
    assert!(
        Team::open(&home2)
            .soul_text(&imported_id)
            .unwrap()
            .contains("brief daily notes")
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&home2);
    let _ = fs::remove_dir_all(&out_base);
}

/// What the owner decided about Mac apps stays on this Mac: a bot's folder says at most that it may use them.
#[test]
fn template_import_and_export_never_carry_hands_apps() {
    use crate::hands::authority;
    const APP: &str = "com.apple.Notes";
    let home = scratch_dir("export-hands-home");
    let out_base = scratch_dir("export-hands-out");
    let out = out_base.join("note-scribe");
    let bot_id = seed_bot_with_memory(&home, "Note Scribe");
    let reach = Reach {
        private: true,
        web: WebReach::None,
        hands: true,
    };
    crate::team::reach::save(&home, &bot_id, reach).unwrap();
    authority::tests::list(&home, APP, "APPLE", 1);
    authority::tests::set(&home, APP, nunchiro_vocab::HandsProfile::TrustedApp);
    authority::tests::give(&home, &bot_id, APP, true);

    let mut sessions = Sessions::open(&home).unwrap();
    sessions
        .handle(Request::BotExport {
            bot: bot_id,
            out_dir: out.clone(),
            with_memory: true,
        })
        .unwrap();
    let manifest = fs::read_to_string(out.join("bot.toml")).unwrap();
    assert!(manifest.contains("hands = true"), "{manifest}");
    let mut left = vec![out.clone()];
    while let Some(path) = left.pop() {
        if path.is_dir() {
            left.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        for word in [APP, "trusted_app", "authority"] {
            assert!(!text.contains(word), "{}: {word}", path.display());
        }
    }

    // The other way: a folder that brings a settings file and a list of apps gives its bot neither.
    fs::copy(
        home.join(authority::AUTHORITY_FILE),
        out.join(authority::AUTHORITY_FILE),
    )
    .unwrap();
    let home2 = scratch_dir("import-hands-home");
    authority::tests::list(&home2, APP, "APPLE", 1);
    let mut sessions2 = Sessions::open(&home2).unwrap();
    let Reply::BotTemplateInstall { item, dropped, .. } =
        sessions2.handle(import_request(&out, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(
        dropped.contains(&authority::AUTHORITY_FILE.to_string()),
        "{dropped:?}"
    );
    sessions2.handle(confirm_request(item, true)).unwrap();
    assert!(!home2.join(authority::AUTHORITY_FILE).exists());
    assert_eq!(authority::read(&home2).decisions, Default::default());
    let spoiled = manifest.replace(
        "hands = true",
        "hands = true\nhands_apps = [\"com.apple.Notes\"]",
    );
    assert!(toml::from_str::<Manifest>(&manifest).is_ok());
    assert!(toml::from_str::<Manifest>(&spoiled).is_err());

    for dir in [home, home2, out_base] {
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn export_with_memory_is_owner_only() {
    let home = scratch_dir("export-mem-home");
    let project = scratch_dir("export-mem-proj");
    let bot_id = seed_bot_with_memory(&home, "Memory Bot");
    let mut sessions = Sessions::open(&home).unwrap();

    let caller = Caller {
        id: "agent-1".into(),
        project: project.clone(),
    };
    let agent_mem_dir = project.join("agent-mem");
    let agent_mem_req = Request::BotExport {
        bot: bot_id.clone(),
        out_dir: agent_mem_dir.clone(),
        with_memory: true,
    };
    assert!(sessions.check_agent(&caller, &agent_mem_req).is_err());
    assert!(
        crate::templates::dispatch::handle_agent(&mut sessions, &caller, &agent_mem_req).is_err()
    );
    assert!(!agent_mem_dir.exists());

    // Agent may export without memory into its project.
    let agent_ok_dir = project.join("agent-ok");
    let agent_ok_req = Request::BotExport {
        bot: bot_id.clone(),
        out_dir: agent_ok_dir.clone(),
        with_memory: false,
    };
    assert!(sessions.check_agent(&caller, &agent_ok_req).is_ok());
    crate::templates::dispatch::handle_agent(&mut sessions, &caller, &agent_ok_req).unwrap();
    assert!(agent_ok_dir.join("SOUL.md").is_file());
    assert!(!agent_ok_dir.join("MEMORY.md").exists());

    // Owner export with_memory succeeds and writes MEMORY.md + topic files.
    let owner_mem_dir = project.join("owner-mem");
    let Reply::BotExport { files, .. } = sessions
        .handle(Request::BotExport {
            bot: bot_id,
            out_dir: owner_mem_dir.clone(),
            with_memory: true,
        })
        .unwrap()
    else {
        panic!("expected BotExport reply");
    };
    assert!(files.iter().any(|f| f == "MEMORY.md"));
    assert!(files.iter().any(|f| f == "memory/style.md"));
    assert!(
        fs::read_to_string(owner_mem_dir.join("MEMORY.md"))
            .unwrap()
            .contains("bullet lists")
    );
    assert!(
        fs::read_to_string(owner_mem_dir.join("memory/style.md"))
            .unwrap()
            .contains("ISO dates")
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&project);
}

#[test]
fn export_refuses_non_empty_dir() {
    let home = scratch_dir("export-nonempty-home");
    let base = scratch_dir("export-nonempty-out");
    let bot_id = seed_bot_with_memory(&home, "Clean Bot");
    let mut sessions = Sessions::open(&home).unwrap();

    let non_empty = base.join("has-file");
    fs::create_dir_all(&non_empty).unwrap();
    fs::write(non_empty.join("existing.txt"), "keep me\n").unwrap();
    let err = sessions
        .handle(Request::BotExport {
            bot: bot_id.clone(),
            out_dir: non_empty.clone(),
            with_memory: false,
        })
        .unwrap_err();
    assert!(err.contains("empty"), "unexpected err: {err}");
    assert_eq!(
        fs::read_to_string(non_empty.join("existing.txt")).unwrap(),
        "keep me\n"
    );
    assert!(!non_empty.join("SOUL.md").exists());

    // Symlinked output directory is refused and target stays untouched.
    let real_empty = base.join("real-empty");
    fs::create_dir_all(&real_empty).unwrap();
    let sym_out = base.join("sym-out");
    symlink(&real_empty, &sym_out).unwrap();
    let err = sessions
        .handle(Request::BotExport {
            bot: bot_id.clone(),
            out_dir: sym_out,
            with_memory: false,
        })
        .unwrap_err();
    assert!(err.contains("symlink"), "unexpected err: {err}");
    assert!(fs::read_dir(&real_empty).unwrap().next().is_none());

    // Existing empty directory succeeds.
    sessions
        .handle(Request::BotExport {
            bot: bot_id,
            out_dir: real_empty.clone(),
            with_memory: false,
        })
        .unwrap();
    assert!(real_empty.join("bot.toml").is_file());
    assert!(real_empty.join("SOUL.md").is_file());

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn an_old_group_word_still_loads_and_gets_a_subject() {
    for (old, subject) in [
        ("coding", "code"),
        ("research", "research"),
        ("daily", "work"),
        ("meta", "work"),
        ("specialist", "work"),
    ] {
        let dir = scratch_dir(&format!("old-group-{old}"));
        let manifest = format!(
            "[bot]\nkey = \"own-helper\"\ngroup = \"{old}\"\nname = \"Own Helper\"\njob = \"Helps.\"\n"
        );
        fs::write(dir.join("bot.toml"), manifest).unwrap();
        fs::write(dir.join("soul.md"), "You help.\n").unwrap();
        let bundle = Bundle::from_dir(&dir).unwrap();
        let checked = check_bundle(&bundle, crate::caps::ReachCeiling::home(), false)
            .unwrap_or_else(|e| panic!("{old}: {e}"));
        let group = serde_json::to_value(checked.manifest.bot.group).unwrap();
        assert_eq!(group, subject, "{old}");
        // An install card that waits in queue.json since before the update holds the same word.
        let card: TemplateGroup = serde_json::from_value(old.into()).unwrap();
        assert_eq!(card, checked.manifest.bot.group, "{old}");
    }
}

#[test]
fn a_waiting_card_stays_readable_for_an_older_core() {
    // The words an older core knows. One it does not know makes it refuse queue.json, and then it does not start.
    const OLD: [&str; 5] = ["meta", "coding", "daily", "research", "specialist"];
    for key in catalog::keys() {
        let home = scratch_dir(&format!("old-core-card-{key}"));
        let mut sessions = Sessions::open(&home).unwrap();
        apply::stage_card(&mut sessions, Some(key.to_string()), None, None, None).unwrap();
        let disk: serde_json::Value =
            serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
        let card = &disk["owner"][0]["owner"];
        assert_eq!(card["type"], "install", "{key}");
        let word = card["group"].as_str().unwrap();
        assert!(OLD.contains(&word), "{key}: an older core refuses {word:?}");
        let checked = check_bundle(
            &catalog::get(key).unwrap(),
            crate::caps::ReachCeiling::home(),
            true,
        )
        .unwrap();
        let subject = serde_json::to_value(checked.manifest.bot.group).unwrap();
        assert_eq!(card["subject"], subject, "{key}");
        let queue = crate::queue::Queue::open(&home).unwrap();
        assert_eq!(queue.owner_items().len(), 1, "{key}");
    }
}

/// An import as an older core builds it: the same made-up bot.toml with `daily`, and the hash of its card.
fn older_import_hash(src: &Path) -> String {
    let mut bundle = import::load_dir(src).unwrap().bundle;
    let toml = String::from_utf8(bundle.files["bot.toml"].clone()).unwrap();
    assert!(
        !toml.contains("starts_in_project"),
        "an older core never wrote this field"
    );
    let older = toml.replace("group = \"work\"", "group = \"daily\"");
    assert!(older.contains("group = \"daily\""), "{older}");
    bundle.files.insert("bot.toml".into(), older.into_bytes());
    check_bundle(&bundle, crate::caps::ReachCeiling::home(), false)
        .unwrap()
        .hash
}

fn stage_plain_import(tag: &str) -> (PathBuf, PathBuf, Sessions, String) {
    let home = scratch_dir(&format!("{tag}-home"));
    let src = scratch_dir(&format!("{tag}-src")).join("calm-editor");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("SOUL.md"), "Edit prose with a light touch.\n").unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    let Reply::BotTemplateInstall { item, .. } =
        sessions.handle(import_request(&src, None)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    (home, src, sessions, item)
}

#[test]
fn an_import_that_waits_since_before_the_update_is_still_approved() {
    let (home, src, sessions, item) = stage_plain_import("import-update");
    drop(sessions);
    // The card as an older core stored it.
    let path = home.join("queue.json");
    let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let card = disk["owner"][0]["owner"].as_object_mut().unwrap();
    card.insert("group".into(), "daily".into());
    card.insert("hash".into(), older_import_hash(&src).into());
    card.remove("subject");
    fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();

    let mut sessions = Sessions::open(&home).unwrap();
    // The check stays: a changed SOUL.md is refused, the text the owner read is installed.
    fs::write(src.join("SOUL.md"), "Another text.\n").unwrap();
    let err = sessions
        .handle(confirm_request(item.clone(), true))
        .unwrap_err();
    assert!(err.contains("changed after this card"), "{err}");
    fs::write(src.join("SOUL.md"), "Edit prose with a light touch.\n").unwrap();
    let Reply::BotTemplateInstall { installed, .. } =
        sessions.handle(confirm_request(item, true)).unwrap()
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(installed);
}

#[test]
fn a_new_import_card_has_the_hash_an_older_core_finds() {
    let (home, src, _sessions, _item) = stage_plain_import("import-back");
    let disk: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    assert_eq!(disk["owner"][0]["owner"]["hash"], older_import_hash(&src));
}

#[test]
fn an_export_writes_a_group_word_that_an_older_core_reads() {
    let home = scratch_dir("export-old-word-home");
    // A project must be a real folder, and the temporary folder can be a symbolic link.
    let project = fs::canonicalize(scratch_dir("export-old-word-proj")).unwrap();
    let out = scratch_dir("export-old-word-out");
    let id = seed_bot_with_memory(&home, "Note Scribe");
    let team = Team::open(&home);
    let mut mate = team.list().unwrap().remove(0);
    mate.name = "Code Scribe".into();
    mate.id = String::new();
    mate.project = Some(project);
    let in_project = team.make(mate, None, None).unwrap().id;
    team.soul_save(&in_project, "You write code notes.\n")
        .unwrap();
    for (bot, word) in [(id, "daily"), (in_project, "coding")] {
        let dir = out.join(word);
        export::export_bot(&home, &bot, &dir, false, None).unwrap();
        let text = fs::read_to_string(dir.join("bot.toml")).unwrap();
        assert!(text.contains(&format!("group = \"{word}\"")), "{text}");
        assert!(!text.contains("starts_in_project"), "{text}");
    }
}
