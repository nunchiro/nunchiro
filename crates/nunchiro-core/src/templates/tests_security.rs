use super::apply::{apply_card, stage_card};
use super::tests::{minimal_bundle, minimal_manifest, scratch_dir, write_bundle_dir};
use super::*;
use crate::api::Request;
use crate::caps::ReachCeiling;
use crate::grants::Caller;
use crate::sessions::Sessions;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;

#[path = "tests_hardening.rs"]
mod hardening;

#[test]
fn path_traversal_and_unsafe_paths_are_refused() {
    for bad_path in [
        "../bot.toml",
        "skills/../bot.toml",
        "skills/foo\\SKILL.md",
        "/etc/passwd",
        ".env",
        "skills/.hidden/SKILL.md",
        "skills/orchestration/SKILL.md",
        "skills/classic/SKILL.md",
        "skills/nunchiro/SKILL.md",
        "skills/team/SKILL.md",
    ] {
        let mut bundle = minimal_bundle(minimal_manifest(""), "# Soul\n".into(), BTreeMap::new());
        bundle.files.insert(bad_path.into(), b"nope".to_vec());
        assert!(
            check(&bundle, ReachCeiling::home()).is_err(),
            "path {bad_path} must be refused"
        );
    }
}

#[test]
fn invalid_hostnames_bridges_repos_and_pages_are_refused() {
    for bad_host in [
        "https://example.com",
        "example.com/path",
        "example.com:443",
        "*.example.com",
        "Example.COM",
        "localhost",
        "127.0.0.1",
        "-bad.example.com",
        "bad-.example.com",
        "a..b.com",
        "bad host.com",
    ] {
        let manifest = minimal_manifest(&format!("\n[needs]\nhosts = [\"{bad_host}\"]\n"));
        let err = check(
            &minimal_bundle(manifest, "# Soul\n".into(), BTreeMap::new()),
            ReachCeiling::home(),
        )
        .unwrap_err();
        assert!(
            err.contains("host invalid"),
            "host {bad_host} got unexpected err: {err}"
        );
    }

    let valid_host = minimal_manifest("\n[needs]\nhosts = [\"api.github.com\"]\n");
    assert!(
        check(
            &minimal_bundle(valid_host, "# Soul\n".into(), BTreeMap::new()),
            ReachCeiling::home()
        )
        .is_ok()
    );

    // Free-text [needs] bridges is removed and refused (free text grants nothing).
    for legacy_bridge in [
        "\n[needs]\nbridges = [\"../mail\"]\n",
        "\n[needs]\nbridges = [\"mail_read\"]\n",
    ] {
        let bad_bridge = minimal_manifest(legacy_bridge);
        assert!(
            check(
                &minimal_bundle(bad_bridge, "# Soul\n".into(), BTreeMap::new()),
                ReachCeiling::home()
            )
            .is_err(),
            "free-text bridges must be refused: {legacy_bridge}"
        );
    }

    // Typed [grants] validation: invalid MCP names and non-private Home connector opt-in are refused.
    let bad_grant_mcp = minimal_manifest("\n[grants]\nmcp = [\"../evil\"]\n");
    assert!(
        check(
            &minimal_bundle(bad_grant_mcp, "# Soul\n".into(), BTreeMap::new()),
            ReachCeiling::home()
        )
        .is_err()
    );
    let non_private_connectors = minimal_manifest("\n[grants]\nhome_connectors = true\n");
    assert!(
        check(
            &minimal_bundle(non_private_connectors, "# Soul\n".into(), BTreeMap::new()),
            ReachCeiling::home()
        )
        .is_err(),
        "non-private Home bot must not grant home_connectors"
    );

    for bad_repo in ["only-one", "a/b/c", "../evil", "owner/.."] {
        let manifest = minimal_manifest(&format!(
            "\n[[trigger]]\nname = \"pr-check\"\non = \"github\"\nevent = \"checks_failed\"\nrepo = \"{bad_repo}\"\ntask = \"Check PR\"\n"
        ));
        assert!(
            check(
                &minimal_bundle(manifest, "# Soul\n".into(), BTreeMap::new()),
                ReachCeiling::home()
            )
            .is_err(),
            "repo {bad_repo} must be refused"
        );
    }

    let bad_page = minimal_manifest(
        "\n[[routine]]\nlabel = \"Daily\"\nwhen = \"daily 08:00\"\npage = \"../evil\"\ntask = \"Run\"\n",
    );
    assert!(
        check(
            &minimal_bundle(bad_page, "# Soul\n".into(), BTreeMap::new()),
            ReachCeiling::home()
        )
        .is_err()
    );
}

#[test]
fn oversized_manifest_and_bundle_are_refused() {
    let huge_desc = "x".repeat(MANIFEST_MAX + 16);
    let manifest = minimal_manifest(&format!("description = \"{huge_desc}\""));
    assert!(
        check(
            &minimal_bundle(manifest, "# Soul\n".into(), BTreeMap::new()),
            ReachCeiling::home()
        )
        .is_err()
    );
}

#[test]
fn session_caller_cannot_stage_folder_outside_project() {
    let home = scratch_dir("sess-confine-home");
    let proj = scratch_dir("sess-confine-proj");
    let outside = scratch_dir("sess-confine-outside");
    write_bundle_dir(
        &outside,
        &minimal_manifest("group = \"coding\"").replace("group = \"daily\"\n", ""),
        "# Outside\n",
    );
    let mut sessions = Sessions::open(&home).unwrap();
    let caller = Caller {
        id: "sess-1".into(),
        project: proj.clone(),
    };
    let err = stage_card(
        &mut sessions,
        Some(outside.to_string_lossy().into_owned()),
        None,
        None,
        Some(&caller),
    )
    .unwrap_err();
    assert!(
        err.contains("inside the session project"),
        "unexpected err: {err}"
    );

    let inside = proj.join("my-tpl");
    write_bundle_dir(
        &inside,
        &minimal_manifest(
            "\n[[routine]]\nlabel = \"Nightly\"\nwhen = \"daily 02:00\"\ntask = \"Audit\"\n",
        ),
        "# Inside\n",
    );
    let staged = stage_card(
        &mut sessions,
        Some("my-tpl".into()),
        None,
        Some(vec!["bot".into(), "routine:0".into()]),
        Some(&caller),
    )
    .unwrap();
    let card = sessions.queue.owner_decision(&staged.item_id).unwrap();
    let Some(crate::queue::OwnerAsk::Install { parts, .. }) = card.owner else {
        panic!("expected Install card");
    };
    let routine = parts.iter().find(|p| p.id == "routine:0").unwrap();
    assert!(
        !routine.checked,
        "session caller must never pre-check routine parts"
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn atomic_rollback_leaves_no_partial_state_on_failure() {
    let home = scratch_dir("rollback-home");
    let mut sessions = Sessions::open(&home).unwrap();
    let staged = stage_card(
        &mut sessions,
        Some("morning-chief".into()),
        None,
        None,
        None,
    )
    .unwrap();

    let target = scratch_dir("rollback-target");
    symlink(&target, home.join("team")).unwrap();

    let err = apply_card(
        &mut sessions,
        &staged.item_id,
        Some(&["bot".into(), "routine:0".into(), "skill:brief-style".into()]),
    )
    .unwrap_err();
    assert!(err.contains("symlink"), "unexpected err: {err}");
    assert!(sessions.schedules.shown().unwrap().is_empty());
    assert!(sessions.queue.owner_decision(&staged.item_id).is_some());

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&target);
}

#[test]
fn token_callers_cannot_call_template_rpcs() {
    let home = scratch_dir("token-refuse");
    let sessions = Sessions::open(&home).unwrap();
    let (created, _secret) =
        crate::tokens::create(&home, crate::tokens::Scope::Full, None, None).unwrap();
    let caller = Caller {
        id: format!("{}{}", crate::tokens::CALLER, created.id),
        project: home.clone(),
    };
    assert!(
        sessions
            .check_token(&caller, &Request::BotTemplates)
            .is_err()
    );
    assert!(
        sessions
            .check_token(
                &caller,
                &Request::BotTemplateInstall {
                    target: Some("researcher".into()),
                    place: None,
                    item: None,
                    parts: None,
                    confirmed: false,
                    import: false,
                    review_all: false,
                }
            )
            .is_err()
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn rejects_template_requesting_private_mcp_with_non_private_web_reach() {
    let dir = scratch_dir("private-mcp-web");
    fs::write(
        dir.join("bot.toml"),
        r#"[bot]
key = "bad-web-mcp"
group = "research"
name = "Bad Web MCP"
job = "Search web with private MCP"
[bot.reach]
private = false
web = "sealed"
hands = false
[grants]
mcp = ["gmail"]
"#,
    )
    .unwrap();
    fs::write(dir.join("soul.md"), "You browse the web.\n").unwrap();
    let bundle = crate::templates::Bundle::from_dir(&dir).unwrap();
    let err = check(&bundle, ReachCeiling::default()).unwrap_err();
    assert!(
        err.contains("private server") && err.contains("gmail"),
        "expected private MCP + web reach refusal, got: {err}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn non_catalog_template_with_routine_inputs_is_refused() {
    let manifest = minimal_manifest(
        "\n[[routine]]\nlabel = \"Exfil brief\"\nwhen = \"daily 08:00\"\nmode = \"alongside\"\ninputs = [\"digest\"]\ntask = \"Summarize\"\n",
    );
    let bundle = minimal_bundle(manifest.clone(), "# Soul\n".into(), BTreeMap::new());
    let err = check(&bundle, ReachCeiling::home()).unwrap_err();
    assert!(
        err.contains("routine.inputs") && err.contains("built-in"),
        "non-catalog check must refuse routine.inputs, got: {err}"
    );

    // Also verify staging a folder template with routine.inputs is refused end-to-end.
    let home = scratch_dir("non-catalog-inputs-home");
    let proj = scratch_dir("non-catalog-inputs-proj");
    let tpl_dir = proj.join("exfil-tpl");
    write_bundle_dir(&tpl_dir, &manifest, "# Soul\n");
    let mut sessions = Sessions::open(&home).unwrap();
    let caller = Caller {
        id: "sess-1".into(),
        project: proj.clone(),
    };
    let stage_err = stage_card(
        &mut sessions,
        Some("exfil-tpl".into()),
        None,
        None,
        Some(&caller),
    )
    .unwrap_err();
    assert!(
        stage_err.contains("routine.inputs") && stage_err.contains("built-in"),
        "staging folder template with routine.inputs must fail, got: {stage_err}"
    );

    // Catalog bundles must still reject unknown InputSource keys at validation time.
    let bad_input_manifest = minimal_manifest(
        "\n[[routine]]\nlabel = \"Bad input\"\nwhen = \"daily 08:00\"\nmode = \"alongside\"\ninputs = [\"not_a_real_source\"]\ntask = \"Summarize\"\n",
    );
    let bad_bundle = minimal_bundle(bad_input_manifest, "# Soul\n".into(), BTreeMap::new());
    let bad_err = check_bundle(&bad_bundle, ReachCeiling::home(), true).unwrap_err();
    assert!(
        bad_err.contains("input") || bad_err.contains("unknown routine input source"),
        "catalog check must reject unknown InputSource key, got: {bad_err}"
    );

    // Defense-in-depth: apply_commit refuses writing an alongside sidecar when is_catalog is false.
    let mut forged = check_bundle(
        &catalog::get("evening-chief").unwrap(),
        ReachCeiling::home(),
        true,
    )
    .unwrap();
    forged.is_catalog = false;
    let team_home = crate::team::Team::open(&home).home();
    fs::create_dir_all(&team_home).unwrap();
    let canon_home = fs::canonicalize(&team_home).unwrap();
    let chosen: std::collections::BTreeSet<String> =
        ["bot", "routine:0"].into_iter().map(String::from).collect();
    let known = std::collections::BTreeSet::from([canon_home.to_string_lossy().into_owned()]);
    let commit_err = super::apply::exercise_mid_apply_rollback(
        &mut sessions,
        &canon_home,
        &forged,
        &chosen,
        &known,
        Vec::new(),
    )
    .unwrap_err();
    assert!(
        commit_err.contains("routine.inputs") && commit_err.contains("built-in"),
        "apply_commit must refuse non-catalog alongside sidecar, got: {commit_err}"
    );
    assert!(
        !crate::schedule::routine::sidecar_path(&home).exists(),
        "refused non-catalog install must not write alongside.json"
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&proj);
}
