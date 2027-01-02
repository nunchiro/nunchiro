use super::*;
use crate::{
    acp::{
        Acp, add, antigravity,
        antigravity_runtime::{self as rt, Asset, Hooks, Options, Outcome, VERSION},
        config::Entry,
    },
    api::{
        AgentKind, CanonicalMode, ChatReq, LifetimePatch, PermissionChoice, PermissionReq, Reply,
        Request, Session, SessionReq, SessionState, StartSession,
    },
    approval,
    caps::ALLOW_FULL_ACCESS_KEY,
    ledger::Ledger,
    problems,
    queue::Queue,
    sessions::{Admission, Sessions, handoff_send},
    store,
    team::{Source, mark_outside, outside},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    process::Command,
    time::{Duration, Instant},
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-own-auto-{tag}-{}-{}",
            std::process::id(),
            store::new_id().unwrap()
        ));
        store::private_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git_ok(cwd: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .status()
            .unwrap()
            .success(),
        "git {args:?} failed"
    );
}

fn fake_agy_script(behavior: &str, record_file: &Path) -> Vec<u8> {
    format!(
        r#"#!/usr/bin/env python3
import json, os, sys, time
rec, beh = {rec:?}, {behavior:?}
def log(obj):
    with open(rec, "a") as f:
        f.write(json.dumps(obj) + "\n")
log({{"event": "spawn", "argv": sys.argv[1:], "env": dict(os.environ)}})
sid = f"sess-fake-{{os.getpid()}}"
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    m = msg.get("method")
    if m == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{
            "protocolVersion": 1,
            "agentInfo": {{"name": "Antigravity ACP Server", "version": "1.6.7"}},
            "agentCapabilities": {{"loadSession": True, "auth": {{"logout": {{}}}}}},
            "authMethods": [{{"id": "oauth-personal", "name": "Google"}}]
        }}}}), flush=True)
    elif m in ("session/new", "session/load"):
        if m == "session/load":
            sid = msg["params"].get("sessionId", sid)
        armed = os.path.exists(rec + ".arm")
        avail = [{{"id": "default"}}, {{"id": "accept-edits"}}, {{"id": "plan"}}, {{"id": "auto"}}, {{"id": "turbo"}}]
        if armed and beh in ("late_report", "early_report") and m == "session/load":
            out = [{{"jsonrpc": "2.0", "id": msg["id"], "result": {{"sessionId": sid, "modes": {{"availableModes": avail}}}}}},
                {{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": sid, "update": {{"sessionUpdate": "current_mode_update", "currentModeId": "auto"}}}}}}]
            if beh == "early_report":
                out[0]["result"]["modes"]["currentModeId"] = "plan"
            for part in (out if beh == "late_report" else out[::-1]):
                print(json.dumps(part), flush=True)
                time.sleep(0.05)
        else:
            cur = "auto" if ((beh == "resume_auto" and m == "session/load") or (armed and beh in ("answers_plan", "refuses", "says_then_refuses") and m == "session/load") or (armed and beh == "unmarked_auto_lead" and m == "session/new")) else "default"
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"sessionId": sid, "modes": {{"currentModeId": cur, "availableModes": avail}}}}}}), flush=True)
    elif m == "session/set_mode":
        mode = msg["params"]["modeId"]
        armed = os.path.exists(rec + ".arm")
        log({{"event": "set_mode", "mode": mode}})
        if armed and beh == "says_then_refuses" and mode == "default":
            print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": sid, "update": {{"sessionUpdate": "current_mode_update", "currentModeId": "default"}}}}}}), flush=True)
        if (beh == "refuse_auto" and mode == "auto") or (armed and beh in ("refuses", "says_then_refuses") and mode == "default"):
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "error": {{"code": -32000, "message": "refused"}}}}), flush=True)
        elif beh == "reply_turbo" and mode == "auto":
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"currentModeId": "turbo"}}}}), flush=True)
        elif armed and beh == "answers_plan" and mode == "default":
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"currentModeId": "plan"}}}}), flush=True)
        elif beh == "drop_auto" and mode == "auto":
            pass
        elif beh == "delay_auto" and mode == "auto":
            time.sleep(0.25)
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"currentModeId": "auto"}}}}), flush=True)
        elif (beh == "resume_auto" or (armed and beh in ("late_report", "early_report"))) and mode == "default":
            while not os.path.exists(rec + ".go"):
                time.sleep(0.01)
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"currentModeId": "default"}}}}), flush=True)
        else:
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"currentModeId": mode}}}}), flush=True)
    elif m == "session/prompt":
        log({{"event": "prompt", "text": json.dumps(msg["params"].get("prompt"))}})
        if beh in ("turn_turbo", "turn_unknown"):
            bad = "turbo" if beh == "turn_turbo" else "mystery"
            print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{
                "sessionId": sid,
                "update": {{"sessionUpdate": "current_mode_update", "currentModeId": bad}}
            }}}}), flush=True)
        elif beh == "stream_end":
            while not os.path.exists(rec + ".go"):
                time.sleep(0.01)
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"stopReason": "end_turn"}}}}), flush=True)
            log({{"event": "end_turn"}})
        else:
            print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": {{"stopReason": "end_turn"}}}}), flush=True)
"#,
        rec = record_file.display().to_string(),
    )
    .into_bytes()
}

fn install_fake_managed(home: &Path, version: &str, release_id: &str, script: &[u8]) -> PathBuf {
    let canon = fs::canonicalize(home).unwrap();
    let dir = rt::runtime_root(&canon).join("a".repeat(64));
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("antigravity");
    fs::write(&exe, script).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    let rec = json!({
        "release_id": release_id,
        "version": version,
        "files": { "antigravity": script.len() as u64 }
    });
    fs::write(dir.join(".install-complete.json"), rec.to_string()).unwrap();
    let profile = antigravity::profile(&canon).unwrap();
    let entry = Entry {
        name: "antigravity".into(),
        command: exe.display().to_string(),
        args: rt::acp_args(&profile),
        env: vec![],
        display: None,
    };
    if version == VERSION {
        add::activate_managed(home, entry).unwrap();
    } else {
        add::add(home, entry).unwrap();
        let view = approval::agent_status(home, "antigravity").unwrap();
        approval::grant_agent(home, "antigravity", &view.hash).unwrap();
    }
    exe
}

fn add_approved_agent(home: &Path, name: &str, command: &Path, args: Vec<String>) {
    add::add(
        home,
        Entry {
            name: name.into(),
            command: command.display().to_string(),
            args,
            env: vec![],
            display: None,
        },
    )
    .unwrap();
    let view = approval::agent_status(home, name).unwrap();
    approval::grant_agent(home, name, &view.hash).unwrap();
}

fn set_own_auto(core: &mut Sessions, project: &Path, on: bool) {
    let canon = fs::canonicalize(project).unwrap();
    core.quit_settings(LifetimePatch {
        features: Some(BTreeMap::from([(
            FEATURE_KEY.into(),
            json!({ canon.display().to_string(): on }),
        )])),
        ..Default::default()
    })
    .unwrap();
}

const OWN_TEXT: &str = "text-of-this-test";

fn read_events(log: &Path) -> Vec<Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

struct Harness {
    dir: TempDir,
    home: PathBuf,
    proj: PathBuf,
    log: PathBuf,
    exe: PathBuf,
    core: Sessions,
    lead: String,
}

impl Harness {
    fn new(tag: &str, version: &str, release_id: &str, beh: &str) -> Self {
        Self::open(tag, version, release_id, beh, false)
    }

    fn open(tag: &str, version: &str, release_id: &str, beh: &str, full_lead: bool) -> Self {
        let dir = TempDir::new(tag);
        let (home, proj, log) = (dir.0.join("home"), dir.0.join("proj"), dir.0.join("log"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&proj).unwrap();
        let exe = install_fake_managed(&home, version, release_id, &fake_agy_script(beh, &log));
        let mut core = Sessions::open(&home).unwrap();
        if full_lead {
            core.quit_settings(LifetimePatch {
                features: Some(BTreeMap::from([(
                    ALLOW_FULL_ACCESS_KEY.into(),
                    json!(true),
                )])),
                ..Default::default()
            })
            .unwrap();
        }
        core.handle(Request::Permission(PermissionReq::PermissionAnswers {
            project: proj.clone(),
            on: true,
        }))
        .unwrap();
        set_own_auto(&mut core, &proj, true);
        let mut launch = core
            .launch(StartSession {
                kind: AgentKind::Acp,
                project: proj.clone(),
                worktree: false,
                label: "Lead".into(),
                args: vec!["antigravity".into()],
                model: None,
                effort: None,
                resume: None,
                account: None,
                permission_mode: Some(CanonicalMode::Auto.into()),
            })
            .owner_start();
        if matches!(tag, "lead_bot" | "lead_skill" | "lead_removed") {
            launch = launch.with_teammate("lead");
            if tag == "lead_skill" {
                let skill = "---\nname: notes\ndescription: Take notes\n---\nKeep notes.";
                crate::team::bot_skills::write_skill(&home, "lead", "notes", skill).unwrap();
            }
        }
        let launch = launch.prepare().unwrap();
        let lead = core.start(&launch).unwrap().id;
        let mut h = Self {
            dir,
            home,
            proj,
            log,
            exe,
            core,
            lead,
        };
        let lead_id = h.lead.clone();
        h.wait(&lead_id, |s| {
            s.start_mode == Some(PermissionChoice::Auto) && s.agent_session_id.is_some()
        });
        if full_lead {
            h.core
                .handle(Request::Permission(PermissionReq::SetMode {
                    id: lead_id.clone(),
                    mode: "turbo".into(),
                }))
                .unwrap();
            h.wait(&lead_id, |s| {
                s.start_mode == Some(PermissionChoice::FullAccess)
            });
        }
        let canon = fs::canonicalize(&h.proj).unwrap();
        Ledger::open(&h.home)
            .lead_change(&canon, None, Some(&h.lead), |p| {
                p.coordinator = Some(h.lead.clone());
                Ok(())
            })
            .unwrap();
        h
    }

    fn worker(&mut self, parent: Option<&str>, agent: &str, resume: Option<String>) -> Session {
        let parent = parent.unwrap_or(&self.lead).to_string();
        let caller = crate::grants::Caller {
            id: parent.clone(),
            project: self.proj.clone(),
        };
        let launch = self
            .core
            .launch_as(
                Some(&caller),
                StartSession {
                    kind: AgentKind::Acp,
                    project: self.proj.clone(),
                    worktree: false,
                    label: "Worker".into(),
                    args: vec![agent.into()],
                    model: None,
                    effort: None,
                    resume,
                    account: None,
                    permission_mode: None,
                },
                false,
            )
            .unwrap()
            .prepare()
            .unwrap();
        launch
            .start_as(&mut self.core, Some(&parent), Admission::Worker)
            .unwrap()
    }

    fn pick(&mut self, id: &str, mode: &str) {
        self.core
            .handle(Request::Permission(PermissionReq::SetMode {
                id: id.into(),
                mode: mode.into(),
            }))
            .unwrap();
    }

    fn send_text(&mut self, id: &str, text: &str) {
        self.core
            .handle(Request::Chat(ChatReq::SendText {
                id: id.into(),
                text: text.into(),
                seen: vec![],
                composer: false,
                unheard: false,
            }))
            .unwrap();
    }

    fn snap(&mut self, id: &str) -> Option<Session> {
        match self.core.handle(Request::Session(SessionReq::List)) {
            Ok(Reply::Snapshot { sessions, .. }) => sessions.into_iter().find(|s| s.id == id),
            _ => None,
        }
    }

    fn wait(&mut self, id: &str, pred: impl Fn(&Session) -> bool) -> Session {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            self.core.tick().unwrap();
            if let Some(s) = self.snap(id)
                && pred(&s)
            {
                return s;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for {id}; last={:?}", self.snap(id));
    }

    fn wait_event(&mut self, kind: &str, count: usize, tick_core: bool) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if tick_core {
                self.core.tick().unwrap();
            }
            if self.event_count(kind) >= count {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("timed out waiting for event {kind} >= {count}");
    }

    fn tick_brief(&mut self) {
        for _ in 0..8 {
            let _ = self.core.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Of the prompts only the test's own: the Lead writes into the same log and is told when a worker stops.
    fn event_count(&self, kind: &str) -> usize {
        read_events(&self.log)
            .into_iter()
            .filter(|e| e["event"] == kind)
            .filter(|e| kind != "prompt" || e.to_string().contains(OWN_TEXT))
            .count()
    }

    fn mode_count(&self, mode: &str) -> usize {
        read_events(&self.log)
            .into_iter()
            .filter(|e| e["event"] == "set_mode" && e["mode"] == mode)
            .count()
    }

    fn has_sandbox_spawn(&self) -> bool {
        read_events(&self.log)
            .into_iter()
            .filter(|e| e["event"] == "spawn")
            .any(|e| {
                e["argv"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v == "--sandbox"))
            })
    }

    fn close(&mut self, ids: &[&str]) {
        for id in ids {
            let _ = self.core.close(id, true, true);
        }
        let lead = self.lead.clone();
        let _ = self.core.close(&lead, true, true);
    }
}

#[test]
fn setting_and_worktrees() {
    assert_eq!(
        SWITCH_NOTE,
        "A command outside the sandbox may read, write or send without asking."
    );
    for (val, ok) in [
        (Value::Null, true),
        (json!({"/tmp/project": true}), true),
        (json!({"relative/path": true}), false),
        (json!({"/tmp/project": "yes"}), false),
        (json!(true), false),
    ] {
        assert_eq!(check_feature(&val).is_ok(), ok, "{val}");
    }
    let feat = json!({"/tmp/repo": true, "/tmp/wt-off": false, "/tmp/wt-only": true});
    for (proj, linked, want) in [
        ("/tmp/repo", None, true),
        ("/tmp/repo/", None, false),
        ("/tmp/wt-on", Some("/tmp/repo"), true),
        ("/tmp/wt-off", Some("/tmp/repo"), true),
        ("/tmp/wt-only", Some("/tmp/other"), false),
    ] {
        assert_eq!(
            project_enabled(Some(&feat), Path::new(proj), linked.map(Path::new)),
            want,
            "{proj}"
        );
    }
    assert!(!project_enabled(None, Path::new("/tmp/repo"), None));

    // Exact path key only: another spelling (symlink alias) is off.
    let dir = TempDir::new("settings");
    let (home, repo, alias) = (dir.0.join("home"), dir.0.join("repo"), dir.0.join("alias"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    std::os::unix::fs::symlink(&repo, &alias).unwrap();
    let alias_feat = json!({ alias.display().to_string(): true });
    assert!(!project_enabled(Some(&alias_feat), &repo, None));
    assert!(project_enabled(Some(&alias_feat), &alias, None));
    let mut core = Sessions::open(&home).unwrap();
    assert!(
        core.quit_settings(LifetimePatch {
            features: Some(BTreeMap::from([(FEATURE_KEY.into(), json!({"bad": true}))])),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn eligibility_table() {
    let (rel_167, rel_1528, ver_1528) = rt::release_ids();
    for case in [
        "1.5.28",
        "coordinator",
        "resume",
        "handoff",
        "custom_entry",
        "grandchild",
        "lead_skill",
        "lead_removed",
    ] {
        let (ver, rel) = if case == "1.5.28" {
            (ver_1528, rel_1528)
        } else {
            (VERSION, rel_167)
        };
        let mut h = Harness::new(case, ver, rel, "ok");
        let mut extra_close: Vec<String> = vec![];
        let target = match case {
            "1.5.28" | "lead_skill" => {
                fs::write(&h.log, "").unwrap();
                let w = h.worker(None, "antigravity", None);
                h.wait(&w.id, |s| s.agent_session_id.is_some());
                if case == "lead_skill" {
                    assert!(w.skill_seat.as_ref().unwrap().pins.contains_key("notes"));
                    assert!(!h.has_sandbox_spawn());
                }
                mark_outside(&h.home, &w.id, Source::Web).unwrap();
                w.id
            }
            "coordinator" | "lead_removed" => {
                let w = h.worker(None, "antigravity", None);
                h.wait(&w.id, |s| s.agent_session_id.is_some());
                let canon = fs::canonicalize(&h.proj).unwrap();
                let next = (case == "coordinator").then_some(w.id.as_str());
                Ledger::open(&h.home)
                    .lead_change(&canon, None, next, |p| {
                        p.coordinator = next.map(String::from);
                        Ok(())
                    })
                    .unwrap();
                mark_outside(&h.home, &w.id, Source::Web).unwrap();
                w.id
            }
            "resume" => {
                let w = h.worker(None, "antigravity", None);
                let ready = h.wait(&w.id, |s| s.agent_session_id.is_some());
                mark_outside(&h.home, &w.id, Source::Web).unwrap();
                let _ = h.core.close(&w.id, true, true);
                fs::write(&h.log, "").unwrap();
                let w2 = h.worker(None, "antigravity", ready.agent_session_id);
                h.wait(&w2.id, |s| s.agent_session_id.is_some());
                w2.id
            }
            "handoff" => {
                let src_bin = h.dir.0.join("src-acp");
                fs::write(&src_bin, fake_agy_script("ok", &h.dir.0.join("src.log"))).unwrap();
                fs::set_permissions(&src_bin, fs::Permissions::from_mode(0o755)).unwrap();
                add_approved_agent(&h.home, "src-acp", &src_bin, vec![]);
                let src = h.worker(None, "src-acp", None);
                h.wait(&src.id, |s| s.agent_session_id.is_some());
                extra_close.push(src.id.clone());
                fs::write(&h.log, "").unwrap();
                let reg = std::sync::Mutex::new(h.core);
                handoff_send(
                    &reg,
                    None,
                    &ChatReq::HandoffSend {
                        from: src.id.clone(),
                        to: AgentKind::Acp,
                        text: "continue".into(),
                        acp_agent: Some("antigravity".into()),
                        model: None,
                        effort: None,
                    },
                )
                .unwrap();
                h.core = reg.into_inner().unwrap();
                let Reply::Snapshot { sessions, .. } =
                    h.core.handle(Request::Session(SessionReq::List)).unwrap()
                else {
                    panic!("expected snapshot");
                };
                let tid = sessions
                    .into_iter()
                    .find(|s| {
                        s.acp_agent.as_deref() == Some("antigravity")
                            && s.id != h.lead
                            && s.id != src.id
                    })
                    .map(|s| s.id)
                    .expect("handed-off antigravity session");
                h.wait(&tid, |s| s.agent_session_id.is_some());
                mark_outside(&h.home, &tid, Source::Web).unwrap();
                tid
            }
            "custom_entry" => {
                add_approved_agent(&h.home, "custom-agy", &h.exe, vec!["acp".into()]);
                fs::write(&h.log, "").unwrap();
                let w = h.worker(None, "custom-agy", None);
                h.wait(&w.id, |s| s.agent_session_id.is_some());
                mark_outside(&h.home, &w.id, Source::Web).unwrap();
                w.id
            }
            "grandchild" => {
                let w1 = h.worker(None, "antigravity", None);
                h.wait(&w1.id, |s| s.agent_session_id.is_some());
                extra_close.push(w1.id.clone());
                fs::write(&h.log, "").unwrap();
                let w2 = h.worker(Some(&w1.id), "antigravity", None);
                h.wait(&w2.id, |s| s.agent_session_id.is_some());
                mark_outside(&h.home, &w2.id, Source::Web).unwrap();
                w2.id
            }
            _ => unreachable!(),
        };
        h.tick_brief();
        assert_eq!(h.mode_count("auto"), 0, "{case} must never enter own Auto");
        if matches!(case, "1.5.28" | "handoff" | "custom_entry" | "grandchild") {
            assert!(
                !h.has_sandbox_spawn(),
                "{case} must not prepare own-Auto seat"
            );
        }
        let mut ids: Vec<&str> = extra_close.iter().map(String::as_str).collect();
        ids.push(&target);
        h.close(&ids);
    }
}

#[test]
fn switch_outcomes_table() {
    let (rel_167, _, _) = rt::release_ids();
    for (case, beh, full_lead) in [
        ("ok", "ok", false),
        ("lead_bot", "ok", false),
        ("lowered_before_mark", "ok", false),
        ("refuse_auto", "refuse_auto", false),
        ("reply_turbo", "reply_turbo", false),
        ("late_drop", "delay_auto", false),
        ("resume_full_lead", "resume_auto", true),
        ("queue_write_fail", "stream_end", false),
        ("turn_turbo", "turn_turbo", false),
        ("turn_unknown", "turn_unknown", false),
        ("lower_pick_active", "ok", false),
        ("chosen_auto_then_manual", "ok", false),
        ("refused_then_manual", "refuse_auto", false),
    ] {
        let mut h = Harness::open(case, VERSION, rel_167, beh, full_lead);
        let w = h.worker(None, "antigravity", None);
        h.wait(&w.id, |s| s.agent_session_id.is_some());
        assert_eq!(h.mode_count("auto"), 0, "{case}: no switch before mark");
        if case == "lead_bot" {
            assert!(w.skill_seat.as_ref().unwrap().pins.is_empty());
            assert!(h.has_sandbox_spawn(), "own Auto must be prepared");
            let spawn = read_events(&h.log)
                .into_iter()
                .rfind(|e| e["event"] == "spawn")
                .unwrap();
            assert_eq!(spawn["env"]["GEMINI_HOME"], spawn["argv"][2]);
        }
        if case == "lowered_before_mark" {
            h.pick(&w.id, "manual");
        } else if case.ends_with("_then_manual") {
            h.pick(&w.id, "auto");
            h.wait(&w.id, |s| s.next_mode == Some(PermissionChoice::Auto));
        }
        mark_outside(&h.home, &w.id, Source::Web).unwrap();
        match case {
            "ok" | "lead_bot" => {
                let active = h.wait(&w.id, |s| s.permission_mode.as_deref() == Some("auto"));
                assert_eq!(
                    outside(&h.home, std::slice::from_ref(&w.id)),
                    Some(Source::Web)
                );
                assert_eq!(h.mode_count("auto"), 1);
                assert_eq!(active.start_mode, Some(PermissionChoice::Ask));
                assert_eq!(active.next_mode, Some(PermissionChoice::Ask));
                assert_eq!(active.ran_mode, None);
                fs::write(&h.log, "").unwrap();
                let child = h.worker(Some(&w.id), "antigravity", None);
                let c = h.wait(&child.id, |s| s.agent_session_id.is_some());
                assert!(!h.has_sandbox_spawn(), "{case}: grandchild");
                assert_eq!(c.start_mode, Some(PermissionChoice::Ask));
                assert_eq!(c.next_mode, Some(PermissionChoice::Ask));
                assert_eq!(c.permission_mode.as_deref(), Some("default"));
                assert_eq!(c.ran_mode, None);
                h.close(&[&child.id, &w.id]);
            }
            "lowered_before_mark" | "refuse_auto" => {
                h.tick_brief();
                let s = h.snap(&w.id).unwrap();
                assert_eq!(s.state, SessionState::Running, "{case}");
                assert_ne!(s.permission_mode.as_deref(), Some("auto"), "{case}");
                assert_eq!(
                    h.mode_count("auto"),
                    usize::from(case == "refuse_auto"),
                    "{case}"
                );
                h.close(&[&w.id]);
            }
            "reply_turbo" => {
                let s = h.wait(&w.id, |s| s.state == SessionState::Failed);
                assert_ne!(s.canonical_mode, Some(CanonicalMode::FullAccess));
                assert_eq!(s.problem, Some(problems::own_auto_stopped()));
                assert_eq!(s.ran_mode, None);
                assert_eq!(s.next_mode, Some(PermissionChoice::Ask));
                h.close(&[]);
            }
            "late_drop" => {
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(5) && h.mode_count("auto") == 0 {
                    h.core.tick().unwrap();
                    std::thread::sleep(Duration::from_millis(10));
                }
                set_own_auto(&mut h.core, &h.proj, false);
                let stopped = h.wait(&w.id, |s| s.state == SessionState::Failed);
                std::thread::sleep(Duration::from_millis(300));
                h.core.tick().unwrap();
                let after = h.snap(&w.id).unwrap();
                assert_eq!(stopped.problem, Some(problems::own_auto_stopped()));
                assert_eq!(after.state, SessionState::Failed);
                assert_eq!(after.ran_mode, None);
                assert_eq!(after.next_mode, Some(PermissionChoice::Ask));
                assert_eq!(h.mode_count("default"), 0);
                h.close(&[]);
            }
            "resume_full_lead" => {
                let active = h.wait(&w.id, |s| s.permission_mode.as_deref() == Some("auto"));
                set_own_auto(&mut h.core, &h.proj, false);
                let stopped = h.wait(&w.id, |s| s.state == SessionState::Failed);
                assert_eq!(stopped.problem, Some(problems::own_auto_stopped()));
                // Under this Lead the stored modes are those of main, and neither the switch nor the stop changes them.
                assert_eq!(stopped.start_mode, active.start_mode);
                assert_eq!(stopped.next_mode, active.next_mode);
                assert_eq!(stopped.ran_mode, None);
                assert_eq!(h.mode_count("default"), 0, "one-way must never revert");
                set_own_auto(&mut h.core, &h.proj, true);
                fs::write(&h.log, "").unwrap();
                let w2 = h.worker(None, "antigravity", stopped.agent_session_id);
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(5) && h.mode_count("default") == 0 {
                    h.core.tick().unwrap();
                    std::thread::sleep(Duration::from_millis(15));
                }
                assert_eq!(
                    h.mode_count("default"),
                    1,
                    "must switch resumed auto to Manual"
                );
                h.send_text(&w2.id, OWN_TEXT);
                h.tick_brief();
                assert_eq!(
                    h.event_count("prompt"),
                    0,
                    "prompt must wait for Manual confirm"
                );
                fs::write(format!("{}.go", h.log.display()), b"1").unwrap();
                h.wait_event("prompt", 1, true);
                let r = h.wait(&w2.id, |s| s.permission_mode.as_deref() == Some("default"));
                assert_eq!(r.ran_mode, None);
                assert_eq!(h.mode_count("auto"), 0);
                h.close(&[&w2.id]);
            }
            "queue_write_fail" => {
                let (qp, go) = (h.home.join("queue.json"), format!("{}.go", h.log.display()));
                for (i, drop_set) in [false, true].into_iter().enumerate() {
                    let wid = if i == 0 {
                        w.id.clone()
                    } else {
                        let w2 = h.worker(None, "antigravity", None);
                        h.wait(&w2.id, |s| s.agent_session_id.is_some());
                        mark_outside(&h.home, &w2.id, Source::Web).unwrap();
                        w2.id
                    };
                    h.wait(&wid, |s| s.permission_mode.as_deref() == Some("auto"));
                    h.send_text(&wid, OWN_TEXT);
                    h.wait_event("prompt", i + 1, true);
                    let _ = fs::remove_file(&qp);
                    fs::create_dir(&qp).unwrap();
                    fs::write(&go, b"1").unwrap();
                    h.wait_event("end_turn", i + 1, false);
                    if drop_set {
                        set_own_auto(&mut h.core, &h.proj, false);
                    }
                    h.tick_brief(); // the list cannot be read while the disk refuses writes
                    let _ = fs::remove_dir(&qp);
                    let _ = fs::remove_file(&go);
                    let s = h.snap(&wid).unwrap();
                    assert_eq!(s.state, SessionState::Failed, "drop={drop_set}");
                    assert_eq!(s.problem, Some(problems::own_auto_stopped()));
                }
                h.close(&[]);
            }
            "turn_turbo" | "turn_unknown" => {
                h.wait(&w.id, |s| s.permission_mode.as_deref() == Some("auto"));
                h.send_text(&w.id, OWN_TEXT);
                let s = h.wait(&w.id, |s| s.state == SessionState::Failed);
                assert_eq!(s.problem, Some(problems::own_auto_stopped()), "{case}");
                assert_eq!(s.next_mode, Some(PermissionChoice::Ask), "{case}");
                assert_eq!(s.ran_mode, None, "{case}");
                h.close(&[]);
            }
            "chosen_auto_then_manual" | "refused_then_manual" => {
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(5) && h.mode_count("auto") == 0 {
                    h.core.tick().unwrap();
                    std::thread::sleep(Duration::from_millis(15));
                }
                h.tick_brief();
                assert_eq!(h.mode_count("auto"), 1, "{case}");
                h.pick(&w.id, "manual");
                h.tick_brief();
                let s = h.snap(&w.id).unwrap();
                assert_eq!(s.ran_mode.as_deref(), Some("manual"), "{case}");
                assert_eq!(s.next_mode, Some(PermissionChoice::Ask), "{case}");
                h.close(&[&w.id]);
            }
            "lower_pick_active" => {
                h.wait(&w.id, |s| s.permission_mode.as_deref() == Some("auto"));
                h.pick(&w.id, "accept-edits");
                h.core.tick().unwrap();
                let s = h.snap(&w.id).unwrap();
                assert_eq!(s.state, SessionState::Failed);
                assert_eq!(s.problem, Some(problems::own_auto_stopped()));
                assert_eq!(s.start_mode, Some(PermissionChoice::Ask));
                assert_eq!(s.next_mode, Some(PermissionChoice::Ask));
                assert_eq!(s.ran_mode, None);
                assert_eq!(h.mode_count("accept-edits"), 0);
                h.close(&[]);
            }
            _ => unreachable!(),
        }
    }
}

/// The rights of a running worker stay as last read while the ledger cannot be read.
#[test]
fn an_unreadable_ledger_never_stops_a_running_worker() {
    let (rel_167, _, _) = rt::release_ids();
    let mut h = Harness::open("unread-ledger", VERSION, rel_167, "ok", false);
    let file = h.home.join("ledger.json");
    let w = h.worker(None, "antigravity", None);
    h.wait(&w.id, |s| s.agent_session_id.is_some());
    mark_outside(&h.home, &w.id, Source::Web).unwrap();
    h.wait(&w.id, |s| s.permission_mode.as_deref() == Some("auto"));
    // Also when the first pass over it is the one that cannot read: no agent of its kind ran before.
    assert!(h.core.own_auto_after_arm(&w.id, false));
    crate::store::FAIL_READ.set(Some((file.clone(), 0, 1000)));
    let _ = h.core.tick();
    assert!(crate::store::read_failed());
    let s = h.snap(&w.id).unwrap();
    assert_eq!(s.state, SessionState::Running, "{:?}", s.problem);
    let good = fs::read(&file).unwrap();
    for bad in [&b"{ not json"[..], &good[..]] {
        fs::write(&file, bad).unwrap();
        h.tick_brief();
        let s = h.snap(&w.id).unwrap();
        assert_eq!(s.state, SessionState::Running, "{:?}", s.problem);
        assert_eq!(h.mode_count("default"), 0);
    }
    // A new worker gets no Auto of its own from the older records that still hold for the running ones.
    let new = h.worker(None, "antigravity", None);
    assert!(h.core.own_auto_after_arm(&new.id, true));
    fs::write(&file, b"{ not json").unwrap();
    assert!(!h.core.own_auto_after_arm(&new.id, true));
    fs::write(&file, good).unwrap();
    h.close(&[&w.id, &new.id]);
}

#[test]
fn native_auto_gate_table() {
    let (rel_167, _, _) = rt::release_ids();
    for (case, full_lead) in [
        ("late_report", true),
        ("early_report", true),
        ("answers_plan", true),
        ("refuses", true),
        ("says_then_refuses", true),
        ("unmarked_auto_lead", false),
    ] {
        let mut h = Harness::open(case, VERSION, rel_167, case, full_lead);
        set_own_auto(&mut h.core, &h.proj, false);
        let arm = format!("{}.arm", h.log.display());
        if case == "unmarked_auto_lead" {
            fs::write(&arm, b"1").unwrap();
            fs::write(&h.log, "").unwrap();
            let w = h.worker(None, "antigravity", None);
            h.wait(&w.id, |s| s.start_mode == Some(PermissionChoice::Auto));
            h.tick_brief();
            let s = h.snap(&w.id).unwrap();
            assert_eq!(s.state, SessionState::Running);
            assert_eq!(s.start_mode, Some(PermissionChoice::Auto));
            assert_eq!(s.next_mode, Some(PermissionChoice::Auto));
            assert_eq!(s.canonical_mode, Some(CanonicalMode::Auto));
            assert_eq!(h.mode_count("default"), 1);
            h.close(&[&w.id]);
            continue;
        }
        let w = h.worker(None, "antigravity", None);
        let ready = h.wait(&w.id, |s| s.agent_session_id.is_some());
        mark_outside(&h.home, &w.id, Source::Web).unwrap();
        let _ = h.core.close(&w.id, true, true);
        fs::write(&arm, b"1").unwrap();
        fs::write(&h.log, "").unwrap();
        let w2 = h.worker(None, "antigravity", ready.agent_session_id);
        if matches!(case, "late_report" | "early_report") {
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(5) && h.mode_count("default") == 0 {
                h.core.tick().unwrap();
                std::thread::sleep(Duration::from_millis(15));
            }
            assert_eq!(h.mode_count("default"), 1);
            h.send_text(&w2.id, OWN_TEXT);
            h.tick_brief();
            assert_eq!(h.event_count("prompt"), 0, "prompt must wait for default");
            fs::write(format!("{}.go", h.log.display()), b"1").unwrap();
            h.wait_event("prompt", 1, true);
            let r = h.wait(&w2.id, |s| s.permission_mode.as_deref() == Some("default"));
            assert_eq!(r.state, SessionState::Running);
            assert_eq!(r.ran_mode, None);
            h.close(&[&w2.id]);
        } else {
            let s = h.wait(&w2.id, |s| s.state == SessionState::Failed);
            assert_eq!(s.problem, Some(problems::own_auto_stopped()), "{case}");
            assert_eq!(h.mode_count("default"), 1, "{case}");
            assert_eq!(h.event_count("prompt"), 0, "{case}");
            h.close(&[]);
        }
    }
}

#[test]
fn direct_acp_table() {
    let (rel_167, _, _) = rt::release_ids();
    let url = "https://example.invalid/repo.git";
    for (case, beh, cap, allow_full) in [
        ("timeout", "drop_auto", PermissionChoice::Auto, false),
        ("full_access_lead", "ok", PermissionChoice::FullAccess, true),
        (
            "card_after_refusal",
            "refuse_auto",
            PermissionChoice::Auto,
            false,
        ),
        ("two_idle_pushurl", "ok", PermissionChoice::Auto, false),
    ] {
        let dir = TempDir::new(case);
        let (h, p, l) = (dir.0.join("home"), dir.0.join("proj"), dir.0.join("log"));
        fs::create_dir_all(&h).unwrap();
        fs::create_dir_all(&p).unwrap();
        if case == "two_idle_pushurl" {
            git_ok(&p, &["init", "-q", "-b", "main"]);
            git_ok(&p, &["remote", "add", "origin", url]);
        }
        install_fake_managed(&h, VERSION, rel_167, &fake_agy_script(beh, &l));
        let proof = approval::check_agent(&h, "antigravity").unwrap();
        let mut q = Queue::open(&h).unwrap();
        let mut spawn = |id: &str| {
            let mut a = Acp::spawn_with_readonly(
                &proof,
                &p,
                &h,
                None,
                false,
                None,
                None,
                (&[], cap, true),
                vec![],
                None,
                None,
            )
            .unwrap();
            a.hold_to_lead(cap);
            a.arm_own_auto(true);
            q.register(id, AgentKind::Acp, 0).unwrap();
            let mut m: Session = serde_json::from_value(json!({
                "id": id, "kind": AgentKind::Acp, "project": p, "cwd": p, "label": "",
                "state": SessionState::Running, "agent_session_id": null, "agent_version": null,
                "untested": false, "pid": null, "acp_agent": "antigravity",
            }))
            .unwrap();
            let start = Instant::now();
            while !a.handshaken() && start.elapsed() < Duration::from_secs(5) {
                a.pump(&mut m, &mut q, true, cap, allow_full)
                    .unwrap()
                    .unwrap();
                std::thread::sleep(Duration::from_millis(15));
            }
            (a, m)
        };
        let (mut acp, mut meta) = spawn("d-1");
        let mut second = (case == "two_idle_pushurl").then(|| spawn("d-2"));
        assert!(acp.try_own_auto_switch(true, true, cap, &p));
        if let Some((acp2, _)) = second.as_mut() {
            git_ok(&p, &["remote", "set-url", "--push", "origin", url]);
            assert!(!acp2.try_own_auto_switch(true, true, cap, &p));
        }
        if case == "card_after_refusal" {
            let start = Instant::now();
            while acp.mode_in_flight() && start.elapsed() < Duration::from_secs(5) {
                acp.pump(&mut meta, &mut q, false, cap, allow_full)
                    .unwrap()
                    .unwrap();
                std::thread::sleep(Duration::from_millis(15));
            }
            assert!(!acp.own_auto_active() && acp.own_auto_sent());
            (meta.ran_mode, meta.next_mode) = (Some("auto".into()), Some(PermissionChoice::Auto));
            for choice in [CanonicalMode::AcceptEdits, CanonicalMode::Auto] {
                acp.modes.chosen = Some(choice);
                acp.pump(&mut meta, &mut q, false, cap, allow_full)
                    .unwrap()
                    .unwrap();
                let kept = crate::caps::canonical::to_choice(CanonicalMode::AcceptEdits);
                assert_eq!(meta.next_mode, Some(kept), "never wider again");
                assert_eq!(meta.ran_mode.as_deref(), Some("accept-edits"));
            }
        } else if case == "timeout" {
            assert!(acp.mode_in_flight());
            acp.backdate_mode_in_flight(Duration::from_secs(20));
            acp.pump(&mut meta, &mut q, false, cap, allow_full)
                .unwrap()
                .unwrap();
            assert!(!acp.own_auto_active() && acp.take_own_auto_stop());
            assert!(
                !read_events(&l)
                    .iter()
                    .any(|e| e["event"] == "set_mode" && e["mode"] == "default")
            );
        } else {
            let start = Instant::now();
            while !acp.own_auto_active() && start.elapsed() < Duration::from_secs(5) {
                acp.pump(&mut meta, &mut q, false, cap, allow_full)
                    .unwrap()
                    .unwrap();
                if let Some((a2, m2)) = second.as_mut() {
                    a2.pump(m2, &mut q, false, cap, allow_full)
                        .unwrap()
                        .unwrap();
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            assert!(acp.own_auto_active());
            if let Some((mut a2, _)) = second {
                assert!(!a2.own_auto_active() && !a2.own_auto_sent());
                let n = read_events(&l)
                    .iter()
                    .filter(|e| e["event"] == "set_mode" && e["mode"] == "auto")
                    .count();
                assert_eq!(n, 1);
                a2.stop();
            } else {
                acp.prompt(&meta, &mut q, "hello")
                    .expect("confirmed own Auto under Full-access Lead must not be held");
            }
        }
        acp.stop();
    }
}

#[test]
fn rules_folder_and_cleanup() {
    let (rel_167, _, _) = rt::release_ids();
    let mut h = Harness::new("rules", VERSION, rel_167, "ok");
    fs::write(h.proj.join(".env"), b"SECRET=1\n").unwrap();
    fs::write(h.proj.join(".env.local"), b"SECRET=2\n").unwrap();
    let canon_home = fs::canonicalize(&h.home).unwrap();
    let canon_proj = fs::canonicalize(&h.proj).unwrap();
    let profile_dir = antigravity::profile(&canon_home).unwrap();
    fs::write(profile_dir.join("acp_token.json"), b"{\"fake\":true}").unwrap();
    let acp_profile = profile_dir.join("antigravity-acp");
    fs::create_dir_all(&acp_profile).unwrap();
    fs::write(
        acp_profile.join("settings.json"),
        br#"{"auth":{"type":"oauth-personal"}}"#,
    )
    .unwrap();

    let token = "antigravity-acp/antigravity-oauth-token";
    let state = "antigravity-acp/cache/acp-auth-state.json";
    fs::create_dir_all(acp_profile.join("cache")).unwrap();
    for (file, text) in [
        (token, "fake sign-in"),
        (state, "fake state"),
        ("antigravity-acp/cache/other.json", "other"),
    ] {
        fs::write(profile_dir.join(file), text).unwrap();
    }

    let w = h.worker(None, "antigravity", None);
    h.wait(&w.id, |s| s.agent_session_id.is_some());
    let spawns: Vec<Value> = read_events(&h.log)
        .into_iter()
        .filter(|e| e["event"] == "spawn")
        .collect();
    let argv: Vec<String> = spawns.last().unwrap()["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(argv.iter().any(|a| a == "--sandbox"));
    let gidx = argv.iter().position(|a| a == "--gemini-dir").unwrap();
    let seat_dir = PathBuf::from(&argv[gidx + 1]);
    assert!(
        seat_dir
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("profile-")
    );
    assert!(
        !seat_dir.join("acp_token.json").exists()
            && !seat_dir.join("antigravity-acp/acp_token.json").exists()
    );
    // Only the two sign-in files of this runtime are copied, readable by their owner alone.
    for (file, text) in [(token, "fake sign-in"), (state, "fake state")] {
        let copy = seat_dir.join(file);
        assert_eq!(fs::read_to_string(&copy).unwrap(), text);
        assert_eq!(
            fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(!seat_dir.join("antigravity-acp/cache/other.json").exists());
    assert_eq!(
        fs::canonicalize(
            spawns.last().unwrap()["env"]["GEMINI_HOME"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        fs::canonicalize(&profile_dir).unwrap()
    );
    let cli_dir = seat_dir.join("antigravity-cli");
    let (cli_rule, acp_rule) = (
        cli_dir.join("settings.json"),
        seat_dir.join("antigravity-acp/settings.json"),
    );
    assert_eq!(
        fs::metadata(&cli_dir).unwrap().permissions().mode() & 0o777,
        0o555
    );
    assert_eq!(
        fs::metadata(&cli_rule).unwrap().permissions().mode() & 0o777,
        0o444
    );
    assert_eq!(
        fs::metadata(&acp_rule).unwrap().permissions().mode() & 0o777,
        0o444
    );
    let raw = fs::read(&cli_rule).unwrap();
    assert_eq!(raw, fs::read(&acp_rule).unwrap());
    let val: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(val["auth"], json!({"type": "oauth-personal"}));
    assert_eq!(val["permissions"]["allow"], json!([]));
    assert_eq!(
        val["permissions"]["ask"],
        json!(["command(git push)", "command(regex:git .* push)"])
    );
    let deny: Vec<&str> = val["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(deny.iter().all(|r| {
        (r.starts_with("read_file(") || r.starts_with("write_file(")) && r.ends_with(')')
    }));
    for p in [
        canon_proj.join(".env"),
        canon_proj.join(".env.local"),
        canon_home,
    ] {
        assert!(deny.contains(&format!("read_file({})", p.display()).as_str()));
        assert!(deny.contains(&format!("write_file({})", p.display()).as_str()));
    }
    let plain: Value =
        serde_json::from_slice(&rules_json(&h.home, &h.proj, None, None).unwrap()).unwrap();
    assert_eq!(plain.as_object().unwrap().len(), 1);
    // A worker that locks its folders keeps nothing behind.
    let kept = seat_dir.join("kept");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("file"), b"x").unwrap();
    for dir in ["antigravity-acp/cache", "antigravity-acp", "kept"] {
        fs::set_permissions(seat_dir.join(dir), fs::Permissions::from_mode(0o555)).unwrap();
    }
    h.close(&[&w.id]);
    for file in [token, state] {
        assert!(!seat_dir.join(file).exists(), "{file} goes first");
    }
    // A link to the managed profile in place of the folder: its own sign-in stays.
    let linked = h.home.join("antigravity-seats/profile-linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(&acp_profile, linked.join("antigravity-acp")).unwrap();
    rt::sweep_at_start(&h.home);
    assert!(!linked.exists());
    let _ = fs::set_permissions(&kept, fs::Permissions::from_mode(0o755));
    assert!(profile_dir.join(token).exists());
    // A link of either kind in its place is refused, so no other sign-in can come in.
    let other = h.dir.0.join("other-sign-in");
    fs::rename(profile_dir.join(token), &other).unwrap();
    let into = h.dir.0.join("into");
    for hard in [false, true] {
        if hard {
            fs::hard_link(&other, profile_dir.join(token)).unwrap();
        } else {
            std::os::unix::fs::symlink(&other, profile_dir.join(token)).unwrap();
        }
        assert!(antigravity::copy_sign_in(&h.home, &into).is_err());
        assert!(!into.exists());
        fs::remove_file(profile_dir.join(token)).unwrap();
    }

    // Crash sweep removes read-only profile-* without changing hard-linked file permissions (Codex #9).
    let ext = h.dir.0.join("external-bin");
    fs::write(&ext, b"#!/bin/sh\n").unwrap();
    fs::set_permissions(&ext, fs::Permissions::from_mode(0o755)).unwrap();
    let leftover = h.home.join("antigravity-seats/profile-crash-ro");
    let lcli = leftover.join("antigravity-cli");
    fs::create_dir_all(&lcli).unwrap();
    fs::write(lcli.join("settings.json"), b"{}").unwrap();
    fs::set_permissions(
        lcli.join("settings.json"),
        fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    fs::hard_link(&ext, lcli.join("linked-bin")).unwrap();
    fs::set_permissions(&lcli, fs::Permissions::from_mode(0o555)).unwrap();
    rt::sweep_at_start(&h.home);
    assert!(!leftover.exists());
    assert_eq!(
        fs::metadata(&ext).unwrap().permissions().mode() & 0o777,
        0o755
    );
}

#[test]
fn scripted_git_push_and_worker_env() {
    let (rel_167, _, _) = rt::release_ids();
    let dir = TempDir::new("push");
    let (home, bare, repo, fake_user) = (
        dir.0.join("home"),
        dir.0.join("remote.git"),
        dir.0.join("repo"),
        dir.0.join("user-home"),
    );
    for p in [&home, &repo, &fake_user.join(".config/git")] {
        fs::create_dir_all(p).unwrap();
    }
    let exe = install_fake_managed(&home, VERSION, rel_167, b"#!/bin/sh\n");
    let view = approval::agent_status(&home, "antigravity").unwrap();
    let wenv = antigravity::worker_env(&home, &view.entry, Some(&exe)).unwrap();
    assert!(!wenv.iter().any(|(k, _)| k == "XDG_CONFIG_HOME"));

    assert!(
        Command::new("git")
            .args(["init", "-q", "--bare", bare.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    git_ok(&repo, &["config", "user.email", "t@example.invalid"]);
    git_ok(&repo, &["config", "user.name", "Test"]);
    let mut env: Vec<(String, String)> =
        wenv.iter().filter(|(k, _)| k != "HOME").cloned().collect();
    env.push(("HOME".into(), fake_user.display().to_string()));
    env.extend(push_block_env());

    assert!(push_remotes_blocked(&repo, &env));
    git_ok(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    assert!(push_remotes_blocked(&repo, &env));
    fs::write(repo.join("a.txt"), b"hi\n").unwrap();
    git_ok(&repo, &["add", "a.txt"]);
    let run_with_env = |prog: &str, args: &[&str]| {
        let mut c = Command::new(prog);
        c.args(args).current_dir(&repo);
        for (k, v) in push_block_env() {
            c.env(k, v);
        }
        c.output().unwrap()
    };
    assert!(
        run_with_env("git", &["commit", "-q", "-m", "init"])
            .status
            .success()
    );
    assert!(
        run_with_env("/bin/sh", &["-c", "git push -q origin main"])
            .status
            .success()
    );
    assert!(
        run_with_env("git", &["fetch", "-q", "origin"])
            .status
            .success()
    );

    for target in [
        "https://example.invalid/repo.git",
        "http://example.invalid/repo.git",
        "ssh://example.invalid/repo.git",
        "git@example.invalid:org/repo.git",
        "git://example.invalid/repo.git",
    ] {
        git_ok(&repo, &["remote", "set-url", "origin", target]);
        assert!(push_remotes_blocked(&repo, &env), "{target}");
        let out = run_with_env(
            "/bin/sh",
            &["-c", "git push \"$1\" HEAD:refs/heads/main", "_", target],
        );
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("disabled-push")
        );
    }

    let url = "https://example.invalid/repo.git";
    git_ok(&repo, &["remote", "set-url", "origin", url]);
    git_ok(&repo, &["remote", "set-url", "--push", "origin", url]);
    assert!(!push_remotes_blocked(&repo, &env));
    git_ok(&repo, &["config", "--unset", "remote.origin.pushurl"]);
    for bad in [
        "user@host:repo",
        "host:path",
        "HTTPS://example.invalid/repo.git",
    ] {
        git_ok(&repo, &["remote", "set-url", "origin", bad]);
        assert!(!push_remotes_blocked(&repo, &env), "{bad}");
    }
    git_ok(&repo, &["remote", "set-url", "origin", url]);
    fs::write(
        fake_user.join(".config/git/config"),
        "[remote \"origin\"]\n\tpushurl = https://example.invalid/direct.git\n",
    )
    .unwrap();
    assert!(!push_remotes_blocked(&repo, &env));

    let mut h = Harness::new("late-pushurl", VERSION, rel_167, "ok");
    git_ok(&h.proj, &["init", "-q", "-b", "main"]);
    git_ok(&h.proj, &["remote", "add", "origin", url]);
    let w = h.worker(None, "antigravity", None);
    h.wait(&w.id, |s| s.agent_session_id.is_some());
    git_ok(&h.proj, &["remote", "set-url", "--push", "origin", url]);
    mark_outside(&h.home, &w.id, Source::Web).unwrap();
    h.tick_brief();
    assert_eq!(h.mode_count("auto"), 0);
    h.close(&[&w.id]);
}

#[test]
fn runtime_167_pin_and_1528_compat() {
    struct NoHooks;
    impl Hooks for NoHooks {
        fn cancelled(&self) -> bool {
            false
        }
        fn set_group(&self, _: Option<i32>) {}
        fn progress(&self, _: Option<u64>, _: Option<u64>, _: &str) {}
    }
    let (rel_167, rel_1528, ver_1528) = rt::release_ids();
    let pinned = rt::current_asset().expect("macOS pinned 1.6.7 asset");
    assert!(!rel_167.is_empty() && rt::asset_ready(&pinned));
    let empty = Asset {
        origin: pinned.origin.clone(),
        path: String::new(),
        sha256: String::new(),
        archive_bytes: 0,
        executable_bytes: 0,
        executable_sha256: String::new(),
    };
    assert!(!rt::asset_ready(&empty));
    for (tag, ver, rel, want) in [
        ("rt-1528", ver_1528, rel_1528, false),
        ("rt-167", VERSION, rel_167, true),
    ] {
        let dir = TempDir::new(tag);
        let home = dir.0.join("home");
        fs::create_dir_all(&home).unwrap();
        if !want {
            assert!(matches!(
                rt::install_with(&home, Some(empty.clone()), Options::default(), &NoHooks),
                Outcome::Failed(_)
            ));
        }
        let exe = install_fake_managed(&home, ver, rel, b"#!/bin/sh\n");
        assert!(rt::verify_command(&home, &exe.display().to_string()).is_ok());
        assert_eq!(
            rt::supports_own_auto(&home, &exe.display().to_string(), &exe),
            want
        );
    }
}
