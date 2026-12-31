//! The workers of a recorded handover (`handed` of the place) follow before the first wake line of a core goes out.
use super::super::tests::Fix;
use super::super::*;
use serde_json::{Value, json};

/// The lines about workers that `id` got or has waiting.
fn lines(f: &Fix, id: &str) -> usize {
    let meta = &f.core.entries[id].meta;
    let rows = meta.send_log.iter().chain(&meta.send_queue);
    rows.filter(|s| s.content.starts_with("worker ")).count()
}
fn agent(f: &mut Fix, label: &str) -> String {
    let id = f.session(label, &f.home.clone());
    // An agent (the process is a shell script; only the kind decides delivery).
    f.core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    id
}
fn start_work(f: &mut Fix, child: &str, parent: &str) {
    f.core.entries.get_mut(child).unwrap().meta.parent = Some(parent.into());
    f.core.grants.parents.insert(child.into(), parent.into());
}
fn parent<'a>(f: &'a Fix, id: &str) -> Option<&'a str> {
    f.core.entries[id].meta.parent.as_deref()
}
/// Stores that `to` leads the place, with the handover `handed` not finished, as the last core left it.
fn record(f: &mut Fix, to: &str, handed: Value) {
    f.core.grants.followed = false;
    let ledger = crate::ledger::Ledger::open(&f.home);
    ledger
        .set_rule(&f.home, |p| {
            p.coordinator = Some(to.into());
            Ok(())
        })
        .unwrap();
    let file = f.home.join("ledger.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    stored["places"][f.home.to_str().unwrap()]["handed"] = handed;
    fs::write(file, serde_json::to_vec(&stored).unwrap()).unwrap();
}
/// An old Lead, its running worker and the new Lead, stopped after the role was stored.
fn stopped(name: &str) -> (Fix, String, String, String) {
    let (mut f, old, worker) = Fix::pair(name);
    let new = agent(&mut f, "coord-2");
    start_work(&mut f, &worker, &old);
    record(
        &mut f,
        &new,
        json!({"from": [old], "to": new, "over": [old, new], "workers": [worker]}),
    );
    // What a restart leaves of the links and of what was told.
    f.core.grants.parents.clear();
    f.core.wakes.clear();
    f.core.restore_parents();
    (f, old, new, worker)
}

#[test]
fn a_worker_that_ends_right_after_a_start_wakes_the_new_lead() {
    let (mut f, old, new, worker) = stopped("handed-start");
    f.finish_turn(&worker);
    f.core.wake_parents();
    assert_eq!((lines(&f, &old), lines(&f, &new)), (0, 1), "(old, new)");
    f.core.wake_parents();
    assert_eq!((lines(&f, &old), lines(&f, &new)), (0, 1), "told once");
}

/// A list that cannot be read is not known: the lines wait, and none is lost.
#[test]
fn wake_lines_wait_while_the_handover_cannot_be_read() {
    let (mut f, old, new, worker) = stopped("handed-unread");
    let file = f.home.join("ledger.json");
    let good = fs::read(&file).unwrap();
    fs::write(&file, "{").unwrap();
    f.finish_turn(&worker);
    f.core.wake_parents();
    assert_eq!((lines(&f, &old), lines(&f, &new)), (0, 0), "(old, new)");
    fs::write(&file, good).unwrap();
    f.core.wake_parents();
    assert_eq!((lines(&f, &old), lines(&f, &new)), (0, 1), "(old, new)");
}

/// The move is not on the disk yet: the lines of the listed workers wait for the save that holds it.
#[test]
fn wake_lines_wait_for_the_save_that_moves_the_workers() {
    let (mut f, old, new, worker) = stopped("handed-unsaved");
    f.finish_turn(&worker);
    crate::room::faults::fail_save(1); // after the save that joins the two Leads
    f.core.wake_parents();
    assert_eq!((lines(&f, &old), lines(&f, &new)), (0, 0), "(old, new)");
    f.core.wake_parents();
    assert_eq!((lines(&f, &old), lines(&f, &new)), (0, 1), "(old, new)");
}

/// Only the listed workers that still sit at an earlier Lead move: not one that somebody moved, and not one that the
/// old session started later.
#[test]
fn only_the_listed_workers_follow() {
    let (mut f, old, listed) = Fix::pair("handed-list");
    let [second, third, other] = ["second", "third", "other"].map(|name| agent(&mut f, name));
    let [moved, later] = ["w2", "w3"].map(|name| f.session(name, &f.home.join(name)));
    start_work(&mut f, &listed, &second);
    start_work(&mut f, &moved, &other);
    start_work(&mut f, &later, &old);
    record(
        &mut f,
        &third,
        json!({"from": [old, second], "to": third, "over": [second, third], "workers": [listed, moved]}),
    );
    f.core.wake_parents();
    assert_eq!(
        [&listed, &moved, &later].map(|w| parent(&f, w)),
        [&third, &other, &old].map(|p| Some(p.as_str())),
        "listed, moved by somebody, started later"
    );
}

/// The user chose a listed worker, or a session that it started, as the Lead: all listed ones go to the session that
/// took over, and no session becomes its own parent or the parent of one above it.
#[test]
fn a_listed_worker_chosen_as_the_lead_goes_with_the_others() {
    for child_leads in [false, true] {
        let (mut f, old, chosen) = Fix::pair(&format!("handed-worker-{child_leads}"));
        let second = agent(&mut f, "second");
        let [other, child] = ["w2", "w3"].map(|name| f.session(name, &f.home.join(name)));
        start_work(&mut f, &chosen, &old);
        start_work(&mut f, &other, &old);
        start_work(&mut f, &child, &chosen);
        let lead = if child_leads { &child } else { &chosen };
        record(
            &mut f,
            lead,
            json!({"from": [old, second], "to": lead, "over": [old, second], "workers": [chosen, other]}),
        );
        f.core.wake_parents();
        assert_eq!(
            [&other, &chosen, &child].map(|w| parent(&f, w)),
            [&second, &second, &chosen].map(|p| Some(p.as_str())),
            "the other worker, the listed one, its child (which leads: {child_leads})"
        );
    }
}

/// The core stopped before the move, and the session that took over ended: the worker stays with the old Lead, which
/// still runs and hears it.
#[test]
fn a_worker_stays_with_a_running_lead_when_the_new_one_ended() {
    let (mut f, old, new, worker) = stopped("handed-ended");
    f.core.end_seat(&new).unwrap();
    f.finish_turn(&worker);
    f.core.wake_parents();
    assert_eq!(parent(&f, &worker), Some(old.as_str()));
    assert_eq!((lines(&f, &old), lines(&f, &new)), (1, 0), "(old, new)");
}

/// The core stopped before the move, and the new Lead is replaced before the next one finished it: the worker goes on to
/// the last one.
#[test]
fn a_worker_on_its_way_follows_the_next_takeover() {
    let (mut f, _, new, worker) = stopped("handed-twice");
    let last = agent(&mut f, "last");
    let place = f.home.clone();
    f.core.take_role(&place, &new, &last).unwrap();
    f.core.wake_parents();
    assert_eq!(parent(&f, &worker), Some(last.as_str()));
}

/// As above, and the first move cannot be saved: the next takeover is refused and its session closes. The Lead stays,
/// and the worker goes to it with the next good save.
#[test]
fn a_takeover_waits_for_the_one_before_it() {
    let (mut f, _, new, worker) = stopped("handed-refused");
    let last = agent(&mut f, "last");
    let place = f.home.clone();
    crate::room::faults::fail_save(1); // after the save that joins the two Leads
    let refused = f.core.take_role(&place, &new, &last).unwrap_err();
    assert!(refused.contains("not saved yet"), "{refused}");
    let lead = crate::ledger::Ledger::open(&place).coordinator(&place);
    assert_eq!(lead, Some(new.clone()));
    assert_eq!(f.core.entries[&last].meta.state, SessionState::Closed);
    f.core.wake_parents();
    assert_eq!(parent(&f, &worker), Some(new.as_str()));
    let saved = crate::ledger::Ledger::open(&place).unfollowed().unwrap();
    assert!(saved.is_empty(), "{saved:?}");
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch_dir(name: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("ns-wk-wt-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    TempDir(fs::canonicalize(dir).unwrap())
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn agent_in(f: &mut Fix, label: &str, folder: &Path) -> String {
    let id = f.session(label, folder);
    f.core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    id
}

#[test]
fn choose_lead_names_a_worker_in_an_unrecorded_linked_worktree() {
    let (mut f, _, _) = Fix::pair("lead-linked-wt");
    let root = scratch_dir("lead-linked-wt");
    let place = root.0.join("repo");
    fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q"]);
    git(&place, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let place = fs::canonicalize(&place).unwrap();
    let wt = root.0.join("hand-wt");
    git(
        &place,
        &["worktree", "add", "-q", "--detach", wt.to_str().unwrap()],
    );
    let wt = fs::canonicalize(&wt).unwrap();

    let old = agent_in(&mut f, "Lead L", &place);
    let new = agent_in(&mut f, "Lead N", &place);
    let ledger = crate::ledger::Ledger::open(&f.home);
    let rules = ledger.place(&place);
    let rules = f
        .core
        .choose_lead(&place, &old, None, "first lead".into(), &rules)
        .unwrap();

    let worker = f.session("Linked worker", &wt);
    start_work(&mut f, &worker, &old);
    assert_eq!(f.core.entries[&worker].meta.project, wt);
    assert_eq!(
        f.core.entries[&worker].linked.as_deref(),
        Some(place.as_path())
    );

    f.core
        .choose_lead(&place, &new, None, "new lead".into(), &rules)
        .unwrap();

    let log = crate::room::Log::open(&f.home, &place).read().unwrap();
    let to_new = log.iter().rfind(|m| m.to == new).expect("note to new lead");
    assert!(
        to_new.body.contains("keeps its running workers (1)")
            && to_new.body.contains("Linked worker"),
        "new lead note: {}",
        to_new.body
    );
    let to_old = log
        .iter()
        .rfind(|m| m.to == old && m.body.contains("you do not lead this project any more"))
        .expect("lead_left note to old lead");
    assert!(
        to_old.body.contains("Your running workers (1)") && to_old.body.contains("Linked worker"),
        "old lead note: {}",
        to_old.body
    );
}

#[test]
fn choose_lead_accepts_a_task_seat_and_skips_stale_repo_and_other_project() {
    let (mut f, _, _) = Fix::pair("lead-task-stale");
    let root = scratch_dir("lead-task-stale");
    let place = root.0.join("proj-a");
    let unlinked = root.0.join("unlinked-wt");
    let stale = root.0.join("stale-wt");
    let other = root.0.join("proj-b");
    for dir in [&place, &unlinked, &stale, &other] {
        fs::create_dir_all(dir).unwrap();
    }
    let place = fs::canonicalize(&place).unwrap();
    let other = fs::canonicalize(&other).unwrap();

    let old = agent_in(&mut f, "Lead L", &place);
    let new = agent_in(&mut f, "Lead N", &place);
    let ledger = crate::ledger::Ledger::open(&f.home);
    let rules = ledger.place(&place);
    f.core
        .choose_lead(&place, &old, None, "first lead".into(), &rules)
        .unwrap();

    let w_task = f.session("Task worker", &unlinked);
    start_work(&mut f, &w_task, &old);
    let (task, _) = ledger
        .make(&place, Some(&old), "Fix checkout", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&task.id, &w_task, "Task worker", None, 1, &|_| true)
        .unwrap();

    let w_stale = f.session("Stale repo", &stale);
    start_work(&mut f, &w_stale, &old);
    f.core.entries.get_mut(&w_stale).unwrap().meta.repo = Some(place.clone());

    let w_other = f.session("Other worker", &other);
    start_work(&mut f, &w_other, &old);
    let (other_task, _) = ledger
        .make(&other, Some(&old), "Secret other", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&other_task.id, &w_other, "Other worker", None, 1, &|_| true)
        .unwrap();

    let rules = ledger.place(&place);
    f.core
        .choose_lead(&place, &new, None, "new lead".into(), &rules)
        .unwrap();

    let log = crate::room::Log::open(&f.home, &place).read().unwrap();
    let to_new = log.iter().rfind(|m| m.to == new).expect("note to new lead");
    let to_old = log
        .iter()
        .rfind(|m| m.to == old && m.body.contains("you do not lead this project any more"))
        .expect("lead_left note to old lead");
    for body in [&to_new.body, &to_old.body] {
        assert!(body.contains("(1)"), "{body}");
        assert!(
            body.contains("Task worker") && body.contains("Fix checkout"),
            "{body}"
        );
        assert!(
            !body.contains("Stale repo")
                && !body.contains("Other worker")
                && !body.contains("Secret other"),
            "{body}"
        );
    }
}
