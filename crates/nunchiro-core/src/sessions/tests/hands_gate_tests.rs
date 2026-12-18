//! The stop floor. Once a stop, a revoke or the end of a lease holds, the helper gets nothing that was made before it,
//! and a chat hears nothing that the helper saw after it. Each test looks at what the helper receives.
use super::*;
use std::os::unix::fs::PermissionsExt;

/// A helper newer than every floor.
const NEWEST: u32 = u32::MAX;

/// A helper that is attached and takes a job only when the test says so.
struct Desk {
    f: Fixture,
    b: Arc<broker::Broker>,
}

impl Desk {
    fn new(tag: &str) -> Self {
        let f = Fixture::new(tag);
        let b = broker::for_home(&f.home.0);
        let desk = Self { f, b };
        desk.poll(1);
        desk
    }

    fn poll(&self, ms: u64) -> Option<broker::HandsJob> {
        let wait = Duration::from_millis(ms);
        self.b.next_with_protocol(None, vec![], Some(NEWEST), wait)
    }

    fn waits(&self) {
        assert!(
            self.b
                .wait_for_queued_job_for_test(1, Duration::from_secs(5))
        );
    }

    /// The helper takes the check ahead of an action and finds the `Send` button.
    fn answer_check(&self) {
        self.waits();
        // Control jobs carry no id and need no answer.
        let job = std::iter::repeat_with(|| self.poll(1_000).expect("the check"))
            .find(|job| job.id != 0)
            .unwrap();
        assert_eq!(job.args["precheck"], json!(true), "{job:?}");
        self.b.done(job.id, Ok(send_facts())).unwrap();
    }

    /// Every job for an app that the helper still gets, by its name. Each is answered.
    fn rest(&self) -> Vec<String> {
        let mut got = Vec::new();
        while let Some(job) = self.poll(60) {
            if job.id == 0 {
                continue;
            }
            self.b.done(job.id, Ok(json!({ "ok": true }))).unwrap();
            got.push(name(&job));
        }
        got
    }

    /// `two` has the other app.
    fn lend_other(&self) -> String {
        let leases = lease::for_home(&self.f.home.0);
        let now = queue::now_ms();
        leases
            .grant("two", OTHER_APP, "APPLE", now)
            .unwrap()
            .lease_id
    }

    fn mode(&self, mode: u32) {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&self.f.home.0, mode).unwrap();
    }

    fn revoke(&self, lease_id: &str) -> Result<HandsReply, String> {
        let lease_id = Some(lease_id.to_string());
        self.f.owner(HandsReq::LeaseRevoke {
            lease_id,
            session_id: None,
            bundle_id: None,
        })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // The folder must be writable again to be removed.
        let _ = std::fs::set_permissions(&self.f.home.0, std::fs::Permissions::from_mode(0o700));
    }
}

fn name(job: &broker::HandsJob) -> String {
    let verb = job.args["verb"]["verb"].as_str().unwrap_or(&job.op);
    match job.args["precheck"] == json!(true) {
        true => format!("check of {verb}"),
        false => verb.to_string(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Apps,
    Windows,
    Snapshot,
    Screenshot,
    /// The look at the button ahead of a press.
    Check,
    /// An action nobody has to say Yes to.
    Scroll,
    /// The press of a card, after the owner's Yes.
    PressAfterYes,
}

const JOBS: [Job; 7] = [
    Job::Apps,
    Job::Windows,
    Job::Snapshot,
    Job::Screenshot,
    Job::Check,
    Job::Scroll,
    Job::PressAfterYes,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    /// No rule: the job must arrive, or the other cells prove nothing.
    Nothing,
    /// The owner revoked the lease.
    Revoked,
    /// The lease's time is over.
    LeaseOver,
    /// The helper started again without its hotkey.
    HelperRestart,
    /// The owner stopped everything.
    StopEverything,
    /// The owner revoked another chat's lease, and that stop could not be written to disk.
    StopNotSaved,
}

const RULES: [Rule; 6] = [
    Rule::Nothing,
    Rule::Revoked,
    Rule::LeaseOver,
    Rule::HelperRestart,
    Rule::StopEverything,
    Rule::StopNotSaved,
];

/// Why a cell is not a breach. Every other cell must hold.
fn exempt(job: Job, rule: Rule, before: bool) -> Option<&'static str> {
    match (job, rule, before) {
        (Job::PressAfterYes, _, false) => Some(
            "a Yes after the rule is the owner's new decision; `hands_steer_tests` holds what a late Yes may do",
        ),
        (Job::PressAfterYes, Rule::LeaseOver, _) => Some(
            "after the owner's Yes the op that was set aside counts, not the lease's time (ADR 0007, decision 3)",
        ),
        _ => None,
    }
}

fn request(job: Job) -> HandsReq {
    let window = || "Draft".to_string();
    let (target, snapshot_id, verb) = match job {
        Job::Apps => (None, None, HandVerb::Apps),
        Job::Windows => (Some(APP), None, HandVerb::Windows { app: APP.into() }),
        Job::Snapshot => {
            let verb = HandVerb::Snapshot {
                window: window(),
                tree: false,
            };
            (Some(APP), None, verb)
        }
        Job::Screenshot => (Some(APP), None, HandVerb::Screenshot { window: window() }),
        Job::Check | Job::PressAfterYes => {
            (Some(APP), Some("snap-1"), HandVerb::Press { index: 2 })
        }
        Job::Scroll => (Some(APP), Some("snap-1"), HandVerb::Scroll { down: true }),
    };
    HandsReq::Verb {
        target: target.map(Into::into),
        snapshot_id: snapshot_id.map(Into::into),
        verb,
    }
}

/// What the restarted helper's first poll does before it takes a job (`hands::handle_helper_next`).
fn helper_restarts(home: &Path) {
    if lease::for_home(home)
        .handle_passive_unarmed_poll()
        .is_some()
    {
        step::revoke_all(home);
    }
    let _ = broker::for_home(home).abort_queued_mutating_jobs();
}

/// The rule begins to hold. `lease_id` is the lease of chat `one`.
fn begin(desk: &Desk, rule: Rule, lease_id: &str) {
    match rule {
        Rule::Nothing => {}
        Rule::Revoked => drop(desk.revoke(lease_id).unwrap()),
        Rule::LeaseOver => desk.f.lease_ran_out(),
        Rule::HelperRestart => helper_restarts(&desk.f.home.0),
        Rule::StopEverything => {
            let stop = HandsReq::KillSwitch { reason: None };
            desk.f.owner(stop).unwrap();
        }
        Rule::StopNotSaved => {
            let other = desk.lend_other();
            desk.mode(0o500);
            // What the owner hears of it is in `a_stop_that_is_not_saved_is_told_and_shuts_hands_until_it_is_saved`.
            let _ = desk.revoke(&other);
        }
    }
}

/// The job waits for the helper when the rule begins. Returns what the helper got after that.
fn before(desk: &Desk, job: Job, rule: Rule, lease_id: &str) -> Vec<String> {
    let f = &desk.f;
    std::thread::scope(|s| {
        let asked = match job {
            Job::PressAfterYes => {
                // The card first: the check finds `Send`, which needs the owner's Yes.
                let card = s.spawn(|| f.card("one"));
                desk.answer_check();
                let card = card.join().unwrap();
                let run = s.spawn(move || drop(yes_and_run(&f.bridge("one"), &card)));
                // A Yes looks at the button once more, then presses.
                desk.answer_check();
                run
            }
            _ => s.spawn(|| drop(f.ask("one", request(job)))),
        };
        desk.waits();
        begin(desk, rule, lease_id);
        let got = desk.rest();
        // What the chat is told is not judged here: a job that never left has nothing to tell.
        asked.join().unwrap();
        got
    })
}

/// The job is asked for when the rule already holds.
fn after(desk: &Desk, job: Job, rule: Rule, lease_id: &str) -> Vec<String> {
    begin(desk, rule, lease_id);
    std::thread::scope(|s| {
        let asked = s.spawn(|| desk.f.ask("one", request(job)));
        let mut got = Vec::new();
        while !asked.is_finished() {
            got.extend(desk.rest());
        }
        got
    })
}

#[test]
fn no_job_reaches_the_helper_once_its_lease_is_over_or_a_stop_holds() {
    let mut breaches = Vec::new();
    for (job, rule, is_before) in JOBS
        .iter()
        .flat_map(|j| RULES.iter().map(move |r| (*j, *r)))
        .flat_map(|(j, r)| [(j, r, true), (j, r, false)])
    {
        if exempt(job, rule, is_before).is_some() {
            continue;
        }
        let when = if is_before { "before" } else { "after" };
        // Shown only when the test fails: the cell that was running.
        eprintln!("cell {job:?} / {rule:?} / {when}");
        let desk = Desk::new(&format!("floor-{job:?}-{rule:?}-{when}"));
        let mut lease_id = desk.f.lease("one");
        if job == Job::Screenshot {
            // A picture shows the text of the window, so its lease is one that may read it.
            let leases = lease::for_home(&desk.f.home.0);
            let terms = lease::Terms {
                read_text: true,
                ..lease::Terms::default()
            };
            let lease = leases.replace("one", APP, "APPLE", &terms, queue::now_ms());
            lease_id = lease.unwrap().0.lease_id;
        }
        let got = match is_before {
            true => before(&desk, job, rule, &lease_id),
            false => after(&desk, job, rule, &lease_id),
        };
        let arrived = !got.is_empty();
        // Without a rule the job must arrive.
        if arrived != (rule == Rule::Nothing) {
            breaches.push(format!(
                "{job:?} / {rule:?} / {when}: the helper got {got:?}"
            ));
        }
    }
    assert!(breaches.is_empty(), "\n{}", breaches.join("\n"));
}

/// The owner hears that a stop is not on disk, and nothing of Hands runs until it is: the stop would not outlive this
/// core. A save that works opens the rest again, and the revoked chat stays stopped.
#[test]
fn a_stop_that_is_not_saved_is_told_and_shuts_hands_until_it_is_saved() {
    let desk = Desk::new("floor-not-saved");
    let f = &desk.f;
    let one = f.lease("one");
    desk.lend_other();
    let look_of_two = || {
        let window = "Draft".to_string();
        let verb = HandVerb::Snapshot {
            window,
            tree: false,
        };
        let req = HandsReq::Verb {
            target: Some(OTHER_APP.into()),
            snapshot_id: None,
            verb,
        };
        std::thread::scope(|s| {
            let asked = s.spawn(|| f.ask("two", req));
            let mut got = Vec::new();
            while !asked.is_finished() {
                got.extend(desk.rest());
            }
            (got, asked.join().unwrap())
        })
    };
    assert_eq!(look_of_two().0, ["snapshot"], "two reads its own app");

    desk.mode(0o500);
    let told = desk.revoke(&one);
    let (got, read) = look_of_two();
    let told = told.expect_err("a stop that is not on disk was told as saved");
    assert!(told.contains("not saved"), "{told}");
    assert!(got.is_empty(), "two read a window while nothing may run");
    let read = read.unwrap_err();
    assert!(read.contains("hands_stopped: not saved"), "{read}");
    // A stop of everything that cannot be written ends everything and says so too.
    let stop = f.owner(HandsReq::KillSwitch { reason: None });
    assert!(stop.unwrap_err().contains("not saved"));
    assert!(
        lease::for_home(&f.home.0)
            .list(None, queue::now_ms())
            .is_empty()
    );
    assert!(f.pane_says_stopped());
}

/// A stop of one chat that could not be written is written by a later look, and then only that chat is stopped.
#[test]
fn a_stop_that_is_saved_later_stops_only_its_own_chat() {
    let desk = Desk::new("floor-saved-later");
    let f = &desk.f;
    let one = f.lease("one");
    desk.lend_other();
    desk.mode(0o500);
    desk.revoke(&one).unwrap_err();
    desk.mode(0o700);
    std::thread::sleep(Duration::from_millis(1_100));
    let window = "Draft".to_string();
    let verb = HandVerb::Snapshot {
        window,
        tree: false,
    };
    let req = HandsReq::Verb {
        target: Some(OTHER_APP.into()),
        snapshot_id: None,
        verb,
    };
    let got = std::thread::scope(|s| {
        let asked = s.spawn(|| f.ask("two", req));
        let mut got = Vec::new();
        while !asked.is_finished() {
            got.extend(desk.rest());
        }
        got
    });
    assert_eq!(got, ["snapshot"], "the other chat reads again");
    assert!(hands::latch::covers(&f.home.0, "one", APP));
    assert!(
        !hands::latch::all_stopped(&f.home.0),
        "it was no stop of everything"
    );
}

/// The helper has the question when the lease ends: what it then says about that app reaches no chat.
#[test]
fn a_list_of_apps_names_none_whose_lease_ended_meanwhile() {
    let app = |id: &str| json!({ "bundle_id": id, "team_id": "APPLE", "is_apple_platform": true, "name": id });
    for (end, keeps_other) in [
        ("the owner's revoke", false),
        ("the owner's revoke", true),
        ("the helper's restart", false),
    ] {
        let desk = Desk::new(&format!("floor-apps-{}-{keeps_other}", end.len()));
        let f = &desk.f;
        let lease_id = f.lease("one");
        if keeps_other {
            let leases = lease::for_home(&f.home.0);
            leases
                .grant("one", OTHER_APP, "APPLE", queue::now_ms())
                .unwrap();
        }
        let ask = || {
            let (target, snapshot_id) = (None, None);
            f.ask(
                "one",
                HandsReq::Verb {
                    target,
                    snapshot_id,
                    verb: HandVerb::Apps,
                },
            )
        };
        let told = std::thread::scope(|s| {
            let asked = s.spawn(ask);
            desk.waits();
            let job = desk.poll(1_000).expect("the list of apps");
            match end {
                "the owner's revoke" => drop(desk.revoke(&lease_id).unwrap()),
                _ => helper_restarts(&f.home.0),
            }
            let apps = json!({ "apps": [app(APP), app(OTHER_APP)] });
            desk.b.done(job.id, Ok(apps)).unwrap();
            asked.join().unwrap()
        });
        let text = format!("{told:?}");
        assert!(
            !text.contains(APP),
            "after {end} the chat still heard of the app: {text}"
        );
        assert_eq!(
            text.contains(OTHER_APP),
            keeps_other,
            "the app it still has: {text}"
        );
    }
}
