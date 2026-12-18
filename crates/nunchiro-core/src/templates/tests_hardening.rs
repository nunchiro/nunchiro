//! Hardening unit tests covering bounded I/O, reach enforcement, card isolation, prechecks,
//! bot-scoped skills, mid-apply rollback, and off-lock dispatch.
use super::super::apply::{apply_card, exercise_mid_apply_rollback, parse_github_slug, stage_card};
use super::super::dispatch::dispatch_off_lock;
use super::super::tests::{minimal_bundle, minimal_manifest, scratch_dir, write_bundle_dir};
use super::super::*;
use crate::api::{AgentKind, Reply, Request};
use crate::caps::{Reach, ReachCeiling};
use crate::grants::Caller;
use crate::queue::OwnerAsk;
use crate::schedule::{Run, triggers};
use crate::sessions::Sessions;
use crate::team::{Team, bot_skills, reach as bot_reach};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::sync::Mutex;

#[test]
fn sparse_huge_file_is_rejected_without_oom() {
    let dir = scratch_dir("sparse-oom");
    write_bundle_dir(&dir, &minimal_manifest(""), "# Soul\n");
    let huge = dir.join("soul.md");
    let f = File::create(&huge).unwrap();
    f.set_len(64 * 1024 * 1024 * 1024).unwrap();
    drop(f);
    let err = Bundle::from_dir(&dir).unwrap_err();
    assert!(err.contains("maximum bundle size"), "unexpected err: {err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fifo_in_template_dir_is_rejected_without_hanging() {
    let dir = scratch_dir("fifo-reject");
    write_bundle_dir(&dir, &minimal_manifest(""), "# Soul\n");
    let fifo = dir.join("soul.md");
    fs::remove_file(&fifo).unwrap();
    let cfifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    let rc = unsafe { libc::mkfifo(cfifo.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed");
    let err = Bundle::from_dir(&dir).unwrap_err();
    assert!(err.contains("non-regular file"), "unexpected err: {err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dir_with_excessive_entries_is_rejected_before_sorting() {
    let dir = scratch_dir("many-entries");
    write_bundle_dir(&dir, &minimal_manifest(""), "# Soul\n");
    for i in 0..60 {
        fs::write(dir.join(format!("extra-{i}.txt")), "x").unwrap();
    }
    let err = Bundle::from_dir(&dir).unwrap_err();
    assert!(err.contains("too many files"), "unexpected err: {err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn load_target_has_no_existence_or_symlink_oracle_for_sessions() {
    let home = scratch_dir("oracle-home");
    let proj = scratch_dir("oracle-proj");
    let outside = scratch_dir("oracle-outside");
    let sym = proj.join("escape-link");
    symlink(&outside, &sym).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    let caller = Caller {
        id: "sess-oracle".into(),
        project: proj.clone(),
    };
    let probes = [
        outside.to_string_lossy().into_owned(),
        outside
            .join("does-not-exist")
            .to_string_lossy()
            .into_owned(),
        home.to_string_lossy().into_owned(),
        "../no-such-sibling".to_string(),
        "escape-link".to_string(),
        "missing-inside".to_string(),
    ];
    let errors: Vec<String> = probes
        .iter()
        .map(|p| stage_card(&mut sessions, Some(p.clone()), None, None, Some(&caller)).unwrap_err())
        .collect();
    for err in &errors {
        assert_eq!(err, "template folder must be inside the session project");
    }
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn reach_sidecar_is_persisted_enforced_when_life_reach_off_and_fails_closed() {
    let home = scratch_dir("reach-sidecar");
    let proj = scratch_dir("reach-proj");
    let mut sessions = Sessions::open(&home).unwrap();
    // Reach is on by default; this test needs the owner's explicit roll-back to "off".
    sessions
        .handle(Request::QuitSettings {
            patch: crate::api::LifetimePatch {
                features: Some([(crate::caps::REACH_KEY.to_string(), "off".into())].into()),
                ..Default::default()
            },
        })
        .unwrap();
    assert!(!sessions.reach_enabled());

    let staged = stage_card(
        &mut sessions,
        Some("release-notes".into()),
        Some(proj.clone()),
        None,
        None,
    )
    .unwrap();
    let applied = apply_card(&mut sessions, &staged.item_id, Some(&["bot".into()])).unwrap();
    let bot_id = applied.bot_id.unwrap();
    let loaded = bot_reach::load(&home, &bot_id).unwrap().unwrap();
    assert_eq!(loaded, Reach::default());

    fs::write(bot_reach::path(&home, &bot_id).unwrap(), b"{not json").unwrap();
    assert!(bot_reach::load(&home, &bot_id).is_err());

    bot_reach::save(&home, &bot_id, loaded).unwrap();
    fs::write(
        home.join(format!("team/{bot_id}/MEMORY.md")),
        "owner note\n",
    )
    .unwrap();
    let team = Team::open(&home);
    team.remove(&bot_id).unwrap();
    assert!(!bot_reach::path(&home, &bot_id).unwrap().exists());
    assert!(!home.join(format!("team/{bot_id}/SOUL.md")).exists());
    assert!(home.join(format!("team/{bot_id}/MEMORY.md")).exists());

    let meta = crate::sessions::tests_seed_meta(
        "s-bot",
        AgentKind::Claude,
        &proj,
        false,
        true,
        Some(Reach::default()),
    );
    sessions.insert_test_entry(meta);
    let err = sessions.check_browser_reach("s-bot").unwrap_err();
    assert!(err.contains("browser") || err.contains("web"), "err: {err}");

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn session_labelled_owner_cannot_hijack_owner_card_or_spoof_origin() {
    let home = scratch_dir("hijack-home");
    let proj = scratch_dir("hijack-proj");
    let mut sessions = Sessions::open(&home).unwrap();

    let owner_card = stage_card(
        &mut sessions,
        Some("release-notes".into()),
        Some(proj.clone()),
        None,
        None,
    )
    .unwrap();

    let mut meta = crate::sessions::tests_seed_meta(
        "sess-spoof",
        AgentKind::Claude,
        &proj,
        false,
        false,
        None,
    );
    meta.label = "owner".into();
    sessions.insert_test_entry(meta);
    let spoof_dir = proj.join("spoof-release");
    write_bundle_dir(
        &spoof_dir,
        &minimal_manifest("").replace("sample-bot", "release-notes"),
        "# Spoofed\n",
    );
    let caller = Caller {
        id: "sess-spoof".into(),
        project: proj.clone(),
    };
    let spoof_card = stage_card(
        &mut sessions,
        Some("spoof-release".into()),
        None,
        None,
        Some(&caller),
    )
    .unwrap();
    assert_ne!(owner_card.item_id, spoof_card.item_id);

    let orig = sessions.queue.owner_decision(&owner_card.item_id).unwrap();
    let Some(OwnerAsk::Install {
        staged_by_owner: true,
        source_dir: None,
        ..
    }) = orig.owner
    else {
        panic!("owner catalog card was hijacked or mutated");
    };

    let spoof = sessions.queue.owner_decision(&spoof_card.item_id).unwrap();
    let Some(OwnerAsk::Install {
        staged_by_owner: false,
        staged_by_label,
        source_dir: Some(_),
        ..
    }) = spoof.owner
    else {
        panic!("session card must record non-owner origin and folder path");
    };
    assert_eq!(staged_by_label.as_deref(), Some("owner"));
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn unattended_scheduled_session_and_queue_flood_are_refused() {
    let home = scratch_dir("flood-home");
    let proj = scratch_dir("flood-proj");
    let mut sessions = Sessions::open(&home).unwrap();

    let mut sched_meta = crate::sessions::tests_seed_meta(
        "sess-sched",
        AgentKind::Claude,
        &proj,
        false,
        false,
        None,
    );
    sched_meta.schedule = Some("trigger-pr".into());
    sessions.insert_test_entry(sched_meta);
    let sched_caller = Caller {
        id: "sess-sched".into(),
        project: proj.clone(),
    };
    let err = stage_card(
        &mut sessions,
        Some("release-notes".into()),
        None,
        None,
        Some(&sched_caller),
    )
    .unwrap_err();
    assert!(err.contains("scheduled and trigger"), "err: {err}");

    let caller = Caller {
        id: "sess-flood".into(),
        project: proj.clone(),
    };
    for i in 0..4 {
        let dir = proj.join(format!("tpl-{i}"));
        let manifest = minimal_manifest("")
            .replace("sample-bot", &format!("tpl-{i}"))
            .replace("Sample Bot", &format!("Bot {i}"));
        write_bundle_dir(&dir, &manifest, "# Soul\n");
        let res = stage_card(
            &mut sessions,
            Some(format!("tpl-{i}")),
            None,
            None,
            Some(&caller),
        );
        if i < 3 {
            assert!(res.is_ok(), "card {i} should succeed: {:?}", res.err());
        } else {
            let err = res.unwrap_err();
            assert!(err.contains("too many pending"), "err: {err}");
        }
    }
    assert!(
        stage_card(
            &mut sessions,
            Some("release-notes".into()),
            Some(proj.clone()),
            None,
            None,
        )
        .is_ok()
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn non_catalog_precheck_and_non_home_chief_seat_are_refused() {
    let with_precheck = minimal_manifest(
        r#"
[[routine]]
label = "Check"
when = "daily 08:00"
precheck = "test -f README.md"
task = "Summarize."
"#,
    );
    let bundle = minimal_bundle(with_precheck, "# Soul\n".into(), BTreeMap::new());
    let err = check(&bundle, ReachCeiling::home()).unwrap_err();
    assert!(err.contains("precheck"), "unexpected err: {err}");

    let ok = check_bundle(&bundle, ReachCeiling::home(), true).unwrap();
    let part = ok.parts.iter().find(|p| p.id == "routine:0").unwrap();
    assert_eq!(part.precheck.as_deref(), Some("test -f README.md"));
    assert_eq!(
        ok.details.routines[0].precheck.as_deref(),
        Some("test -f README.md")
    );

    let chief = minimal_manifest("seat = \"chief\"");
    let chief_bundle = minimal_bundle(chief, "# Chief\n".into(), BTreeMap::new());
    let err = check(&chief_bundle, ReachCeiling::default()).unwrap_err();
    assert!(err.contains("chief"), "unexpected err: {err}");
    assert!(check(&chief_bundle, ReachCeiling::home()).is_ok());

    let newline_job =
        minimal_manifest("").replace("Summarize daily notes clearly.", "Line one\\nLine two");
    let err = check(
        &minimal_bundle(newline_job, "# Soul\n".into(), BTreeMap::new()),
        ReachCeiling::home(),
    )
    .unwrap_err();
    assert!(
        err.contains("control characters") || err.contains("single line"),
        "unexpected err: {err}"
    );
}

#[test]
fn bot_skills_are_scoped_quoted_in_brief_and_never_touch_global_skills() {
    let home = scratch_dir("bot-skills");
    let global_skill = home.join("skills/brief-style/SKILL.md");
    fs::create_dir_all(global_skill.parent().unwrap()).unwrap();
    fs::write(&global_skill, "USER GLOBAL SKILL\n").unwrap();

    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(
        &mut sessions,
        Some("morning-chief".into()),
        None,
        None,
        None,
    )
    .unwrap();
    let applied = apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&["bot".into(), "skill:brief-style".into()]),
    )
    .unwrap();
    let bot_id = applied.bot_id.unwrap();

    assert_eq!(
        fs::read_to_string(&global_skill).unwrap(),
        "USER GLOBAL SKILL\n"
    );
    let loaded = bot_skills::load_bot_skills(&home.join("team"), &bot_id);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].0, "brief-style");
    let (_, _, brief, _) = Team::open(&home)
        .brief_seat(&bot_id, None, crate::home_lock::Mode::Ask)
        .unwrap();
    assert!(
        brief.contains("Your skills:"),
        "brief missing skills: {brief}"
    );
    assert!(brief.contains("brief-style"), "brief missing skill name");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn mid_apply_rollback_removes_bot_soul_reach_schedule_trigger_and_skill() {
    let home = scratch_dir("mid-rollback");
    let mut sessions = Sessions::open(&home).unwrap();
    let place = Team::open(&home).home();
    fs::create_dir_all(&place).unwrap();
    let canon_place = fs::canonicalize(&place).unwrap();
    let bundle = catalog::get("morning-chief").unwrap();
    let checked = check_bundle(&bundle, ReachCeiling::home(), true).unwrap();
    let chosen: BTreeSet<String> = ["bot", "routine:0", "skill:brief-style"]
        .into_iter()
        .map(String::from)
        .collect();
    let mut known = BTreeSet::new();
    known.insert(canon_place.to_string_lossy().into_owned());
    let trig = triggers::New {
        name: "rb-trig".into(),
        on: triggers::Source::Cli,
        run: Run {
            kind: AgentKind::Claude,
            project: canon_place.clone(),
            label: "rb-trig".into(),
            model: None,
            effort: None,
            task: Some("Run".into()),
            teammate: None,
            level: None,
        },
        mode: triggers::Mode::Ask,
        secret: None,
        github: None,
        provider: None,
    };
    let err = exercise_mid_apply_rollback(
        &mut sessions,
        &canon_place,
        &checked,
        &chosen,
        &known,
        vec![trig],
    )
    .unwrap_err();
    assert!(
        err.contains("simulated late failure"),
        "expected rollback after all writes succeeded, got: {err}"
    );
    assert!(Team::open(&home).list().unwrap().is_empty());
    assert!(sessions.schedules.shown().unwrap().is_empty());
    assert!(triggers::load(&home).unwrap().is_empty());
    let team_entries: Vec<_> = fs::read_dir(home.join("team"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != "home")
        .collect();
    assert!(
        team_entries.is_empty(),
        "rollback left bot directories behind: {team_entries:?}"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn parse_github_slug_validates_repo_and_dispatch_off_lock_runs() {
    assert_eq!(
        parse_github_slug("https://github.com/acme/demo.git").as_deref(),
        Some("acme/demo")
    );
    assert_eq!(
        parse_github_slug("git@github.com:acme/demo.git").as_deref(),
        Some("acme/demo")
    );
    assert!(parse_github_slug("https://github.com/acme/demo?foo=bar").is_none());
    assert!(parse_github_slug("https://github.com/acme/bad repo").is_none());

    let home = scratch_dir("off-lock");
    let registry = Mutex::new(Sessions::open(&home).unwrap());
    let list = dispatch_off_lock(&registry, None, Request::BotTemplates).unwrap();
    let Reply::BotTemplates { templates } = list else {
        panic!("expected BotTemplates reply");
    };
    assert_eq!(templates.len(), 28);
    let staged = dispatch_off_lock(
        &registry,
        None,
        Request::BotTemplateInstall {
            target: Some("researcher".into()),
            place: None,
            item: None,
            parts: None,
            confirmed: false,
            import: false,
            review_all: false,
        },
    )
    .unwrap();
    let Reply::BotTemplateInstall {
        item, installed, ..
    } = staged
    else {
        panic!("expected BotTemplateInstall reply");
    };
    assert!(!installed);
    let applied = dispatch_off_lock(
        &registry,
        None,
        Request::BotTemplateInstall {
            target: None,
            place: None,
            item: Some(item),
            parts: Some(vec!["bot".into()]),
            confirmed: true,
            import: false,
            review_all: false,
        },
    )
    .unwrap();
    assert!(matches!(
        applied,
        Reply::BotTemplateInstall {
            installed: true,
            bot_id: Some(_),
            ..
        }
    ));
    let _ = fs::remove_dir_all(&home);
}
