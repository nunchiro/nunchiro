//! A new Lead takes over from one stored record: whatever the disk holds when the core stops, the role, the tasks and
//! the workers belong together, and nobody's running turn is cut.
use super::turnover::{
    cleanup, name_coordinator, plain_coordinator, plain_session, task, turn_over,
};
use super::*;
use crate::api::SessionState;
use crate::sessions::Sessions;
use crate::team::turnover::{self, How, Turnover};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const ASKED: &str = "starting a new Lead";

/// The two files a takeover writes, as one moment left them.
struct Disk {
    ledger: Value,
    sessions: Value,
}
impl Disk {
    fn read(home: &Path) -> Option<Self> {
        let file = |name: &str| serde_json::from_slice(&fs::read(home.join(name)).ok()?).ok();
        Some(Disk {
            ledger: file("ledger.json")?,
            sessions: file("sessions.json")?,
        })
    }
    fn lead(&self, proj: &Path) -> Option<&str> {
        self.ledger["places"][proj.to_str().unwrap()]["coordinator"].as_str()
    }
    fn task_leads(&self) -> Vec<&str> {
        let tasks = self.ledger["tasks"].as_array().unwrap();
        tasks.iter().filter_map(|t| t["lead"].as_str()).collect()
    }
    fn parent(&self, id: &str) -> Option<&str> {
        let rows = self.sessions["sessions"].as_array().unwrap();
        rows.iter().find(|r| r["id"] == id)?["parent"].as_str()
    }
    /// A core that starts on these files, after its first pass.
    fn restarted<T>(&self, look: impl FnOnce(&mut Sessions, &Path) -> T) -> T {
        let home = home();
        for (name, value) in [
            ("ledger.json", &self.ledger),
            ("sessions.json", &self.sessions),
        ] {
            fs::write(home.join(name), serde_json::to_vec(value).unwrap()).unwrap();
        }
        let mut core = Sessions::open(&home).unwrap();
        core.tick().unwrap();
        let out = look(&mut core, &home);
        let _ = core.stop();
        drop(core);
        let _ = fs::remove_dir_all(home);
        out
    }
}

/// Runs `body` and gives every state of the two files that a reader saw meanwhile, in order.
fn watched<T>(home: &Path, body: impl FnOnce() -> T) -> (T, Vec<Disk>) {
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let seen = s.spawn(|| {
            let mut last = (vec![], vec![]);
            let mut all = vec![];
            while !stop.load(Ordering::Relaxed) {
                let raw = |name: &str| fs::read(home.join(name)).unwrap_or_default();
                let now = (raw("ledger.json"), raw("sessions.json"));
                if now != last {
                    if let (Ok(ledger), Ok(sessions)) = (
                        serde_json::from_slice(&now.0),
                        serde_json::from_slice(&now.1),
                    ) {
                        all.push(Disk { ledger, sessions });
                    }
                    last = now;
                }
                std::thread::sleep(Duration::from_micros(100));
            }
            all
        });
        let out = {
            let _stop = Stop(&stop);
            body()
        };
        (out, seen.join().unwrap())
    })
}

/// A Lead session the user named, one open task, and `workers` running workers it started.
struct Place {
    home: PathBuf,
    proj: PathBuf,
    log: PathBuf,
    reg: Mutex<Sessions>,
    bot: String,
}
impl Place {
    fn new() -> Self {
        let (home, proj) = (home(), self::home());
        let (bot, log) = fake_lead(&home, &proj, ", \"held\"");
        let reg = Mutex::new(Sessions::open(&home).unwrap());
        Place {
            home,
            proj,
            log,
            reg,
            bot,
        }
    }
    fn task(&self, lead: &str, title: &str) -> crate::ledger::Task {
        task(&self.home, &self.proj, lead, title)
    }
    fn lead_of(&self, id: &str) -> Option<String> {
        let all = crate::ledger::Ledger::open(&self.home).list().unwrap();
        all.into_iter().find(|t| t.id == id).unwrap().lead
    }
    fn coordinator(&self) -> Option<String> {
        crate::ledger::Ledger::open(&self.home).coordinator(&self.proj)
    }
    fn workers(&self, parent: &str, count: usize) -> Vec<String> {
        let ids: Vec<String> = (0..count)
            .map(|n| plain_session(&self.reg, &self.proj, &format!("Builder {n}")))
            .collect();
        for id in &ids {
            self.reg.lock().unwrap().seat_parent(id, parent).unwrap();
        }
        until("the lead heard its workers", || {
            self.reg.lock().unwrap().seat_idle(parent)
        });
        ids
    }
    /// The takeover, with every state of the disk it went through from the new Lead's write on.
    fn taken_over(&self, open: &str) -> (String, Vec<Disk>) {
        let (fresh, disks) = watched(&self.home, || {
            turn_over(
                &self.reg,
                &self.log,
                How::Now,
                ASKED,
                &format!("{open}\n"),
                &self.proj,
            )
        });
        let new = fresh.unwrap().expect("took over").session.id;
        let after = disks
            .into_iter()
            .skip_while(|d| d.lead(&self.proj) != Some(new.as_str()))
            .collect();
        (new, after)
    }
    /// A failed check, then a turn of `lead` that runs until `release`.
    fn busy_after_a_failed_check(&self, lead: &str) {
        let out = turn_over(
            &self.reg,
            &self.log,
            How::Now,
            ASKED,
            "nothing\n",
            &self.proj,
        );
        assert!(out.unwrap().is_none());
        assert!(matches!(
            turnover::shown(&self.home, lead),
            Some(Turnover::Failed { .. })
        ));
        until("the ask's turn ended", || {
            self.reg.lock().unwrap().seat_idle(lead)
        });
        let more = "read handoff.md once more".to_string();
        self.reg.lock().unwrap().prompt_as_user(lead, more).unwrap();
        until("the next turn runs", || self.working(lead));
    }
    fn working(&self, id: &str) -> bool {
        self.reg.lock().unwrap().queue.attention(id).working
    }
    fn release(&self) {
        fs::write(self.log.with_extension("log.go"), "").unwrap();
    }
    fn state(&self, id: &str) -> SessionState {
        self.reg.lock().unwrap().session_of(id).unwrap().state
    }
    fn end(self) {
        cleanup(self.reg, self.home, self.proj);
    }
}

/// The user's own choice of the place's Lead, as the window sends it.
fn choose(reg: &Mutex<Sessions>, proj: &Path, id: &str) {
    crate::ledger::dispatch(
        reg,
        None,
        crate::api::Request::Task {
            operation: "coordinator".into(),
            id: None,
            text: id.into(),
            accept: vec![],
            project: Some(proj.to_path_buf()),
            path: None,
            session: None,
            cites: None,
            all: false,
            level: None,
            who: None,
            due: None,
            effort: None,
            package: None,
            why: None,
            explain: None,
            account: None,
            after: vec![],
            item: None,
        },
    )
    .unwrap();
}

/// The new Lead and its tasks are one write: no state of the disk names a Lead whose tasks name another one.
#[test]
fn the_role_and_the_tasks_move_in_one_write() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        let open = p.task(&old, "the 100 ms check");
        let (new, disks) = p.taken_over(&open.id);
        for disk in &disks {
            assert_eq!(
                disk.task_leads(),
                [new.as_str()],
                "the disk names {new} as Lead, and its task names another"
            );
        }
    });
    p.end();
}

/// The core stops directly after the new Lead is stored: the next start brings the workers to it.
#[test]
fn a_stop_after_the_role_moved_strands_no_worker() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        let open = p.task(&old, "the 100 ms check");
        let worker = p.workers(&old, 1).remove(0);
        let (new, disks) = p.taken_over(&open.id);
        let first = disks
            .iter()
            .find(|d| d.task_leads() == [new.as_str()])
            .unwrap();
        let parent = first.restarted(|core, _| core.session_of(&worker).unwrap().parent);
        assert_eq!(parent, Some(new), "the worker reports to the old session");
    });
    p.end();
}

/// The workers move in one save: a stop never leaves some with the new Lead and some with the old session.
#[test]
fn the_workers_move_in_one_save() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        let open = p.task(&old, "the 100 ms check");
        let workers = p.workers(&old, 3);
        let (new, disks) = p.taken_over(&open.id);
        for disk in &disks {
            let moved = workers
                .iter()
                .filter(|w| disk.parent(w) == Some(new.as_str()))
                .count();
            assert!(
                moved == 0 || moved == workers.len(),
                "{moved} of {} workers moved",
                workers.len()
            );
        }
        let last = disks.last().unwrap();
        assert!(workers.iter().all(|w| last.parent(w) == Some(new.as_str())));
    });
    p.end();
}

/// Past the wait the old session stays open and its turn goes on; the new Lead leads already.
#[test]
fn a_running_turn_of_the_old_lead_is_not_cut() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        p.task(&old, "the 100 ms check");
        p.busy_after_a_failed_check(&old);
        let fresh = turnover::run(&p.reg, &p.proj, How::Anyway, Duration::from_secs(1)).unwrap();
        assert_eq!(p.state(&old), SessionState::Running, "the turn was cut");
        assert!(p.working(&old), "the turn was cut");
        assert_eq!(p.coordinator(), fresh.map(|f| f.session.id));
        p.release();
    });
    p.end();
}

/// A Lead session that is a bot's seat takes over as before, also when the user named it: past the wait the old seat
/// ends, and the bot's new seat has the role, the task and the worker.
#[test]
fn a_named_bots_seat_takes_over_as_before() {
    let p = Place::new();
    let helper = Teammate {
        kind: AgentKind::Acp,
        agent: Some("fake".into()),
        ..mate("Helper", Some(p.proj.clone()))
    };
    let all = Team::open(&p.home).save(None, helper).unwrap();
    let bot = all.into_iter().find(|t| t.name == "Helper").unwrap().id;
    // No other Lead stands by.
    Team::open(&p.home).remove(&p.bot).unwrap();
    ticking(&p.reg, || {
        let old = open_seat(&p.reg, &bot, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            p.reg.lock().unwrap().seat_idle(&old)
        });
        name_coordinator(&p.home, &p.proj, &old);
        let open = p.task(&old, "the 100 ms check");
        let worker = p.workers(&old, 1).remove(0);
        p.busy_after_a_failed_check(&old);
        let fresh = turnover::run(&p.reg, &p.proj, How::Anyway, Duration::from_secs(1)).unwrap();
        let new = Some(fresh.expect("took over").session.id);
        assert_eq!(p.state(&old), SessionState::Closed);
        assert_eq!(p.reg.lock().unwrap().seat_of(&bot), new);
        let parent = p.reg.lock().unwrap().session_of(&worker).unwrap().parent;
        assert_eq!(
            [p.coordinator(), p.lead_of(&open.id), parent],
            [&new; 3].map(Clone::clone)
        );
    });
    p.end();
}

/// The user names the old Lead again while the takeover waits for the end of its turn: it leads, so it stays open.
#[test]
fn the_old_lead_chosen_again_stays_open() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        let open = p.task(&old, "the 100 ms check");
        p.busy_after_a_failed_check(&old);
        std::thread::scope(|s| {
            let run = s.spawn(|| {
                turnover::run(&p.reg, &p.proj, How::Anyway, Duration::from_secs(30)).map(|_| ())
            });
            until("the new session leads", || {
                p.coordinator().is_some_and(|c| c != old)
            });
            choose(&p.reg, &p.proj, &old);
            p.release();
            let _ = run.join().unwrap();
        });
        assert_eq!(p.coordinator(), Some(old.clone()), "the choice was undone");
        assert_eq!(p.state(&old), SessionState::Running);
        assert_eq!(p.lead_of(&open.id), Some(old));
    });
    p.end();
}

/// A third Lead, chosen before the workers followed the second: they follow to the third.
#[test]
fn workers_on_their_way_follow_a_third_lead() {
    let p = Place::new();
    let [old, second, third, worker] = ticking(&p.reg, || {
        ["Old", "Second", "Third", "Builder"].map(|name| plain_session(&p.reg, &p.proj, name))
    });
    let mut core = p.reg.lock().unwrap();
    core.seat_parent(&worker, &old).unwrap();
    name_coordinator(&p.home, &p.proj, &second);
    let _ = core.stop();
    let mut disk = Disk::read(&p.home).unwrap();
    disk.ledger["places"][p.proj.to_str().unwrap()]["handed"] =
        json!({"from": [old], "to": second, "workers": [worker]});
    fs::write(
        p.home.join("ledger.json"),
        serde_json::to_vec(&disk.ledger).unwrap(),
    )
    .unwrap();
    *core = Sessions::open(&p.home).unwrap();
    drop(core);
    choose(&p.reg, &p.proj, &third);
    let mut core = p.reg.lock().unwrap();
    core.tick().unwrap();
    let parent = core.session_of(&worker).unwrap().parent;
    drop(core);
    assert_eq!(parent, Some(third));
    p.end();
}

/// A task the user gave to a bot is not the old Lead's: a takeover leaves it with the bot, and so does a restart.
#[test]
fn a_bots_task_stays_with_the_bot() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        let own = p.task(&old, "the 100 ms check");
        let given = p.task(&p.bot, "Japanese and Korean");
        let (new, disks) = p.taken_over(&format!("{} {}", own.id, given.id));
        assert_eq!(p.lead_of(&own.id), Some(new));
        assert_eq!(p.lead_of(&given.id), Some(p.bot.clone()), "taken over");
        let kept = disks.last().unwrap().restarted(|_, home| {
            let all = crate::ledger::Ledger::open(home).list().unwrap();
            all.into_iter().find(|t| t.id == given.id).unwrap().lead
        });
        assert_eq!(kept, Some(p.bot.clone()), "after a restart");
    });
    p.end();
}

/// A request that named its Lead before two changes of the Lead still brings its task to the present one; a session
/// that leads again keeps what names it.
#[test]
fn a_late_task_goes_to_the_present_lead() {
    let p = Place::new();
    let [a, b, c] = ticking(&p.reg, || {
        ["A", "B", "C"].map(|name| plain_session(&p.reg, &p.proj, name))
    });
    for id in [&a, &b, &c] {
        choose(&p.reg, &p.proj, id);
    }
    let late = p.task(&a, "the 100 ms check");
    assert_eq!(p.lead_of(&late.id), Some(c));
    choose(&p.reg, &p.proj, &a);
    let own = p.task(&a, "Japanese and Korean");
    let late = p.task(&b, "the search index");
    assert_eq!(
        [p.lead_of(&own.id), p.lead_of(&late.id)],
        [Some(a.clone()), Some(a)]
    );
    p.end();
}

/// The write of the role can report an error after the file was replaced: the new session leads then, so it stays
/// open. A session that did not get the role is closed. While nobody can read who leads, nothing is.
#[test]
fn what_the_file_says_decides_after_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let p = Place::new();
    let [old, new, late, worker] = ticking(&p.reg, || {
        ["Old", "New", "Late", "Builder"].map(|name| plain_session(&p.reg, &p.proj, name))
    });
    name_coordinator(&p.home, &p.proj, &old);
    let open = p.task(&old, "the 100 ms check");
    p.reg.lock().unwrap().seat_parent(&worker, &old).unwrap();
    let take = |from: &str, to: &str| p.reg.lock().unwrap().take_role(&p.proj, from, to);
    // The folder cannot be opened to make the replaced file safe.
    fs::set_permissions(&p.home, fs::Permissions::from_mode(0o300)).unwrap();
    let taken = take(&old, &new);
    fs::set_permissions(&p.home, fs::Permissions::from_mode(0o700)).unwrap();
    taken.unwrap();
    assert_eq!(
        [p.coordinator(), p.lead_of(&open.id)],
        [Some(new.clone()), Some(new.clone())]
    );
    assert_eq!(p.state(&new), SessionState::Running);
    p.reg.lock().unwrap().tick().unwrap();
    let parent = p.reg.lock().unwrap().session_of(&worker).unwrap().parent;
    assert_eq!(parent, Some(new.clone()));
    // Unreadable: nobody knows who leads.
    let good = fs::read(p.home.join("ledger.json")).unwrap();
    fs::write(p.home.join("ledger.json"), "{").unwrap();
    take(&new, &late).unwrap_err();
    assert_eq!(p.state(&late), SessionState::Running);
    fs::write(p.home.join("ledger.json"), good).unwrap();
    // The old one led no more when the new one asked.
    take(&old, &late).unwrap_err();
    assert_eq!(p.state(&late), SessionState::Closed);
    assert_eq!(p.coordinator(), Some(new));
    p.end();
}

/// The new Lead reads the old one's note, so what that one read from outside marks it too.
#[test]
fn the_new_lead_takes_over_the_outside_mark() {
    let p = Place::new();
    ticking(&p.reg, || {
        let old = plain_coordinator(&p.reg, &p.home, &p.proj);
        let open = p.task(&old, "the 100 ms check");
        mark_outside(&p.home, &old, Source::Web).unwrap();
        let (new, _) = p.taken_over(&open.id);
        assert_eq!(outside(&p.home, &[new]), Some(Source::Web));
    });
    p.end();
}

/// A Lead and its worker, the session that takes over, and one that the worker started.
fn with_a_worker(p: &Place) -> [String; 4] {
    let all = ticking(&p.reg, || {
        ["Old", "Builder", "New", "Helper"].map(|name| plain_session(&p.reg, &p.proj, name))
    });
    name_coordinator(&p.home, &p.proj, &all[0]);
    let mut core = p.reg.lock().unwrap();
    core.seat_parent(&all[1], &all[0]).unwrap();
    core.seat_parent(&all[3], &all[1]).unwrap();
    drop(core);
    all
}
/// The end of the takeover: something still belongs to `old`, so it stays open.
fn stays(p: &Place, old: &str, new: &str) {
    let wait = Duration::from_secs(2);
    ticking(&p.reg, || {
        turnover::end_when_idle(&p.reg, old, Some((&p.proj, new)), wait).unwrap()
    });
    assert_eq!(p.state(old), SessionState::Running, "closed over a worker");
}
/// `worker` did not follow, so `old` stays open and hears it.
fn stays_with(p: &Place, old: &str, new: &str, worker: &str) {
    stays(p, old, new);
    let parent = p.reg.lock().unwrap().session_of(worker).unwrap().parent;
    assert_eq!(parent.as_deref(), Some(old));
}

/// The user names the new session before it takes the role: that choice lists no workers.
#[test]
fn the_new_session_named_before_it_takes_over() {
    let p = Place::new();
    let [old, worker, new, _] = with_a_worker(&p);
    choose(&p.reg, &p.proj, &new);
    let taken = p.reg.lock().unwrap().take_role(&p.proj, &old, &new);
    taken.unwrap();
    stays_with(&p, &old, &new, &worker);
    p.end();
}

/// The user wants no Lead before the workers followed: there is nobody to follow to.
#[test]
fn no_lead_before_the_workers_followed() {
    let p = Place::new();
    Team::open(&p.home).remove(&p.bot).unwrap();
    let [old, worker, new, _] = with_a_worker(&p);
    let taken = p.reg.lock().unwrap().take_role(&p.proj, &old, &new);
    taken.unwrap();
    choose(&p.reg, &p.proj, "");
    stays_with(&p, &old, &new, &worker);
    p.end();
}

/// As above, and the place falls back to a bot that has no open seat.
#[test]
fn a_bot_without_a_seat_before_the_workers_followed() {
    let p = Place::new();
    let [old, worker, new, _] = with_a_worker(&p);
    let taken = p.reg.lock().unwrap().take_role(&p.proj, &old, &new);
    taken.unwrap();
    choose(&p.reg, &p.proj, "");
    stays_with(&p, &old, &new, &worker);
    p.end();
}

/// The user chooses a session that a listed worker started: the worker is above the Lead and stays.
#[test]
fn a_child_of_a_worker_chosen_before_the_workers_followed() {
    let p = Place::new();
    let [old, worker, new, child] = with_a_worker(&p);
    let taken = p.reg.lock().unwrap().take_role(&p.proj, &old, &new);
    taken.unwrap();
    choose(&p.reg, &p.proj, &child);
    stays_with(&p, &old, &new, &worker);
    p.end();
}

/// The role went to `new`, then the user wanted no Lead: the worker stays with `old` (its list is empty).
fn left_behind(p: &Place) -> [String; 4] {
    Team::open(&p.home).remove(&p.bot).unwrap();
    let all = with_a_worker(p);
    let taken = p.reg.lock().unwrap().take_role(&p.proj, &all[0], &all[2]);
    taken.unwrap();
    choose(&p.reg, &p.proj, "");
    p.reg.lock().unwrap().tick().unwrap();
    ticking(&p.reg, || {
        until("the old Lead read the first line", || {
            p.reg.lock().unwrap().seat_idle(&all[0])
        })
    });
    all
}
/// The agent of `id` ends by itself.
fn dies(p: &Place, id: &str) {
    let pid = p.reg.lock().unwrap().agent_pid(id).unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
}
/// `lead` got the last line of the worker, or has it waiting.
fn heard_the_end(p: &Place, lead: &str) -> bool {
    let row = p.reg.lock().unwrap().session_of(lead).unwrap();
    let mut sent = row.send_log.iter().chain(&row.send_queue);
    sent.any(|s| s.content.starts_with("worker Builder") && !s.content.contains("ended a turn"))
}

/// A worker that stays works on for a while: its end finds the old session open.
#[test]
fn a_worker_that_stays_ends_later() {
    let p = Place::new();
    let [old, worker, new, _] = left_behind(&p);
    ticking(&p.reg, || {
        let wait = Duration::from_secs(5);
        std::thread::scope(|s| {
            s.spawn(|| turnover::end_when_idle(&p.reg, &old, Some((&p.proj, &new)), wait));
            std::thread::sleep(Duration::from_millis(500));
            dies(&p, &worker);
            until("the old Lead heard the end", || heard_the_end(&p, &old));
        })
    });
    assert_eq!(p.state(&old), SessionState::Running);
    p.end();
}

/// A request saw the end of the worker, and no tick told it yet: the old session does not close before the line.
#[test]
fn an_end_not_told_yet_comes_before_the_close() {
    let p = Place::new();
    let [old, worker, new, _] = left_behind(&p);
    dies(&p, &worker);
    until("a request saw the end", || {
        let list = crate::api::Request::Session(crate::api::SessionReq::List);
        p.reg.lock().unwrap().handle(list).unwrap();
        p.state(&worker) != SessionState::Running
    });
    assert!(!heard_the_end(&p, &old));
    turnover::end_when_idle(&p.reg, &old, Some((&p.proj, &new)), Duration::ZERO).unwrap();
    assert!(heard_the_end(&p, &old));
    assert_eq!(p.state(&old), SessionState::Running);
    p.end();
}

/// The user resumes an ended worker of the old Lead: the new row names it as parent and has no right
/// (`grants.parents`).
#[test]
fn a_worker_resumed_after_the_takeover() {
    let p = Place::new();
    let [old, _, new, resumed] = with_a_worker(&p);
    let mut core = p.reg.lock().unwrap();
    core.take_role(&p.proj, &old, &new).unwrap();
    core.tick().unwrap();
    core.seat_parent(&resumed, &old).unwrap();
    core.grants.parents.remove(&resumed);
    drop(core);
    stays_with(&p, &old, &new, &resumed);
    p.end();
}

/// A worker on another Mac has no row here.
#[test]
fn a_worker_on_another_mac() {
    let p = Place::new();
    let [old, _, new, _] = with_a_worker(&p);
    let mut core = p.reg.lock().unwrap();
    core.take_role(&p.proj, &old, &new).unwrap();
    let child = crate::machines::Child {
        parent: old.clone(),
        project: p.proj.clone(),
    };
    let key = ("mbp".into(), "w1".into());
    core.remote.children.insert(key, child);
    drop(core);
    stays(&p, &old, &new);
    p.end();
}
