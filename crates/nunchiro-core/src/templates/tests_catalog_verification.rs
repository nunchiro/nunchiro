//! Catalog-wide schema, reach ceiling, secret-redaction, and 3-consecutive-clean-run verification for all 23 shipped templates.
use super::apply::{apply_card, exercise_mid_apply_rollback, stage_card};
use super::tests::scratch_dir;
use super::*;
use crate::caps::ReachCeiling;
use crate::ledger::Ledger;
use crate::loops::{Loops, draft as draft_loop};
use crate::pressure::Who;
use crate::schedule::routine::{
    AlongsideStore, InputSource, RoutineMode, commit_after_start, eval_before_start, sidecar_path,
};
use crate::sessions::Sessions;
use crate::team::{Team, mask_secrets};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

const AUTOMATION_NEW_KEYS: &[&str] = &[
    "workspace-cleanup",
    "service-watcher",
    "daily-chief",
    "researcher",
    "security-redteam",
    "release-guardian",
    "pr-manager",
    "docs-sync",
    "triage",
    "bug-investigation",
    "dependency-updates",
];

const SPECIALIST_KEYS: &[&str] = &[
    "design-director",
    "security-redteam",
    "system-architect",
    "qa-breaker",
    "perf-sre",
    "product-strategist",
    "ci-build-doctor",
    "migration-guardian",
    "media-writer",
    "agent-smith",
    "release-guardian",
];

fn snapshot_rel_paths(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_rel_paths(root, root, &mut out);
    out
}

fn collect_rel_paths(base: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rel_paths(base, &path, out);
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn expected_home_files(bot_id: &str, checked: &CheckedTemplate) -> BTreeSet<String> {
    let mut expected = BTreeSet::from([
        "queue.json".to_string(),
        "team/USER.md".to_string(),
        "team/bots.json".to_string(),
        "team/team.json".to_string(),
        format!("team/{bot_id}/MEMORY.md"),
        format!("team/{bot_id}/SOUL.md"),
        format!("team/{bot_id}/face.json"),
        format!("team/{bot_id}/face.png"),
        format!("team/{bot_id}/first.json"),
        format!("team/{bot_id}/group.json"),
        format!("team/{bot_id}/reach.json"),
    ]);
    if !checked.manifest.grants.is_empty() {
        expected.insert(format!("team/{bot_id}/grants.json"));
    }
    for skill_name in checked.skills.keys() {
        expected.insert(format!("team/{bot_id}/skills/{skill_name}/SKILL.md"));
    }
    if !checked.manifest.routines.is_empty() {
        expected.insert("schedules.json".to_string());
    }
    if checked
        .manifest
        .routines
        .iter()
        .any(|r| r.mode.as_deref() == Some("alongside") && !r.inputs.is_empty())
    {
        expected.insert("schedule/alongside.json".to_string());
    }
    expected
}

fn check_template_bundle_and_ceilings(
    key: &str,
    seen_names: &mut BTreeSet<String>,
    counts: &mut BTreeMap<&'static str, usize>,
) {
    let bundle = catalog::get(key).unwrap_or_else(|| panic!("missing catalog bundle {key}"));
    for (rel, bytes) in &bundle.files {
        let text = std::str::from_utf8(bytes)
            .unwrap_or_else(|_| panic!("{key}/{rel} must be valid UTF-8"));
        let (masked, masked_count) = mask_secrets(text);
        assert_eq!(
            masked_count, 0,
            "{key}/{rel} triggered secret redaction: {masked}"
        );
        assert_eq!(masked, text, "{key}/{rel} altered by mask_secrets");
    }

    let checked = check_bundle(&bundle, ReachCeiling::home(), true)
        .unwrap_or_else(|e| panic!("{key} failed Home ceiling check: {e}"));
    assert!(
        seen_names.insert(checked.manifest.bot.name.to_ascii_lowercase()),
        "duplicate bot name for {key}: {}",
        checked.manifest.bot.name
    );

    let bot = &checked.manifest.bot;
    assert!(!bot.reach.hands, "{key} must not request hands reach");
    assert!(
        !(bot.reach.private && bot.reach.web == WebSpec::Sealed),
        "{key} must not combine private + sealed web"
    );
    if !bot.reach.private && bot.reach.web != WebSpec::Named && !bot.reach.hands {
        check_bundle(&bundle, ReachCeiling::default(), true)
            .unwrap_or_else(|e| panic!("{key} failed default place ceiling: {e}"));
    } else {
        let err = check_bundle(&bundle, ReachCeiling::default(), true).unwrap_err();
        assert!(
            err.contains("reach refused") || err.contains("only allowed in Home"),
            "{key} unexpected ceiling error: {err}"
        );
    }

    let group_label = match bot.group {
        TemplateGroup::Work => "work",
        TemplateGroup::Code => "code",
        TemplateGroup::Content => "content",
        TemplateGroup::Research => "research",
        TemplateGroup::Life => "life",
        TemplateGroup::Money => "money",
    };
    *counts.entry(group_label).or_insert(0) += 1;

    for routine in &checked.manifest.routines {
        for raw_input in &routine.inputs {
            InputSource::parse(raw_input)
                .unwrap_or_else(|e| panic!("{key} invalid routine input {raw_input:?}: {e}"));
        }
    }

    if SPECIALIST_KEYS.contains(&key) {
        assert_eq!(
            checked.manifest.routines.len(),
            usize::from(matches!(key, "security-redteam" | "release-guardian")),
            "{key} routine count"
        );
        assert!(
            checked.manifest.triggers.is_empty(),
            "specialist {key} must have 0 triggers"
        );
    }
    if AUTOMATION_NEW_KEYS.contains(&key) {
        assert!(
            !checked.manifest.routines.is_empty(),
            "automation template {key} must declare >= 1 routine"
        );
        for part in &checked.parts {
            if matches!(
                part.kind,
                InstallPartKind::Routine | InstallPartKind::Trigger
            ) {
                assert!(!part.default_on, "{key} {} must default off", part.id);
                assert!(!part.checked, "{key} {} must start unchecked", part.id);
            }
        }
        for routine in &checked.manifest.routines {
            if let Some(cmd) = &routine.precheck {
                crate::schedule::check_precheck(cmd.trim())
                    .unwrap_or_else(|e| panic!("{key} invalid precheck: {e}"));
            }
        }
    }
}

fn check_template_contracts() {
    let receipts = check_bundle(
        &catalog::get("receipts-clerk").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    let receipts_soul = receipts.details.soul.to_ascii_lowercase();
    assert!(receipts_soul.contains("bills"));
    assert!(receipts_soul.contains("due date"));
    assert!(receipts_soul.contains("never send"));
    assert!(receipts.reach.private);
    assert_eq!(receipts.reach.web, crate::caps::WebReach::None);
    assert!(!receipts.reach.hands);

    let service = check_bundle(
        &catalog::get("service-watcher").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    assert!(service.manifest.routines[0].precheck.is_none());
    assert!(service.details.soul.contains("launchd"));
    assert!(service.details.soul.contains("launchctl"));
    assert!(service.details.soul.contains("read-only"));
    assert!(!service.details.soul.contains("precheck"));
    assert!(!service.manifest.needs.notes.is_empty());

    let redteam = check_bundle(
        &catalog::get("security-redteam").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    let redteam_soul = redteam.details.soul.to_ascii_lowercase();
    assert!(redteam.details.soul.contains("owner-authorized"));
    assert!(redteam_soul.contains("refuse any request"));
    assert!(redteam_soul.contains("unauthorized external"));

    let evening = check_bundle(
        &catalog::get("evening-chief").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    assert_eq!(evening.manifest.routines[1].when, "weekdays 18:30");
    assert_eq!(
        evening.manifest.routines[1].inputs,
        vec!["digest", "loops", "outbox"]
    );
    assert!(evening.details.soul.contains("alongside brief inputs"));
    assert!(evening.details.soul.contains("removed or resolved"));

    let loops = check_bundle(
        &catalog::get("open-loops").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    assert_eq!(loops.manifest.routines[2].inputs, vec!["loops", "digest"]);
    assert!(loops.details.soul.contains("alongside brief inputs"));

    let alongside_keys: BTreeSet<&str> = catalog::keys()
        .into_iter()
        .filter(|key| {
            let checked =
                check_bundle(&catalog::get(key).unwrap(), ReachCeiling::home(), true).unwrap();
            checked
                .manifest
                .routines
                .iter()
                .any(|r| r.mode.as_deref() == Some("alongside") && !r.inputs.is_empty())
        })
        .collect();
    assert_eq!(
        alongside_keys,
        BTreeSet::from(["daily-chief"]),
        "only daily-chief should write alongside sidecars"
    );
}

#[test]
fn all_23_shipped_templates_pass_schema_ceiling_and_redaction_checks() {
    let keys = catalog::keys();
    assert_eq!(keys.len(), 23, "expected 23 shipped templates");

    let mut seen_keys = BTreeSet::new();
    let mut seen_names = BTreeSet::new();
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();

    for key in &keys {
        assert!(seen_keys.insert(*key), "duplicate catalog key {key}");
        check_template_bundle_and_ceilings(key, &mut seen_names, &mut counts);
    }

    assert_eq!(
        counts,
        BTreeMap::from([
            ("code", 15),
            ("content", 2),
            ("life", 1),
            ("money", 1),
            ("research", 1),
            ("work", 3),
        ])
    );

    check_template_contracts();
}

#[test]
fn all_23_shipped_templates_pass_three_consecutive_clean_install_and_dry_run_passes() {
    let keys = catalog::keys();
    assert_eq!(keys.len(), 23);
    let mut total_passes = 0usize;

    for key in keys {
        let bundle = catalog::get(key).unwrap();
        let checked = check_bundle(&bundle, ReachCeiling::home(), true).unwrap();
        let in_project = checked.manifest.bot.starts_in_project;

        for pass in 1..=3 {
            let home = scratch_dir(&format!("verify-{key}-p{pass}-home"));
            let proj = scratch_dir(&format!("verify-{key}-p{pass}-proj"));
            let team_home = Team::open(&home).home();
            fs::create_dir_all(&team_home).unwrap();

            let mut sessions = Sessions::open(&home).unwrap();
            let baseline_home = snapshot_rel_paths(&home);
            let place = in_project.then(|| proj.clone());

            // 1. Dry-run / Stage: card staged in queue, zero bot/schedule/project side effects.
            let staged = stage_card(&mut sessions, Some((*key).to_string()), place, None, None)
                .unwrap_or_else(|e| panic!("{key} pass {pass} stage failed: {e}"));
            assert!(!staged.installed, "{key} pass {pass} staged prematurely");
            assert!(
                staged.bot_id.is_none(),
                "{key} pass {pass} unexpected bot_id"
            );
            assert!(
                sessions.queue.owner_decision(&staged.item_id).is_some(),
                "{key} pass {pass} missing staged card"
            );
            assert!(
                snapshot_rel_paths(&proj).is_empty(),
                "{key} pass {pass} stage touched project dir"
            );
            let mut expected_after_stage = baseline_home.clone();
            expected_after_stage.insert("queue.json".to_string());
            assert_eq!(
                snapshot_rel_paths(&home),
                expected_after_stage,
                "{key} pass {pass} stage wrote unexpected files"
            );

            // 2. Owner approval apply: select bot + skills + routines (skipping github triggers on local tempdirs).
            let mut selected: Vec<String> = vec!["bot".to_string()];
            for part in &checked.parts {
                if matches!(part.kind, InstallPartKind::Skill | InstallPartKind::Routine) {
                    selected.push(part.id.clone());
                }
            }
            let applied = apply_card(&mut sessions, &staged.item_id, Some(&selected))
                .unwrap_or_else(|e| panic!("{key} pass {pass} apply failed: {e}"));
            assert!(applied.installed, "{key} pass {pass} did not install");
            let bot_id = applied.bot_id.expect("installed bot_id must be present");

            // Project dir stays strictly untouched.
            assert!(
                snapshot_rel_paths(&proj).is_empty(),
                "{key} pass {pass} install touched project dir"
            );

            // Strict file allowlist under isolated NUNCHIRO_HOME.
            let actual_files = snapshot_rel_paths(&home);
            let mut expected_files = baseline_home;
            expected_files.extend(expected_home_files(&bot_id, &checked));
            assert_eq!(
                actual_files, expected_files,
                "{key} pass {pass} wrote unexpected or missing home files"
            );

            // All routines install switched off (paused == true) and bound to the installed bot.
            let schedules = sessions.schedules.list().unwrap();
            assert_eq!(
                schedules.len(),
                checked.manifest.routines.len(),
                "{key} pass {pass} routine count mismatch"
            );
            for sched in &schedules {
                assert!(sched.paused, "{key} pass {pass} routine must start paused");
                assert_eq!(
                    sched.run.teammate.as_deref(),
                    Some(bot_id.as_str()),
                    "{key} pass {pass} routine teammate mismatch"
                );
            }

            // Verify portrait PNG and SOUL.md content.
            let face_png = fs::read(home.join(format!("team/{bot_id}/face.png"))).unwrap();
            assert!(
                face_png.starts_with(b"\x89PNG\r\n\x1a\n"),
                "{key} pass {pass} invalid face.png"
            );
            let soul_text =
                fs::read_to_string(home.join(format!("team/{bot_id}/SOUL.md"))).unwrap();
            assert!(
                !soul_text.trim().is_empty(),
                "{key} pass {pass} empty SOUL.md"
            );

            let _ = fs::remove_dir_all(&home);
            let _ = fs::remove_dir_all(&proj);
            total_passes += 1;
        }
    }

    assert_eq!(total_passes, 23 * 3);
}

fn verify_alongside_template_runtime(
    key: &str,
    expected_inputs: &[InputSource],
    expected_page: &str,
) {
    let home = scratch_dir(&format!("alongside-{key}-home"));
    let team_home = Team::open(&home).home();
    fs::create_dir_all(&team_home).unwrap();
    let now = 1_760_000_000_000u64;

    Ledger::open(&home)
        .make(&team_home, None, "Ship release checklist", &[], false, now)
        .unwrap();
    let row = draft_loop(
        "waiting",
        "Mina",
        "Confirm rollout window",
        Some("2026-12-20"),
        "test",
    )
    .unwrap();
    Loops::open(&home).add(row, now).unwrap();

    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some(key.to_string()), None, None, None).unwrap();
    let selected = vec![
        "bot".to_string(),
        if expected_page == "evening" {
            "routine:1"
        } else {
            "routine:2"
        }
        .to_string(),
    ];
    let applied = apply_card(&mut sessions, &staged.item_id, Some(&selected)).unwrap();
    assert!(applied.installed, "{key} did not install");

    let bots = Team::open(&home).list().unwrap();
    assert_eq!(bots.len(), 1);
    assert!(
        !bots[0].lead,
        "{key} must not take over the chief seat automatically"
    );

    let schedules = sessions.schedules.list().unwrap();
    assert_eq!(schedules.len(), 1);
    let entry = schedules[0].clone();

    let store = AlongsideStore::load(&home).unwrap();
    let cfg = store
        .get(&entry.id)
        .unwrap_or_else(|| panic!("{key} must write alongside sidecar for {}", entry.id));
    assert_eq!(cfg.mode, RoutineMode::Alongside);
    let mut want_inputs = expected_inputs.to_vec();
    want_inputs.sort();
    assert_eq!(cfg.inputs, want_inputs);
    assert_eq!(cfg.page.as_deref(), Some(expected_page));

    let registry = Mutex::new(sessions);
    let prep = eval_before_start(&registry, &entry, now, Who::Session)
        .unwrap()
        .unwrap_or_else(|| panic!("{key} initial eval_before_start must wake with seeded data"));
    assert!(prep.pending_state.is_some());
    let prompt = prep.entry.run.task.as_deref().unwrap_or_default();
    assert!(
        prompt.contains("Ship release checklist"),
        "{key} prompt missing seeded digest task: {prompt}"
    );
    assert!(
        prompt.contains("Confirm rollout window"),
        "{key} prompt missing seeded open loop: {prompt}"
    );
    assert!(
        prompt.contains(&format!("page={expected_page}")),
        "{key} prompt missing page={expected_page}: {prompt}"
    );

    drop(registry);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn alongside_templates_write_sidecar_inject_data_and_rollback_cleanly() {
    verify_alongside_template_runtime(
        "evening-chief",
        &[InputSource::Digest, InputSource::Loops, InputSource::Outbox],
        "evening",
    );
    verify_alongside_template_runtime(
        "open-loops",
        &[InputSource::Loops, InputSource::Digest],
        "loops",
    );

    // Rollback on a fresh home removes the newly created sidecar file cleanly.
    let home = scratch_dir("alongside-rollback-fresh");
    let team_home = Team::open(&home).home();
    fs::create_dir_all(&team_home).unwrap();
    let canon_home = fs::canonicalize(&team_home).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    let checked = check_bundle(
        &catalog::get("evening-chief").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    let chosen: BTreeSet<String> = ["bot", "routine:1"].into_iter().map(String::from).collect();
    let known = BTreeSet::from([canon_home.to_string_lossy().into_owned()]);
    let err = exercise_mid_apply_rollback(
        &mut sessions,
        &canon_home,
        &checked,
        &chosen,
        &known,
        Vec::new(),
    )
    .unwrap_err();
    assert!(err.contains("simulated late failure"), "unexpected: {err}");
    assert!(Team::open(&home).list().unwrap().is_empty());
    assert!(sessions.schedules.list().unwrap().is_empty());
    assert!(AlongsideStore::load(&home).unwrap().list().is_empty());
    assert!(
        !sidecar_path(&home).exists(),
        "rollback must remove newly created schedule/alongside.json"
    );

    // Rollback preserves any pre-existing alongside sidecar entries.
    let staged = stage_card(
        &mut sessions,
        Some("open-loops".to_string()),
        None,
        None,
        None,
    )
    .unwrap();
    apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&["bot".into(), "routine:2".into()]),
    )
    .unwrap();
    let prior_ids: Vec<String> = AlongsideStore::load(&home)
        .unwrap()
        .list()
        .iter()
        .map(|c| c.entry_id.clone())
        .collect();
    assert_eq!(prior_ids.len(), 1);
    // The evening routine now attaches to the same installed Daily Chief.
    let chosen = BTreeSet::from(["routine:1".to_string()]);
    let err = exercise_mid_apply_rollback(
        &mut sessions,
        &canon_home,
        &checked,
        &chosen,
        &known,
        Vec::new(),
    )
    .unwrap_err();
    assert!(err.contains("simulated late failure"), "unexpected: {err}");
    let after_ids: Vec<String> = AlongsideStore::load(&home)
        .unwrap()
        .list()
        .iter()
        .map(|c| c.entry_id.clone())
        .collect();
    assert_eq!(
        after_ids, prior_ids,
        "rollback must preserve existing alongside sidecar entries"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn specialist_template_installs_into_project_place() {
    let home = scratch_dir("specialist-project-home");
    let proj = scratch_dir("specialist-project-dir");
    fs::create_dir_all(Team::open(&home).home()).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();

    let staged = stage_card(
        &mut sessions,
        Some("system-architect".to_string()),
        Some(proj.clone()),
        None,
        None,
    )
    .unwrap();
    let applied = apply_card(&mut sessions, &staged.item_id, Some(&["bot".into()])).unwrap();
    assert!(applied.installed);
    let bot_id = applied.bot_id.expect("specialist bot_id must be present");

    let team = Team::open(&home);
    let canon_proj = fs::canonicalize(&proj).unwrap();
    let expected_project = team.place(&canon_proj);
    assert!(expected_project.is_some());
    let bots = team.list().unwrap();
    assert_eq!(bots.len(), 1);
    assert_eq!(bots[0].id, bot_id);
    assert_eq!(bots[0].project, expected_project);
    assert!(sessions.schedules.list().unwrap().is_empty());
    assert!(!sidecar_path(&home).exists());
    assert!(snapshot_rel_paths(&proj).is_empty());

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
}

fn seed_two_open_items(home: &Path, team_home: &Path, now: u64, use_loops: bool) -> String {
    if use_loops {
        let loops = Loops::open(home);
        let r1 = loops
            .add(
                draft_loop(
                    "waiting",
                    "Mina",
                    "Fix login crash",
                    Some("2026-12-20"),
                    "t",
                )
                .unwrap(),
                now,
            )
            .unwrap();
        loops
            .add(
                draft_loop(
                    "waiting",
                    "Sam",
                    "Review Q4 budget",
                    Some("2026-12-22"),
                    "t",
                )
                .unwrap(),
                now,
            )
            .unwrap();
        return r1.id;
    }
    let ledger = Ledger::open(home);
    let (a, _) = ledger
        .make(team_home, None, "Fix login crash", &[], false, now)
        .unwrap();
    ledger
        .make(team_home, None, "Review Q4 budget", &[], false, now)
        .unwrap();
    a.id
}

fn close_first_and_add_deploy(
    home: &Path,
    team_home: &Path,
    first_id: &str,
    now: u64,
    use_loops: bool,
) {
    if use_loops {
        let loops = Loops::open(home);
        loops.close(first_id, now).unwrap();
        loops
            .add(
                draft_loop("waiting", "Kai", "Approve deploy", Some("2026-12-23"), "t").unwrap(),
                now,
            )
            .unwrap();
    } else {
        let ledger = Ledger::open(home);
        ledger.close(first_id, "done", now).unwrap();
        ledger
            .make(team_home, None, "Approve deploy", &[], false, now)
            .unwrap();
    }
}

fn verify_second_run_and_forced_refresh(key: &str, use_loops: bool) {
    let home = scratch_dir(&format!("alongside-runs-{key}"));
    let team_home = Team::open(&home).home();
    fs::create_dir_all(&team_home).unwrap();
    let t1 = 1_760_000_000_000u64;
    let first_id = seed_two_open_items(&home, &team_home, t1, use_loops);

    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(&mut sessions, Some(key.to_string()), None, None, None).unwrap();
    apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&[
            "bot".into(),
            if use_loops { "routine:2" } else { "routine:1" }.into(),
        ]),
    )
    .unwrap();
    let entry = sessions.schedules.list().unwrap().remove(0);
    let registry = Mutex::new(sessions);

    // Run 1 (initial baseline): both items appear as added.
    let prep1 = eval_before_start(&registry, &entry, t1, Who::Session)
        .unwrap()
        .expect("run 1 must wake");
    let prompt1 = prep1.entry.run.task.as_deref().unwrap_or_default();
    assert!(
        prompt1.contains("Fix login crash"),
        "{key} run 1: {prompt1}"
    );
    assert!(
        prompt1.contains("Review Q4 budget"),
        "{key} run 1: {prompt1}"
    );
    commit_after_start(&prep1);

    // Run 2 (diff wake): removed includes title/summary, unchanged includes carried item, added includes new item.
    let t2 = t1 + 3_600_000;
    close_first_and_add_deploy(&home, &team_home, &first_id, t2, use_loops);
    let prep2 = eval_before_start(&registry, &entry, t2, Who::Session)
        .unwrap()
        .expect("run 2 must wake on diff");
    let prompt2 = prep2.entry.run.task.as_deref().unwrap_or_default();
    assert!(
        prompt2
            .lines()
            .any(|l| l.starts_with("- [") && l.contains("Fix login crash")),
        "{key} run 2 must include removed item summary: {prompt2}"
    );
    assert!(
        prompt2
            .lines()
            .any(|l| l.starts_with("= [") && l.contains("Review Q4 budget")),
        "{key} run 2 must include unchanged item: {prompt2}"
    );
    assert!(
        prompt2
            .lines()
            .any(|l| l.starts_with("+ [") && l.contains("Approve deploy")),
        "{key} run 2 must include added item: {prompt2}"
    );
    commit_after_start(&prep2);

    // Run 3 (forced refresh with no changes): unchanged items stay visible in the prompt.
    let prep3 = eval_before_start(&registry, &entry, t2 + 60_000, Who::Window)
        .unwrap()
        .expect("run 3 forced refresh must wake");
    let prompt3 = prep3.entry.run.task.as_deref().unwrap_or_default();
    assert!(
        prompt3
            .lines()
            .any(|l| l.starts_with("= [") && l.contains("Review Q4 budget")),
        "{key} run 3 forced refresh must include Review Q4 budget: {prompt3}"
    );
    assert!(
        prompt3
            .lines()
            .any(|l| l.starts_with("= [") && l.contains("Approve deploy")),
        "{key} run 3 forced refresh must include Approve deploy: {prompt3}"
    );

    drop(registry);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn alongside_templates_second_run_and_forced_refresh_preserve_context() {
    verify_second_run_and_forced_refresh("evening-chief", false);
    verify_second_run_and_forced_refresh("open-loops", true);
}

#[test]
fn all_23_shipped_templates_have_23_unique_portrait_sha256() {
    use crate::team::{face, face_presets};
    let keys = catalog::keys();
    assert_eq!(keys.len(), 23);
    let mut hashes = BTreeSet::new();
    for key in keys {
        let png = face_presets::bundled_png(key).unwrap_or_else(|| panic!("no portrait for {key}"));
        hashes.insert(face::sha256_hex(png));
    }
    assert_eq!(hashes.len(), 23);
    assert!(hashes.insert(face::sha256_hex(
        face_presets::bundled_png("kuvis").unwrap()
    )));
    assert_eq!(face_presets::BUNDLED_PORTRAITS.len(), 31);
}

/// The subject and the first place of each shipped template. The first place is its own value: a new group must not
/// move where a template starts.
const SUBJECTS: &[(&str, &str, bool)] = &[
    ("agent-smith", "code", false),
    ("bot-designer", "work", false),
    ("bug-investigation", "code", true),
    ("ci-build-doctor", "code", false),
    ("daily-chief", "work", false),
    ("dependency-updates", "code", true),
    ("design-director", "content", false),
    ("docs-sync", "code", true),
    ("errand-runner", "life", false),
    ("media-writer", "content", false),
    ("migration-guardian", "code", false),
    ("perf-sre", "code", false),
    ("pr-manager", "code", true),
    ("product-strategist", "work", false),
    ("qa-breaker", "code", false),
    ("receipts-clerk", "money", false),
    ("release-guardian", "code", false),
    ("researcher", "research", false),
    ("security-redteam", "code", false),
    ("service-watcher", "code", true),
    ("system-architect", "code", false),
    ("triage", "code", true),
    ("workspace-cleanup", "code", true),
];

#[test]
fn every_shipped_template_has_one_subject_and_its_own_first_place() {
    let mut got: Vec<(String, String, bool)> = catalog::list_info()
        .iter()
        .map(|info| {
            let v = serde_json::to_value(info).unwrap();
            (
                info.key.clone(),
                v["group"].as_str().unwrap().to_string(),
                v["starts_in_project"].as_bool().unwrap_or(false),
            )
        })
        .collect();
    got.sort();
    let want: Vec<(String, String, bool)> = SUBJECTS
        .iter()
        .map(|(key, group, place)| (key.to_string(), group.to_string(), *place))
        .collect();
    assert_eq!(got, want);
}
