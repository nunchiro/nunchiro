use crate::api::{AgentKind, NativeMcp};
use crate::team::{Team, Teammate, grants, reach};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-team-grants-{name}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn home_bot(name: &str, lead: bool) -> Teammate {
    Teammate {
        id: String::new(),
        name: name.into(),
        job: "Helps in Home.".into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: None,
        lead,
        level: None,
        level_max: None,
        next_level: None,
        agent: None,
    }
}

#[test]
fn grants_sidecar_roundtrips_without_mutating_bots_json_and_unlinks_on_remove() {
    let home = scratch("roundtrip");
    let team = Team::open(&home);
    let bot = team.make(home_bot("Chief", true), None, None).unwrap();
    let bots_before = fs::read(home.join("team/bots.json")).unwrap();

    let saved = grants::BotGrants {
        mcp: vec!["home_cal".into(), "home_notes".into()],
        home_connectors: true,
        native_mcp: Some(NativeMcp::Inherit),
    };
    grants::save(&home, &bot.id, &saved).unwrap();

    // bots.json v1 stays byte-for-byte untouched.
    assert_eq!(fs::read(home.join("team/bots.json")).unwrap(), bots_before);
    assert_eq!(grants::load(&home, &bot.id).unwrap(), Some(saved));

    // Removing the bot unlinks grants.json via remove_artifacts.
    team.remove(&bot.id).unwrap();
    assert!(!grants::path(&home, &bot.id).unwrap().exists());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn grants_sidecar_fails_closed_on_symlinks_unknown_fields_and_bad_names() {
    let home = scratch("fail-closed");
    let team = Team::open(&home);
    let bot = team.make(home_bot("Clerk", false), None, None).unwrap();
    let path = grants::path(&home, &bot.id).unwrap();

    // Unknown field is refused (deny_unknown_fields).
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"v":1,"mcp":[],"extra":true}"#).unwrap();
    assert!(grants::load(&home, &bot.id).is_err());

    // Unsupported version is refused.
    fs::write(&path, r#"{"v":2,"mcp":[]}"#).unwrap();
    assert!(grants::load(&home, &bot.id).is_err());

    // Invalid MCP server name is refused.
    fs::write(&path, r#"{"v":1,"mcp":["../evil"]}"#).unwrap();
    assert!(grants::load(&home, &bot.id).is_err());

    // Symlinked sidecar is refused on both load and save.
    let outside = home.join("outside.json");
    fs::write(&outside, r#"{"v":1,"mcp":[]}"#).unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    assert!(grants::load(&home, &bot.id).is_err());
    assert!(grants::save(&home, &bot.id, &grants::BotGrants::default()).is_err());

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn migrate_home_connectors_off_is_one_time_idempotent_and_preserves_existing_grants() {
    let home = scratch("migrate");
    let team = Team::open(&home);
    let chief = team.make(home_bot("Chief", true), None, None).unwrap();
    let custom = team.make(home_bot("Custom", false), None, None).unwrap();
    let pre = grants::BotGrants {
        mcp: vec!["already_set".into()],
        home_connectors: true,
        native_mcp: Some(NativeMcp::Inherit),
    };
    grants::save(&home, &custom.id, &pre).unwrap();

    let mut features = BTreeMap::new();
    features.insert(crate::home_lock::CONNECTORS_OFF_KEY.into(), json!(true));

    // First migration writes Chief's grants.json (native_mcp=off) and leaves Custom's untouched.
    let first = grants::migrate_home_connectors_off(&home, &features).unwrap();
    assert_eq!(first, 1);
    assert_eq!(
        grants::load(&home, &chief.id).unwrap(),
        Some(grants::BotGrants {
            mcp: vec![],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        })
    );
    assert_eq!(grants::load(&home, &custom.id).unwrap(), Some(pre));

    // Owner later edits Chief's grants.json; a second migration run is a strict no-op.
    let updated = grants::BotGrants {
        mcp: vec!["home_notes".into()],
        home_connectors: true,
        native_mcp: Some(NativeMcp::Inherit),
    };
    grants::save(&home, &chief.id, &updated).unwrap();
    let second = grants::migrate_home_connectors_off(&home, &features).unwrap();
    assert_eq!(second, 0);
    assert_eq!(grants::load(&home, &chief.id).unwrap(), Some(updated));

    // reach.json stores only Reach (private/web/hands), never a browser profile binding.
    reach::save(
        &home,
        &chief.id,
        crate::caps::Reach {
            private: true,
            web: crate::caps::WebReach::None,
            hands: false,
        },
    )
    .unwrap();
    let raw_reach = fs::read_to_string(reach::path(&home, &chief.id).unwrap()).unwrap();
    assert!(!raw_reach.contains("profile"));

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn migrate_home_connectors_off_handles_false_absent_and_corrupt_reach_fail_closed() {
    // 1) Absent home.connectors_off stamps marker immediately so later toggling to false never
    //    retroactively grants home_connectors=true to mate.lead.
    let home_absent = scratch("migrate-absent");
    let team = Team::open(&home_absent);
    let lead = team.make(home_bot("Lead", true), None, None).unwrap();
    let empty_features = BTreeMap::new();
    assert_eq!(
        grants::migrate_home_connectors_off(&home_absent, &empty_features).unwrap(),
        0
    );
    assert!(home_absent.join(".grants-migrated-v1").is_file());
    let mut late_false = BTreeMap::new();
    late_false.insert(crate::home_lock::CONNECTORS_OFF_KEY.into(), json!(false));
    assert_eq!(
        grants::migrate_home_connectors_off(&home_absent, &late_false).unwrap(),
        0
    );
    assert_eq!(grants::load(&home_absent, &lead.id).unwrap(), None);
    let _ = fs::remove_dir_all(&home_absent);

    // 2) Initial home.connectors_off=false migrates private lead -> home_connectors=true,
    //    and non-lead helper -> home_connectors=false, native_mcp=Off.
    let home_false = scratch("migrate-false");
    let team = Team::open(&home_false);
    let priv_lead = team.make(home_bot("PrivLead", true), None, None).unwrap();
    let helper = team.make(home_bot("Helper", false), None, None).unwrap();
    reach::save(
        &home_false,
        &priv_lead.id,
        crate::caps::Reach {
            private: true,
            web: crate::caps::WebReach::None,
            hands: false,
        },
    )
    .unwrap();

    let mut features = BTreeMap::new();
    features.insert(crate::home_lock::CONNECTORS_OFF_KEY.into(), json!(false));
    assert_eq!(
        grants::migrate_home_connectors_off(&home_false, &features).unwrap(),
        2
    );
    assert_eq!(
        grants::load(&home_false, &priv_lead.id).unwrap(),
        Some(grants::BotGrants {
            mcp: vec![],
            home_connectors: true,
            native_mcp: Some(NativeMcp::Inherit),
        })
    );
    assert_eq!(
        grants::load(&home_false, &helper.id).unwrap(),
        Some(grants::BotGrants {
            mcp: vec![],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        })
    );
    let _ = fs::remove_dir_all(&home_false);

    // 3) Corrupt reach.json on a lead fails closed to home_connectors=false, native_mcp=Off.
    let home_corrupt = scratch("migrate-corrupt-reach");
    let team = Team::open(&home_corrupt);
    let corrupt_lead = team
        .make(home_bot("CorruptLead", true), None, None)
        .unwrap();
    let corrupt_path = reach::path(&home_corrupt, &corrupt_lead.id).unwrap();
    fs::create_dir_all(corrupt_path.parent().unwrap()).unwrap();
    fs::write(&corrupt_path, "{not-valid-json").unwrap();
    assert_eq!(
        grants::migrate_home_connectors_off(&home_corrupt, &features).unwrap(),
        1
    );
    assert_eq!(
        grants::load(&home_corrupt, &corrupt_lead.id).unwrap(),
        Some(grants::BotGrants {
            mcp: vec![],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        })
    );
    let _ = fs::remove_dir_all(&home_corrupt);
}
