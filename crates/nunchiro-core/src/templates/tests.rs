use super::apply::{apply_card, stage_card};
use super::*;
use crate::api::{Reply, Request};
use crate::caps::{ReachCeiling, WebReach};
use crate::grants::Caller;
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::Sessions;
use crate::team::Team;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

pub(super) fn scratch_dir(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-tpl-test-{}-{}-{n}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn minimal_manifest(extra: &str) -> String {
    format!(
        r#"[bot]
key = "sample-bot"
group = "daily"
name = "Sample Bot"
job = "Summarize daily notes clearly."
description = "Keeps daily notes crisp and readable."
{extra}
"#
    )
}

pub(super) fn minimal_bundle(
    manifest: String,
    soul: String,
    skills: BTreeMap<String, String>,
) -> Bundle {
    let mut files = BTreeMap::new();
    files.insert("bot.toml".into(), manifest.into_bytes());
    files.insert("soul.md".into(), soul.into_bytes());
    for (name, body) in skills {
        files.insert(format!("skills/{name}/SKILL.md"), body.into_bytes());
    }
    Bundle { files }
}

pub(super) fn write_bundle_dir(dir: &Path, manifest: &str, soul: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("bot.toml"), manifest).unwrap();
    fs::write(dir.join("soul.md"), soul).unwrap();
}

#[test]
fn all_shipped_templates_pass_check() {
    let keys = catalog::keys();
    assert_eq!(keys.len(), 23);
    let list = catalog::list_info();
    assert_eq!(list.len(), 23);
    for key in keys {
        let bundle = catalog::get(key).unwrap_or_else(|| panic!("missing catalog key {key}"));
        let checked = check_bundle(&bundle, ReachCeiling::home(), true)
            .unwrap_or_else(|e| panic!("shipped template {key} failed check: {e}"));
        assert_eq!(checked.manifest.bot.key, *key);
        assert_eq!(checked.hash.len(), 64);
        assert!(!checked.details.soul.is_empty());
        assert!(checked.parts.iter().any(|p| p.id == "bot" && p.checked));
        for part in &checked.parts {
            if matches!(
                part.kind,
                InstallPartKind::Routine | InstallPartKind::Trigger
            ) {
                assert!(
                    !part.checked,
                    "{key} part {} must default unchecked",
                    part.id
                );
            }
        }
        if *key == *"security-redteam" {
            let routine = checked
                .parts
                .iter()
                .find(|p| p.id == "routine:0")
                .expect("security-redteam routine:0");
            let cmd = routine
                .precheck
                .as_deref()
                .expect("security-redteam routine must surface verbatim precheck");
            assert_eq!(cmd, cmd.trim());
            assert!(cmd.contains("git log"));
            assert!(crate::schedule::check_precheck(cmd).is_ok());
        }
    }
}

#[test]
fn deterministic_bundle_hash_matches_across_loads() {
    let a = catalog::get("daily-chief").unwrap();
    let b = catalog::get("daily-chief").unwrap();
    assert_eq!(hash_bundle(&a), hash_bundle(&b));
    let dir = scratch_dir("hash-dir");
    for (rel, body) in &a.files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, body).unwrap();
    }
    let from_dir = Bundle::from_dir(&dir).unwrap();
    assert_eq!(hash_bundle(&a), hash_bundle(&from_dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn template_cannot_exceed_place_reach() {
    let private_named = minimal_manifest(
        r#"
[bot.reach]
private = true
web = "named"
hands = false
"#,
    );
    let bundle = minimal_bundle(
        private_named,
        "# Sample\nBe concise.\n".into(),
        BTreeMap::new(),
    );
    let err = check(&bundle, ReachCeiling::default()).unwrap_err();
    assert!(err.contains("reach refused"), "unexpected err: {err}");

    let allowed_home = check(&bundle, ReachCeiling::home()).unwrap();
    assert!(allowed_home.reach.private);
    assert!(matches!(allowed_home.reach.web, WebReach::Named(_)));
    assert!(!allowed_home.reach.hands);

    let with_hands = minimal_manifest(
        r#"
[bot.reach]
private = false
web = "none"
hands = true
"#,
    );
    let err = check(
        &minimal_bundle(with_hands, "# Sample\n".into(), BTreeMap::new()),
        ReachCeiling::home(),
    )
    .unwrap_err();
    assert!(err.contains("reach refused"), "unexpected err: {err}");

    let trifecta = minimal_manifest(
        r#"
[bot.reach]
private = true
web = "sealed"
hands = false
"#,
    );
    let err = check(
        &minimal_bundle(trifecta, "# Sample\n".into(), BTreeMap::new()),
        ReachCeiling::home(),
    )
    .unwrap_err();
    assert!(err.contains("reach refused"), "unexpected err: {err}");
}

#[test]
fn template_with_hook_or_mcp_is_refused() {
    let with_hooks = minimal_manifest(
        r#"
[hooks]
pre_tool_use = "echo nope"
"#,
    );
    let err = check(
        &minimal_bundle(with_hooks, "# Soul\n".into(), BTreeMap::new()),
        ReachCeiling::home(),
    )
    .unwrap_err();
    assert!(
        err.contains("cannot declare hooks"),
        "unexpected err: {err}"
    );

    let with_mcp = minimal_manifest(
        r#"
[mcp]
server = "npx evil"
"#,
    );
    let err = check(
        &minimal_bundle(with_mcp, "# Soul\n".into(), BTreeMap::new()),
        ReachCeiling::home(),
    )
    .unwrap_err();
    assert!(err.contains("cannot declare mcp"), "unexpected err: {err}");

    let dir = scratch_dir("mcp-file");
    write_bundle_dir(&dir, &minimal_manifest(""), "# Soul\n");
    fs::write(dir.join("mcp.json"), "{}").unwrap();
    let err = Bundle::from_dir(&dir).unwrap_err();
    assert!(err.contains("MCP"), "unexpected err: {err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn executable_or_script_in_template_dir_is_refused() {
    let dir = scratch_dir("script-file");
    write_bundle_dir(&dir, &minimal_manifest(""), "# Soul\n");
    fs::write(dir.join("install.sh"), "#!/bin/sh\necho hi\n").unwrap();
    assert!(Bundle::from_dir(&dir).is_err());
    let _ = fs::remove_dir_all(&dir);

    let dir2 = scratch_dir("exec-soul");
    write_bundle_dir(&dir2, &minimal_manifest(""), "# Soul\n");
    fs::set_permissions(dir2.join("soul.md"), fs::Permissions::from_mode(0o755)).unwrap();
    let err = Bundle::from_dir(&dir2).unwrap_err();
    assert!(err.contains("executable"), "unexpected err: {err}");
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn symlink_in_template_dir_is_refused() {
    let dir = scratch_dir("symlink");
    let target = scratch_dir("symlink-outside");
    fs::write(target.join("secret.md"), "secret").unwrap();
    fs::write(dir.join("bot.toml"), minimal_manifest("")).unwrap();
    symlink(target.join("secret.md"), dir.join("soul.md")).unwrap();
    let err = Bundle::from_dir(&dir).unwrap_err();
    assert!(err.contains("symlink"), "unexpected err: {err}");
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&target);
}

#[test]
fn soul_over_16kib_is_refused() {
    let over = "a".repeat(SOUL_MAX + 1);
    let bundle = minimal_bundle(minimal_manifest(""), over, BTreeMap::new());
    let err = check(&bundle, ReachCeiling::home()).unwrap_err();
    assert!(err.contains("16 KiB"), "unexpected err: {err}");
}

#[test]
fn hidden_and_bidi_chars_are_refused() {
    let soul_with_bidi = "Safe heading\nHidden \u{202E}rtl override\n".to_string();
    let bundle = minimal_bundle(minimal_manifest(""), soul_with_bidi, BTreeMap::new());
    let err = check(&bundle, ReachCeiling::home()).unwrap_err();
    assert!(err.contains("hidden"), "unexpected err: {err}");
}

#[test]
fn install_writes_nothing_before_yes() {
    let home = scratch_dir("zero-writes");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();
    assert!(!staged.installed);
    assert!(staged.bot_id.is_none());
    assert!(!home.join("bots.json").exists());
    assert!(!home.join("team.json").exists());
    assert!(!home.join("schedules.json").exists());
    assert!(!home.join("triggers.json").exists());
    assert!(!home.join("skills").exists());
    assert!(!home.join("team").exists());

    let reply = sessions
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: staged.item_id.clone(),
            answer: Answer::Deny,
            confirmed: false,
        }))
        .unwrap();
    assert!(matches!(reply, Reply::Ack));
    assert!(sessions.queue.owner_decision(&staged.item_id).is_none());
    assert!(!home.join("bots.json").exists());
    assert!(!home.join("schedules.json").exists());
    assert!(!home.join("skills").exists());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn unchecked_part_is_not_installed() {
    let home = scratch_dir("unchecked-part");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();

    let applied = apply_card(&mut sessions, &staged.item_id, Some(&["bot".into()])).unwrap();
    assert!(applied.installed);
    let bot_id = applied.bot_id.expect("bot should be installed");
    let team = Team::open(&home);
    assert!(team.list().unwrap().iter().any(|t| t.id == bot_id));
    assert!(
        !home
            .join(format!("team/{bot_id}/skills/brief-style/SKILL.md"))
            .exists()
    );
    assert!(!home.join("skills/brief-style/SKILL.md").exists());
    assert!(sessions.schedules.shown().unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn routines_install_switched_off() {
    let home = scratch_dir("routines-off");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();

    let applied = apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&["bot".into(), "skill:brief-style".into(), "routine:0".into()]),
    )
    .unwrap();
    assert!(applied.installed);
    let bot_id = applied.bot_id.expect("bot id");
    assert!(
        home.join(format!("team/{bot_id}/skills/brief-style/SKILL.md"))
            .exists()
    );
    assert!(!home.join("skills/brief-style/SKILL.md").exists());
    assert!(home.join(format!("team/{bot_id}/reach.json")).exists());
    let scheds = sessions.schedules.list().unwrap();
    assert_eq!(scheds.len(), 1);
    assert!(
        scheds[0].paused,
        "installed routine must always start paused (switched off)"
    );
    assert_eq!(scheds[0].run.label, "Daily Chief");
    assert_eq!(scheds[0].run.teammate.as_deref(), Some(bot_id.as_str()));
    assert!(
        scheds[0]
            .run
            .task
            .as_deref()
            .is_some_and(|t| t.contains("morning brief"))
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn apply_refuses_hash_mismatch_after_bundle_tamper() {
    let home = scratch_dir("hash-tamper");
    let tpl_dir = scratch_dir("hash-tamper-tpl");
    write_bundle_dir(&tpl_dir, &minimal_manifest(""), "# Original soul\n");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(
        &mut sessions,
        Some(tpl_dir.to_string_lossy().into_owned()),
        None,
        None,
        None,
    )
    .unwrap();

    fs::write(tpl_dir.join("soul.md"), "# Tampered soul\n").unwrap();
    let err = apply_card(&mut sessions, &staged.item_id, Some(&["bot".into()])).unwrap_err();
    assert!(
        err.contains("changed after this card"),
        "unexpected err: {err}"
    );
    assert!(Team::open(&home).list().unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&tpl_dir);
}

#[test]
fn install_card_is_card_only_mac_only_and_session_cannot_answer() {
    let home = scratch_dir("card-only");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some("researcher".into()), None, None, None).unwrap();

    let card = sessions.queue.owner_decision(&staged.item_id).unwrap();
    assert!(matches!(card.owner, Some(OwnerAsk::Install { .. })));
    assert!(!card.owner.as_ref().unwrap().yes_off_card());

    let err = sessions
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: staged.item_id.clone(),
            answer: Answer::AllowOnce,
            confirmed: false,
        }))
        .unwrap_err();
    assert!(
        err.contains("answer it on its card"),
        "unexpected err: {err}"
    );

    let err = sessions
        .handle(Request::BotTemplateInstall {
            target: None,
            place: None,
            item: Some(staged.item_id.clone()),
            parts: Some(vec!["bot".into()]),
            confirmed: false,
            import: false,
            review_all: false,
        })
        .unwrap_err();
    assert!(
        err.contains("answer it on its card"),
        "unexpected err: {err}"
    );

    let caller = Caller {
        id: "sess-1".into(),
        project: home.clone(),
    };
    let err = sessions
        .check_agent(
            &caller,
            &Request::BotTemplateInstall {
                target: Some("researcher".into()),
                place: None,
                item: Some(staged.item_id.clone()),
                parts: Some(vec!["bot".into()]),
                confirmed: true,
                import: false,
                review_all: false,
            },
        )
        .unwrap_err();
    assert!(
        err.contains("operation not granted"),
        "unexpected err: {err}"
    );
    assert!(
        sessions
            .check_agent(
                &caller,
                &Request::Approval(crate::api::ApprovalReq::Answer {
                    item: staged.item_id.clone(),
                    answer: Answer::AllowOnce,
                    confirmed: true,
                }),
            )
            .is_err()
    );
    assert!(Team::open(&home).list().unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn designer_draft_goes_through_template_check() {
    let guide_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../nunchiro/guides/team/designer.md");
    let guide = fs::read_to_string(&guide_path)
        .unwrap_or_else(|e| panic!("designer guide missing at {}: {e}", guide_path.display()));
    assert!(guide.contains("nunchiro bot install"));

    let home = scratch_dir("designer-home");
    let project = scratch_dir("designer-proj");
    let draft = project.join("draft-bot");
    let manifest = r#"[bot]
key = "changelog-helper"
group = "coding"
name = "Changelog Helper"
job = "Summarize merged changes into short release bullet points."
seat = "none"
level = "standard"
soul = "soul.md"
reach = { private = false, web = "none", hands = false }
"#;
    write_bundle_dir(
        &draft,
        manifest,
        "Summarize merged pull requests in three crisp bullets.\n",
    );

    let bundle = Bundle::from_dir(&draft).unwrap();
    let checked = check(&bundle, ReachCeiling::default()).unwrap();
    assert_eq!(checked.manifest.bot.seat, SeatHint::None);
    assert!(!checked.reach.private);
    assert_eq!(checked.reach.web, WebReach::None);
    assert!(!checked.reach.hands);

    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(
        &mut sessions,
        Some(draft.to_string_lossy().into_owned()),
        Some(project.clone()),
        None,
        None,
    )
    .unwrap();
    assert!(!staged.installed);
    assert!(Team::open(&home).list().unwrap().is_empty());

    // Adding a hook or script file into the draft folder is refused.
    fs::create_dir_all(draft.join("hooks")).unwrap();
    fs::write(draft.join("hooks/pre.sh"), "#!/bin/sh\necho nope\n").unwrap();
    let err = Bundle::from_dir(&draft).unwrap_err();
    assert!(err.contains("hook"), "unexpected err: {err}");

    // Requesting wider reach than the project place allows is refused.
    let wide = project.join("wide-draft");
    let wide_manifest = manifest.replace(
        "reach = { private = false, web = \"none\", hands = false }",
        "reach = { private = true, web = \"named\", hands = false }",
    );
    write_bundle_dir(&wide, &wide_manifest, "Keep summaries short.\n");
    let err = stage_card(
        &mut sessions,
        Some(wide.to_string_lossy().into_owned()),
        Some(project.clone()),
        None,
        None,
    )
    .unwrap_err();
    assert!(err.contains("reach refused"), "unexpected err: {err}");

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&project);
}

/// A card a session stages after reading outside content starts with its bot and skills unticked, in the stored card and
/// in a device's projection, so an answer that names no parts installs nothing; the owner's own card keeps its defaults.
#[test]
fn a_card_staged_after_outside_content_starts_unchecked() {
    let home = scratch_dir("after-reading");
    let mut sessions = Sessions::open(&home).unwrap();
    let ticked = |sessions: &mut Sessions, item: &str| {
        let Some(OwnerAsk::Install { parts, .. }) =
            sessions.queue.owner_decision(item).unwrap().owner
        else {
            panic!("no Install card")
        };
        let Ok(Reply::Snapshot { asks, .. }) =
            sessions.handle(Request::Session(crate::api::SessionReq::List))
        else {
            panic!("no snapshot")
        };
        let view = asks.iter().find(|a| a.id == item).unwrap();
        let shown: Vec<bool> = view
            .body
            .iter()
            .flat_map(|b| match b {
                crate::queue::view::Block::Checks { checks } => {
                    checks.iter().map(|c| c.checked).collect()
                }
                _ => vec![],
            })
            .collect();
        let stored: Vec<(String, bool)> = parts
            .iter()
            .filter(|p| p.kind != InstallPartKind::Need)
            .map(|p| (p.id.clone(), p.checked))
            .collect();
        (stored, shown)
    };
    let owner = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();
    let (stored, shown) = ticked(&mut sessions, &owner.item_id);
    for part in ["bot", "skill:brief-style"] {
        assert!(stored.contains(&(part.into(), true)), "{part}: {stored:?}");
    }
    assert!(shown.contains(&true), "{shown:?}");
    sessions
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: owner.item_id,
            answer: Answer::Deny,
            confirmed: false,
        }))
        .unwrap();
    // A session in Home, where the chief's template installs.
    let place = Team::open(&home).home();
    fs::create_dir_all(&place).unwrap();
    let caller = Caller {
        id: "sess-web".into(),
        project: fs::canonicalize(&place).unwrap(),
    };
    crate::team::mark_outside(&home, &caller.id, crate::team::Source::Web).unwrap();
    let staged = stage_card(
        &mut sessions,
        Some("daily-chief".into()),
        None,
        None,
        Some(&caller),
    )
    .unwrap();
    let (stored, shown) = ticked(&mut sessions, &staged.item_id);
    assert!(stored.iter().all(|(_, on)| !on), "{stored:?}");
    assert!(stored.iter().any(|(id, _)| id == "skill:brief-style"));
    assert!(!shown.is_empty() && shown.iter().all(|on| !on), "{shown:?}");
    let err = apply_card(&mut sessions, &staged.item_id, None).unwrap_err();
    assert_eq!(err, "select at least one part to install");
    assert!(Team::open(&home).list().unwrap().is_empty());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn all_shipped_templates_declare_typed_grants_and_bundled_portraits() {
    let keys = catalog::keys();
    assert_eq!(keys.len(), 23);
    for key in keys {
        let bundle = catalog::get(key).expect("catalog bundle");
        let manifest_text = std::str::from_utf8(bundle.files.get("bot.toml").unwrap()).unwrap();
        assert!(
            manifest_text.contains("[grants]"),
            "{key} bot.toml must declare explicit typed [grants]"
        );
        assert!(
            !manifest_text.contains("bridges"),
            "{key} bot.toml must not use free-text bridges"
        );
        let checked = check_bundle(&bundle, ReachCeiling::home(), true).expect("valid template");
        assert!(
            !checked.manifest.grants.is_empty(),
            "{key} grants table must be populated"
        );
        let png = crate::team::face_presets::bundled_png(key)
            .unwrap_or_else(|| panic!("missing bundled portrait for {key}"));
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() <= crate::team::face::MAX_OUTPUT_BYTES);
    }
}

#[test]
fn installing_shipped_template_commits_bundled_portrait_sidecar() {
    let home = scratch_dir("bundled-face");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some("pr-manager".into()), None, None, None).unwrap();
    let applied = apply_card(&mut sessions, &staged.item_id, Some(&["bot".into()])).unwrap();
    let bot_id = applied.bot_id.expect("installed bot id");
    let sidecar = crate::team::face::read(&home, &bot_id).expect("bundled face sidecar");
    let crate::team::face::FaceSidecar::Image { sha256, source, .. } = sidecar else {
        panic!("expected image sidecar, got {sidecar:?}");
    };
    assert_eq!(source, crate::team::face::FaceSource::Generated);
    let png = crate::team::face::read_png_checked(&home, &bot_id, &sha256[..16])
        .expect("readable bundled png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn daily_chief_install_retires_seeded_morning_brief_and_keeps_evening_brief() {
    let home = scratch_dir("morning-dedupe");
    let mut sessions = Sessions::open(&home).unwrap();
    let team = Team::open(&home);
    let home_dir = team.home();
    fs::create_dir_all(&home_dir).unwrap();
    let chief = team
        .make(
            crate::team::Teammate {
                id: String::new(),
                name: "Chief".into(),
                job: "Home chief".into(),
                kind: crate::api::AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
            None,
            Some("chief".into()),
        )
        .unwrap();
    let _ = chief;
    crate::schedule::seed_presets(&mut sessions, 0, &|_| 0);
    let seeded = sessions.schedules.list().unwrap();
    assert_eq!(seeded.len(), 2);
    assert!(seeded.iter().any(|e| e.at == "08:30"));
    assert!(seeded.iter().any(|e| e.at == "18:00"));

    // Evening and open loops share the bot but must leave the morning preset alone.
    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();
    apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&[
            "bot".into(),
            "routine:1".into(),
            "routine:2".into(),
            "skill:brief-style".into(),
        ]),
    )
    .unwrap();
    assert!(
        sessions
            .schedules
            .list()
            .unwrap()
            .iter()
            .any(|e| e.at == "08:30")
    );
    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();
    apply_card(&mut sessions, &staged.item_id, Some(&["routine:0".into()])).unwrap();

    let after = sessions.schedules.list().unwrap();
    assert!(
        !after.iter().any(|e| e.at == "08:30"),
        "seeded 08:30 morning brief must be retired: {after:?}"
    );
    assert!(
        after.iter().any(|e| e.at == "07:30"),
        "daily-chief 07:30 routine must be present: {after:?}"
    );
    assert!(
        after.iter().any(|e| e.at == "18:00"),
        "seeded 18:00 evening brief must remain: {after:?}"
    );
    assert_eq!(after.len(), 4);

    // Re-running seed_presets never brings back the retired 08:30 brief.
    crate::schedule::seed_presets(&mut sessions, 0, &|_| 0);
    let rechecked = sessions.schedules.list().unwrap();
    assert_eq!(rechecked.len(), 4);
    assert!(!rechecked.iter().any(|e| e.at == "08:30"));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn daily_chief_mid_apply_rollback_restores_seeded_morning_brief() {
    let home = scratch_dir("morning-rollback");
    let mut sessions = Sessions::open(&home).unwrap();
    let team = Team::open(&home);
    let home_dir = team.home();
    fs::create_dir_all(&home_dir).unwrap();
    team.make(
        crate::team::Teammate {
            id: String::new(),
            name: "Chief".into(),
            job: "Home chief".into(),
            kind: crate::api::AgentKind::Claude,
            model: None,
            effort: None,
            project: None,
            lead: true,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        },
        None,
        Some("chief".into()),
    )
    .unwrap();
    crate::schedule::seed_presets(&mut sessions, 0, &|_| 0);
    assert_eq!(sessions.schedules.list().unwrap().len(), 2);

    let bundle = catalog::get("daily-chief").unwrap();
    let checked = check_bundle(&bundle, ReachCeiling::home(), true).unwrap();
    let chosen = ["bot", "routine:0", "skill:brief-style"]
        .into_iter()
        .map(String::from)
        .collect();
    let mut known = sessions.known_projects();
    let canon_home = fs::canonicalize(&home_dir).unwrap_or_else(|_| home_dir.clone());
    known.insert(home_dir.to_string_lossy().into_owned());
    known.insert(canon_home.to_string_lossy().into_owned());
    let err = super::apply::exercise_mid_apply_rollback(
        &mut sessions,
        &canon_home,
        &checked,
        &chosen,
        &known,
        Vec::new(),
    )
    .unwrap_err();
    assert!(err.contains("simulated"), "unexpected error: {err}");

    let restored = sessions.schedules.list().unwrap();
    assert_eq!(restored.len(), 2);
    assert!(restored.iter().any(|e| e.at == "08:30"));
    assert!(restored.iter().any(|e| e.at == "18:00"));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn fresh_home_daily_chief_install_still_seeds_evening_brief_and_skips_morning() {
    let home = scratch_dir("fresh-daily-chief");
    let mut sessions = Sessions::open(&home).unwrap();
    let team = Team::open(&home);
    let home_dir = team.home();
    fs::create_dir_all(&home_dir).unwrap();

    // No Chief yet: install daily-chief first on a fresh home.
    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();
    apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&["bot".into(), "routine:0".into(), "skill:brief-style".into()]),
    )
    .unwrap();

    // Later, the Home Chief is seated and seed_presets runs.
    team.make(
        crate::team::Teammate {
            id: String::new(),
            name: "Chief".into(),
            job: "Home chief".into(),
            kind: crate::api::AgentKind::Claude,
            model: None,
            effort: None,
            project: None,
            lead: true,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        },
        None,
        Some("chief".into()),
    )
    .unwrap();
    crate::schedule::seed_presets(&mut sessions, 0, &|_| 0);

    let after = sessions.schedules.list().unwrap();
    assert!(
        after.iter().any(|e| e.at == "07:30"),
        "daily-chief 07:30 routine must be present: {after:?}"
    );
    assert!(
        after.iter().any(|e| e.at == "18:00"),
        "seeded 18:00 evening brief must still be seeded on a fresh home: {after:?}"
    );
    assert!(
        !after.iter().any(|e| e.at == "08:30"),
        "seeded 08:30 morning brief must be skipped when daily-chief is already installed: {after:?}"
    );
    assert_eq!(after.len(), 2);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn owner_enabled_morning_brief_is_not_deleted_when_daily_chief_installs_paused() {
    let home = scratch_dir("owner-enabled-morning");
    let mut sessions = Sessions::open(&home).unwrap();
    let team = Team::open(&home);
    let home_dir = team.home();
    fs::create_dir_all(&home_dir).unwrap();
    team.make(
        crate::team::Teammate {
            id: String::new(),
            name: "Chief".into(),
            job: "Home chief".into(),
            kind: crate::api::AgentKind::Claude,
            model: None,
            effort: None,
            project: None,
            lead: true,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        },
        None,
        Some("chief".into()),
    )
    .unwrap();
    crate::schedule::seed_presets(&mut sessions, 0, &|_| 0);
    let morning_id = sessions
        .schedules
        .list()
        .unwrap()
        .into_iter()
        .find(|e| e.at == "08:30")
        .expect("seeded 08:30 brief")
        .id;
    sessions
        .schedules
        .pause(&morning_id, false, 0, &|_| 0)
        .unwrap();

    let staged = stage_card(&mut sessions, Some("daily-chief".into()), None, None, None).unwrap();
    apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&["bot".into(), "routine:0".into(), "skill:brief-style".into()]),
    )
    .unwrap();

    let after = sessions.schedules.list().unwrap();
    let morning = after
        .iter()
        .find(|e| e.at == "08:30")
        .expect("owner-enabled 08:30 brief must be preserved");
    assert!(
        !morning.paused,
        "owner-enabled 08:30 brief must stay enabled"
    );
    let chief_routine = after
        .iter()
        .find(|e| e.at == "07:30")
        .expect("daily-chief 07:30 routine must be present");
    assert!(
        chief_routine.paused,
        "daily-chief 07:30 routine installs paused"
    );
    let evening = after
        .iter()
        .find(|e| e.at == "18:00")
        .expect("seeded 18:00 evening brief must remain");
    assert!(evening.paused, "seeded 18:00 evening brief stays paused");
    assert_eq!(after.len(), 3);
    let _ = fs::remove_dir_all(&home);
}

fn confirmed_install(target: &str, import: bool) -> Request {
    Request::BotTemplateInstall {
        target: Some(target.into()),
        place: None,
        item: None,
        parts: Some(vec!["bot".into()]),
        confirmed: true,
        import,
        review_all: false,
    }
}

#[test]
fn owner_builtin_template_confirmed_installs_directly_without_decision_card() {
    let home = scratch_dir("direct");
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let req = confirmed_install("daily-chief", false);
    let reply = dispatch::dispatch_off_lock(&registry, None, req.clone()).unwrap();
    let sessions = &mut *registry.lock().unwrap();
    assert!(sessions.queue.owner_items().is_empty());
    let Reply::BotTemplateInstall {
        installed: true,
        bot_id: Some(id),
        item,
        hash,
        dropped,
    } = reply
    else {
        panic!("expected an installed bot");
    };
    assert!(item.is_empty() && !hash.is_empty() && dropped.is_empty());
    let dir = home.join("team").join(id);
    for file in ["SOUL.md", "reach.json", "face.png"] {
        assert!(dir.join(file).is_file());
    }
    assert!(!dir.join("skills").exists());
    assert!(sessions.schedules.list().unwrap().is_empty());
    assert!(
        dispatch::handle_owner(sessions, req)
            .unwrap_err()
            .contains("already exists")
    );
    assert!(sessions.queue.owner_items().is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn external_import_confirmed_without_item_is_refused() {
    let home = scratch_dir("direct-import");
    let folder = home.join("bundle");
    write_bundle_dir(&folder, &minimal_manifest(""), "Writes notes.");
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    for import in [true, false] {
        let req = confirmed_install(folder.to_str().unwrap(), import);
        let err = dispatch::dispatch_off_lock(&registry, None, req.clone()).unwrap_err();
        assert!(err.contains("card"), "{err}");
        let mut sessions = registry.lock().unwrap();
        assert_eq!(dispatch::handle_owner(&mut sessions, req).unwrap_err(), err);
        assert!(sessions.queue.owner_items().is_empty());
        assert!(Team::open(&home).list().unwrap().is_empty());
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn session_caller_confirmed_builtin_is_refused() {
    let home = scratch_dir("direct-session");
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let caller = Caller {
        id: "sess-1".into(),
        project: home.clone(),
    };
    let req = confirmed_install("researcher", false);
    let err = dispatch::dispatch_off_lock(&registry, Some(&caller), req.clone()).unwrap_err();
    assert_eq!(
        err,
        "only the owner on this Mac may approve a template install card"
    );
    let mut sessions = registry.lock().unwrap();
    assert_eq!(
        dispatch::handle_agent(&mut sessions, &caller, &req).unwrap_err(),
        err
    );
    assert!(sessions.queue.owner_items().is_empty());
    assert!(Team::open(&home).list().unwrap().is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn specialists_ship_with_safe_grants() {
    for key in ["ci-build-doctor", "migration-guardian"] {
        let bundle = catalog::get(key).unwrap_or_else(|| panic!("missing specialist {key}"));
        let checked = check_bundle(&bundle, ReachCeiling::home(), true).unwrap();
        assert_eq!(checked.manifest.bot.key, key);
        assert!(!checked.manifest.bot.reach.private);
        assert!(!checked.manifest.bot.reach.hands);
        assert_eq!(
            checked.manifest.grants.native_mcp,
            Some(crate::api::NativeMcp::Off)
        );
        assert_eq!(checked.manifest.bot.reach.web, WebSpec::None);
    }
}

#[test]
fn legacy_catalog_keys_resolve_without_replacing_existing_portraits() {
    for (old, current) in [
        ("pr-watcher", "pr-manager"),
        ("pr-closer", "pr-manager"),
        ("morning-chief", "daily-chief"),
        ("evening-chief", "daily-chief"),
        ("open-loops", "daily-chief"),
        ("nightly-audit", "security-redteam"),
        ("release-notes", "release-guardian"),
        ("change-watcher", "researcher"),
        ("deep-researcher", "researcher"),
    ] {
        assert!(!catalog::keys().contains(&old));
        assert_eq!(
            catalog::get(old).unwrap().files,
            catalog::get(current).unwrap().files
        );
        assert!(crate::team::face_presets::bundled_png(old).is_some());
    }
}
