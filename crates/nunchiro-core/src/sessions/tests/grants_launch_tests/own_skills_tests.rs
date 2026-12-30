use super::*;

/// A fake Codex that puts its own skills in its home as soon as it runs, as the real one does. As there, the command line
/// decides first, then the project's file of the folder it works in (`--cd`), then the file in its home. An `old` one
/// knows no switch. It writes `.ran` beside itself when it runs as the worker.
fn approve_codex_with_own_skills(home: &Path, old: bool) {
    use std::os::unix::fs::PermissionsExt;
    let codex = home.join("codex-with-own-skills");
    let answers = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/codex-app-server"
    );
    // Only in a home below this test's own folder: any other one could be the real Codex home.
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo 'codex-cli 0.180.0'; exit 0; fi
says() {{ grep -s -A1 '^\[skills.bundled\]' "$1" | grep -q "^enabled = $2"; }}
off() {{
  {old} && return 1
  case " $* " in *" -c skills.bundled.enabled=false "*) return 0;; esac
  dir=.; last=
  for arg; do [ "$last" != --cd ] || dir=$arg; last=$arg; done
  ! says "$dir/.codex/config.toml" true && says "$CODEX_HOME/config.toml" false
}}
case "$CODEX_HOME" in '{}'/*) off "$@" || mkdir -p "$CODEX_HOME/skills/.system/skill-creator";; esac
[ "$1" != app-server ] || exec '{answers}'
: > "$0.ran"
exec cat >/dev/null
"#,
        home.display()
    );
    fs::write(&codex, script).unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
    let path = codex.to_str().unwrap().to_string();
    let check =
        crate::approval::command_check(home, AgentKind::Codex, path, vec![], vec![]).unwrap();
    crate::approval::command_grant(home, AgentKind::Codex, check.hash.as_deref().unwrap()).unwrap();
}

#[derive(Default)]
struct Case {
    acp: bool,
    /// The Lead is no bot, so its worker has no skill scope. Its home is private all the same: it only reads, so it
    /// gets no MCP server.
    plain: bool,
    /// The project's own Codex file switches the skills on.
    on: bool,
    /// The worker is told to work in another project whose file does.
    cd: bool,
    /// The steps of a model switch: Codex is asked again, then the worker's home is made anew.
    switched: bool,
    old: bool,
}

/// Whether a read-only Codex worker has Codex's own skills in its private home once it runs, or what refuses it.
fn own_skills(name: &str, case: Case) -> Result<bool, String> {
    let (home, work) = (
        scratch(&format!("own-skills-{name}")),
        scratch(&format!("own-skills-{name}-proj")),
    );
    let (root, proj) = (
        fs::canonicalize(&home).unwrap(),
        fs::canonicalize(&work).unwrap(),
    );
    let other = root.join("other");
    for (dir, on) in [(&proj, case.on), (&other, case.cd)] {
        fs::create_dir_all(dir.join(".codex")).unwrap();
        let text = format!("[skills.bundled]\nenabled = {on}\n");
        fs::write(dir.join(".codex/config.toml"), text).unwrap();
    }
    approve_codex_with_own_skills(&root, case.old);
    let mut core = Sessions::open(&root).unwrap();
    let kind = match case.acp {
        true => AgentKind::Acp,
        false => AgentKind::Claude,
    };
    let lead = cat_as(&mut core, &proj, kind);
    if !case.plain {
        core.entries.get_mut(&lead).unwrap().meta.teammate = Some(crate::store::new_id().unwrap());
    }
    let caller = crate::grants::Caller {
        id: lead,
        project: proj.clone(),
    };
    let mut args = vec![crate::api::READ_ONLY_ARG];
    if case.cd {
        args.extend(["--cd", other.to_str().unwrap()]);
    }
    let start = StartSession {
        kind: AgentKind::Codex,
        ..claude_start(&proj, &args)
    };
    let started = core
        .launch_as(Some(&caller), start, false)
        .and_then(|launch| launch.prepare())
        .and_then(|mut launch| {
            if case.switched {
                launch.ask_codex()?;
                crate::sessions::claude_modes::refresh_seat_home(&launch)?;
            }
            let worker = core.start_granted(&caller, &launch, false)?;
            launch.committed = true;
            Ok(worker)
        });
    let found = started.map(|worker| {
        let ran = root.join("codex-with-own-skills.ran");
        let came = (0..1000).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            ran.exists()
        });
        assert!(came, "{name}: the worker never ran");
        let seat = core.entries[&worker.id].meta.codex_home.clone();
        let seat = seat.expect("a worker that only reads has a private home");
        seat.join("skills/.system").exists()
    });
    let _ = core.handle(Request::Stop);
    found
}

#[test]
fn a_lead_that_is_a_bot_starts_a_read_only_codex_worker() {
    let case = |acp, plain| Case {
        acp,
        plain,
        ..Case::default()
    };
    assert_eq!(own_skills("acp-bot", case(true, false)), Ok(false));
    assert_eq!(own_skills("claude-bot", case(false, false)), Ok(false));
    let plain = own_skills("acp-plain", case(true, true));
    assert_eq!(plain, Ok(true), "no scope, so Codex keeps its own skills");
}

#[test]
fn no_file_of_a_project_switches_the_own_skills_of_codex_on() {
    let case = |on, cd, switched| Case {
        on,
        cd,
        switched,
        ..Case::default()
    };
    let found = [
        own_skills("project-on", case(true, false, false)),
        own_skills("other-folder", case(false, true, false)),
        own_skills("model-switch", case(true, false, true)),
    ];
    assert_eq!(found, [Ok(false), Ok(false), Ok(false)]);
}

#[test]
fn an_older_codex_without_the_switch_is_named() {
    let old = Case {
        old: true,
        ..Case::default()
    };
    let why = own_skills("old-codex", old).unwrap_err();
    assert!(
        why.starts_with("skill_scope_invalid: Codex added") && why.contains("Update Codex"),
        "{why:?}"
    );
}
