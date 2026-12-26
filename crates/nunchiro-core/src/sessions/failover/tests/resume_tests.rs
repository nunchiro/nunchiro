// What a writer reads in its line after it moved to another account.
use super::table_tests::Run;
use super::*;
use crate::ledger::resume::LIMIT;

const STILL_RAN: &str = "The earlier worker still ran when this was read. Run git status and git log again before you go on.";
const HAS_GIT: &str = "Nunchiro read this folder";
const NO_GIT: &str = "Nunchiro could not read git here";

fn git(dir: &Path, args: &[&str]) {
    let mut git = std::process::Command::new("git");
    git.arg("-C").arg(dir);
    git.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
    git.args(["-c", "commit.gpgsign=false"]);
    assert!(git.args(args).status().unwrap().success(), "{args:?}");
}

/// A writer in a repository of its own.
fn writer(tag: &str) -> Run {
    let run = Run::new(&format!("stop-{tag}"), "Builder", "code");
    git(&run.place(), &["init", "-q"]);
    git(
        &run.place(),
        &["commit", "-q", "--allow-empty", "-m", "one"],
    );
    std::fs::write(run.place().join("new.txt"), "x").unwrap();
    run
}

/// The one line that the new run got from the core.
fn line(run: &Run, moved: Response) -> String {
    let Reply::Started { session, .. } = moved.unwrap() else {
        panic!("not moved")
    };
    let mut s = run.core.lock().unwrap();
    assert!(!s.seat_now(&run.id).live, "the old run is stopped");
    let now = s.session_of(&session.id).unwrap();
    let rows = now.send_queue.iter().chain(&now.send_log);
    let sent: std::collections::BTreeMap<_, _> =
        rows.map(|r| (r.id.clone(), r.content.clone())).collect();
    assert_eq!(sent.len(), 1, "sent once: {sent:?}");
    let line = sent.into_values().next().unwrap();
    assert!(
        line.starts_with("Continued on account plan for task "),
        "{line}"
    );
    line
}

/// Moves the seat as `run` does, with something that happens before the read and before the lock.
fn moved(run: &Run, before: impl Fn(), after: impl Fn(&mut StopPoint)) -> String {
    let (mut plan, mut prepared) = run.planned().unwrap();
    before();
    let old = run.core.lock().unwrap().entries[&run.id].meta.state;
    plan.stop_point = stop_point(&plan, Some(old));
    if let Some(read) = &mut plan.stop_point {
        after(read);
    }
    let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
    line(run, moved)
}

#[test]
fn a_moved_writer_reads_where_it_stood_and_that_it_still_ran() {
    let run = writer("runs");
    let moved = serve(&run.core, None, &run.id, Some("plan".into()), None);
    let line = line(&run, moved);
    for part in [HAS_GIT, "  > ?? new.txt", STILL_RAN] {
        assert!(line.contains(part), "no {part:?}: {line}");
    }
}

/// A newer core line cancels an older one that waits, but not the stop point. The words of the line do not decide this.
#[test]
fn a_later_core_line_does_not_cancel_the_stop_point() {
    let run = writer("later");
    let moved = serve(&run.core, None, &run.id, Some("plan".into()), None);
    let Reply::Started { session, .. } = moved.unwrap() else {
        panic!("not moved")
    };
    let mut s = run.core.lock().unwrap();
    let waiting = |s: &mut Sessions| -> Vec<String> {
        let rows = s.session_of(&session.id).unwrap().send_queue;
        let rows = rows.into_iter().filter(|r| r.status == "queued");
        rows.map(|r| r.content).collect()
    };
    let first = waiting(&mut s);
    assert!(first.len() == 1 && first[0].contains(HAS_GIT), "{first:?}");
    for line in [format!("One. {HAS_GIT}"), "Two.".into()] {
        s.core_line(&session.id, line).unwrap();
    }
    assert_eq!(waiting(&mut s), [first[0].as_str(), "Two."]);
}

#[test]
fn a_writer_that_was_stopped_before_the_read_has_no_warning() {
    let run = writer("stopped");
    let stop = || stop_prior_seat(&mut run.core.lock().unwrap(), &run.id, true).unwrap();
    let line = moved(&run, stop, |_| ());
    assert!(
        line.contains(HAS_GIT) && !line.contains("still ran"),
        "{line}"
    );
}

#[test]
fn an_unknown_state_of_the_old_worker_has_the_warning() {
    let run = writer("unknown");
    let (plan, _launch) = run.planned().unwrap();
    assert!(stop_point(&plan, None).unwrap().text.contains(STILL_RAN));
}

#[test]
fn a_block_of_another_task_or_folder_is_left_out() {
    for (tag, change) in [
        ("task", (|p| p.task = "t99".into()) as fn(&mut StopPoint)),
        ("folder", |p| p.folder = Some("/elsewhere".into())),
    ] {
        let run = writer(tag);
        let line = moved(&run, || (), change);
        assert_eq!(line.lines().count(), 1, "today's line: {line}");
    }
}

#[test]
fn a_seat_moves_also_when_git_is_broken_or_slow() {
    // Git waits for the pipe as long as nobody writes into it.
    for (tag, bad) in [("broken", "["), ("slow", "[include]\n\tpath = pipe\n")] {
        let run = writer(tag);
        let dir = run.place().join(".git");
        let path = std::ffi::CString::new(dir.join("pipe").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let config = dir.join("config");
        let was = std::fs::read_to_string(&config).unwrap();
        let start = std::cell::Cell::new(std::time::Instant::now());
        // The plan refuses such a folder itself, so git goes bad after it.
        let spoil = || {
            std::fs::write(&config, format!("{was}{bad}")).unwrap();
            start.set(std::time::Instant::now());
        };
        let line = moved(&run, spoil, |_| {
            assert!(start.get().elapsed() < LIMIT * 2, "{tag}: over the limit");
            std::fs::write(&config, &was).unwrap();
        });
        assert!(line.contains(NO_GIT), "{tag}: {line}");
    }
}

#[test]
fn a_reviewer_that_moves_gets_no_block() {
    let run = Run::new("stop-reviewer", "Reviewer", "code");
    let (plan, _launch) = run.planned().unwrap();
    assert!(stop_point(&plan, None).is_none());
}
