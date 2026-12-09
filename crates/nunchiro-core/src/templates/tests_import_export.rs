use super::tests::scratch_dir;
use super::*;
use crate::api::{Reply, Request};
use crate::caps::{Reach, WebReach};
use crate::grants::Caller;
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::Sessions;
use crate::team::{Level, Team};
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
        .handle(Request::Answer {
            item: item.clone(),
            answer: Answer::AllowOnce,
            confirmed: true,
        })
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
