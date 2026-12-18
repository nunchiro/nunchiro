//! The job table of the gate. Every job the helper can run has a row here, made under the authority its caller in the
//! core gives it. No row reaches the helper once a rule holds, or the cell has a written reason.
use super::*;
use crate::hands::broker::{self, Broker};
use nunchiro_safety::outward::{OutwardFacts, OutwardSink, OutwardTarget, decide_outward};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const APP: &str = "com.apple.TextEdit";
/// A helper newer than every floor.
const NEWEST: u32 = u32::MAX;

/// Under what a row's job is made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    Owner,
    Reach,
    View,
    Lease,
    AnyLease,
    /// A held op that nobody said Yes to.
    Op,
    /// A held op after the owner's Yes.
    YesOp,
    Asks,
    Yes,
}

struct Row {
    name: String,
    op: &'static str,
    args: Value,
    who: Who,
}

fn rows() -> Vec<Row> {
    let verb = |verb: HandVerb, check: bool, who: Who| {
        let args = json!({ "verb": verb, "precheck": check });
        let name = args["verb"]["verb"].as_str().unwrap().to_string();
        let name = match (check, who) {
            (true, _) => format!("check of {name}"),
            (false, Who::YesOp) => format!("{name} after a Yes"),
            (false, _) => name,
        };
        Row {
            name,
            op: "hands_verb",
            args,
            who,
        }
    };
    let job = |op: &'static str, who: Who| Row {
        name: format!("{op} for {who:?}"),
        op,
        args: json!({}),
        who,
    };
    let window = || "Draft".to_string();
    let press = || HandVerb::Press { index: 0 };
    let (index, text, option) = (0, "x".to_string(), "x".to_string());
    let mut rows = vec![
        // A chat and its apps (`verbs.rs`, `verbs/run.rs`).
        verb(HandVerb::Apps, false, Who::AnyLease),
        verb(HandVerb::Apps, false, Who::Owner),
        verb(HandVerb::Windows { app: APP.into() }, false, Who::Lease),
        verb(
            HandVerb::Snapshot {
                window: window(),
                tree: false,
            },
            false,
            Who::Lease,
        ),
        verb(HandVerb::Screenshot { window: window() }, false, Who::Lease),
        verb(press(), true, Who::Lease),
        verb(press(), false, Who::Op),
        verb(HandVerb::SetValue { index, text }, false, Who::Op),
        verb(HandVerb::Select { index, option }, false, Who::Op),
        verb(
            HandVerb::Menu {
                path: vec!["File".into()],
            },
            false,
            Who::Op,
        ),
        verb(HandVerb::Scroll { down: true }, false, Who::Op),
        verb(press(), true, Who::YesOp),
        verb(press(), false, Who::YesOp),
        // The hotkey and the maker of an app, ahead of a lease (`lease.rs`, `first_use.rs`, `sessions/hands.rs`).
        job("kill_switch_arm", Who::Asks),
        job("kill_switch_arm", Who::Yes),
        job("kill_switch_arm", Who::Lease),
        job("app_identify", Who::Asks),
        job("app_identify", Who::Yes),
        // The owner adds an app in the window (`policy.rs`).
        job("app_identify", Who::Owner),
        job("app_icon", Who::Owner),
        job("apps_running", Who::Owner),
        // The owner looks at an app that a chat has (`hands.rs`, `live.rs`).
        job("witness_pick", Who::View),
        job("live_stream_start", Who::View),
        // Sign-in and saved sign-ins (`signin.rs`, `fill.rs`, `vault.rs`).
        job("sign_in_place", Who::Lease),
        job("sign_in_place", Who::Owner),
        job("sign_in_drain", Who::Owner),
        job("sign_in_form", Who::Lease),
        job("fill_look", Who::Lease),
        job("fill_secret", Who::Op),
        job("fill_secret", Who::YesOp),
    ];
    let vault = [
        "vault_list",
        "vault_unlock",
        "vault_remove",
        "vault_wipe",
        "secret_sheet",
        "secret_sheet_state",
        "code_panel",
    ];
    rows.extend(vault.map(|op| job(op, Who::Owner)));
    // Calendar, Reminders, Notes and Shortcuts (`hands.rs`).
    let reads = [
        "calendar_list",
        "calendar_get",
        "reminders_list",
        "notes_search",
        "notes_read",
        "shortcut_list",
    ];
    rows.extend(reads.map(|op| job(op, Who::Reach)));
    rows.extend(crate::outbox::HELPER_OPS.map(|op| job(op, Who::Reach)));
    rows
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    /// No rule: the job must arrive, or the other cells prove nothing.
    Nothing,
    /// The stop of everything and the end of every lease, without the sweep of the queue that a stop also does: the
    /// gate alone must hold.
    StopEverything,
    /// The helper left its marker, and the core has not taken it in.
    MarkerWaits,
    /// A stop of another chat that could not be written to disk.
    StopNotSaved,
    /// The lease was revoked.
    Revoked,
    /// The lease's time is over.
    LeaseOver,
    /// The helper that polls is one protocol older than the job's floor.
    OlderHelper,
}

const RULES: [Rule; 7] = [
    Rule::Nothing,
    Rule::StopEverything,
    Rule::MarkerWaits,
    Rule::StopNotSaved,
    Rule::Revoked,
    Rule::LeaseOver,
    Rule::OlderHelper,
];

/// Why a cell is not a breach: the job may arrive. Every other cell must hold.
fn exempt(row: &Row, floor: u32, rule: Rule) -> Option<&'static str> {
    let leased = matches!(
        row.who,
        Who::View | Who::Lease | Who::AnyLease | Who::Op | Who::YesOp
    );
    match (rule, row.who) {
        (Rule::Revoked | Rule::LeaseOver, _) if !leased => Some("no lease is behind this job"),
        (Rule::LeaseOver, Who::YesOp) => Some(
            "after the owner's Yes the op that was set aside counts, not the lease's time (ADR 0007, decision 3)",
        ),
        (Rule::StopEverything, Who::Yes) => Some(
            "the owner's Yes on a card after a stop of everything gives that one lease (`latch.rs`); an arm that a \
             stop overtook is dropped by its epoch (`lease::ensure_kill_switch_armed`)",
        ),
        (Rule::OlderHelper, _) if floor == 0 => Some("any helper may read for the bridges"),
        _ => None,
    }
}

struct Desk {
    home: PathBuf,
    b: Arc<Broker>,
    lease_id: String,
}

impl Desk {
    fn new(tag: &str) -> Self {
        let id = crate::store::new_id().unwrap();
        let home = std::env::temp_dir().join(format!("nch-gate-{tag}-{}", &id[..8]));
        std::fs::create_dir_all(&home).unwrap();
        let leases = lease::for_home(&home);
        leases.set_kill_switch_ready(true);
        let now = crate::queue::now_ms();
        let lease_id = leases.grant("one", APP, "APPLE", now).unwrap().lease_id;
        let b = broker::for_home(&home);
        let desk = Self { home, b, lease_id };
        desk.poll(NEWEST, 1);
        desk
    }

    fn poll(&self, protocol: u32, ms: u64) -> Option<broker::HandsJob> {
        let wait = Duration::from_millis(ms);
        self.b
            .next_with_protocol(None, vec![], Some(protocol), wait)
    }

    /// The authority as the row's caller makes it.
    fn under(&self, who: Who) -> Authority {
        let (session_id, bundle_id) = ("one".to_string(), APP.to_string());
        let hold = |owner_yes| {
            let leases = lease::for_home(&self.home);
            let now = crate::queue::now_ms();
            let hold = leases.reserve_op("one", APP, "APPLE", now).unwrap();
            leases.start_op(&hold, now).unwrap();
            hold.under(owner_yes)
        };
        match who {
            Who::Owner => Authority::Owner,
            Who::Reach => Authority::Reach,
            Who::View => Authority::AppView { bundle_id },
            Who::Lease => Authority::Lease {
                session_id,
                lease_id: self.lease_id.clone(),
            },
            Who::AnyLease => Authority::AnyLease { session_id },
            Who::Op => hold(false),
            Who::YesOp => hold(true),
            Who::Asks => Authority::Asks {
                session_id,
                bundle_id,
            },
            Who::Yes => Authority::Yes {
                session_id,
                bundle_id,
            },
        }
    }

    fn send(&self, row: &Row, under: &Authority) -> Result<Value, String> {
        let (op, args, wait) = (row.op, row.args.clone(), Duration::from_secs(5));
        if !crate::outbox::is_helper_op(op) {
            return self.b.run(op, args, under, wait);
        }
        let hash = crate::approval::outward_call_hash(op, &args);
        let permit = decide_outward(&OutwardFacts {
            tool: op,
            command: None,
            in_home: false,
            target: OutwardTarget {
                sink: OutwardSink::OutboxEmit,
                target_id: op.into(),
                payload_fingerprint: hash.clone(),
            },
            owner_approved_fingerprint: Some(&hash),
        });
        self.b
            .run_outbox_with_permit(permit.unwrap(), args, under, wait)
            .1
    }

    /// The rule begins to hold. Returns the protocol of the helper that polls from now on.
    fn begin(&self, rule: Rule, floor: u32) -> u32 {
        let leases = lease::for_home(&self.home);
        match rule {
            Rule::Nothing => {}
            Rule::StopEverything => {
                latch::set(&self.home, &[latch::LatchScope::All]).unwrap();
                leases.revoke(None);
            }
            Rule::MarkerWaits => {
                std::fs::write(self.home.join(latch::MARKER_FILE), b"hotkey\n").unwrap();
            }
            Rule::StopNotSaved => {
                let mode = std::fs::Permissions::from_mode(0o500);
                std::fs::set_permissions(&self.home, mode).unwrap();
                latch::set(&self.home, &[latch::LatchScope::Session("two".into())]).unwrap_err();
            }
            Rule::Revoked => drop(leases.revoke(Some(&self.lease_id))),
            Rule::LeaseOver => {
                // Not a deadline: the moment at which the lease manager is asked, a lease's length from now.
                let later = Instant::now().checked_add(Duration::from_millis(lease::LEASE_MS));
                leases.list_at(None, later.unwrap(), crate::queue::now_ms());
            }
            Rule::OlderHelper => return floor.saturating_sub(1),
        }
        NEWEST
    }

    /// Whether the helper gets a job with an id from now on. It is answered.
    fn arrives(&self, protocol: u32) -> bool {
        let mut arrived = false;
        // A job that may go is handed over at once: the gate decides at the poll.
        while let Some(job) = self.poll(protocol, 2) {
            if job.id != 0 {
                self.b.done(job.id, Ok(json!({ "ok": true }))).unwrap();
                arrived = true;
            }
        }
        arrived
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.home, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn no_row_of_the_job_table_passes_the_gate_once_a_rule_holds() {
    let mut breaches = Vec::new();
    for (n, row) in rows().iter().enumerate() {
        let class = class(Path::new("/nonexistent"), row.op, &row.args);
        let floor = class.expect("a row is a job of the table").floor;
        for (rule, is_before) in RULES.iter().flat_map(|r| [(*r, true), (*r, false)]) {
            let when = if is_before { "before" } else { "after" };
            // Shown only when the test fails: the cell that was running.
            eprintln!("cell {} / {rule:?} / {when}", row.name);
            let desk = Desk::new(&format!("{n}-{rule:?}-{when}"));
            let under = desk.under(row.who);
            let arrived = std::thread::scope(|s| match is_before {
                true => {
                    let sent = s.spawn(|| desk.send(row, &under));
                    assert!(
                        desk.b
                            .wait_for_queued_job_for_test(1, Duration::from_secs(5))
                    );
                    let protocol = desk.begin(rule, floor);
                    let arrived = desk.arrives(protocol);
                    // The job of an older helper stays for a newer one: it ends when the next helper takes it.
                    desk.arrives(NEWEST);
                    let _ = sent.join().unwrap();
                    arrived
                }
                false => {
                    let protocol = desk.begin(rule, floor);
                    desk.poll(protocol, 1);
                    let sent = s.spawn(|| desk.send(row, &under));
                    let mut arrived = false;
                    while !sent.is_finished() {
                        arrived |= desk.arrives(protocol);
                    }
                    arrived
                }
            });
            let may = rule == Rule::Nothing || exempt(row, floor, rule).is_some();
            if arrived != may {
                breaches.push(format!(
                    "{} / {rule:?} / {when}: arrived {arrived}",
                    row.name
                ));
            }
        }
    }
    assert!(breaches.is_empty(), "\n{}", breaches.join("\n"));
}

/// A job the helper can run and the table does not name could be sent without a decision here. The names come from
/// the helper's own dispatch.
#[test]
fn every_job_of_the_helper_is_in_the_table() {
    // They carry no id and only end something: a picture stream, a kept window, the hotkey.
    const CONTROL: [&str; 3] = ["live_stream_stop", "kill_switch_disarm", "witness_evict"];
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../helper/Sources");
    let read = |file: &str| std::fs::read_to_string(sources.join(file)).unwrap();
    let quoted = |text: &str| -> Vec<String> {
        let parts = text.split('"').skip(1).step_by(2);
        parts.map(str::to_string).collect()
    };
    let main = read("main.swift");
    let dispatch = main.split("private func executeJob(").nth(1).unwrap();
    let dispatch = dispatch.split("default:").next().unwrap();
    let mut ops: Vec<String> = dispatch
        .lines()
        .filter(|line| line.trim_start().starts_with("case \""))
        .flat_map(quoted)
        .collect();
    let vault = read("VaultSheet.swift");
    let vault = vault
        .split("static let ops: Set<String> = [")
        .nth(1)
        .unwrap();
    ops.extend(quoted(vault.split(']').next().unwrap()));
    assert!(
        ops.len() > 25,
        "the helper's dispatch was not read: {ops:?}"
    );

    let rows = rows();
    let home = Path::new("/nonexistent");
    for op in &ops {
        let named = class(home, op, &json!({})).is_some();
        let control = CONTROL.contains(&op.as_str());
        assert!(
            named != control,
            "{op}: in the table {named}, control {control}"
        );
        assert!(
            control || rows.iter().any(|r| r.op == op),
            "{op} has no row"
        );
    }
    for row in &rows {
        assert!(
            ops.iter().any(|op| op == row.op),
            "{}: no such job",
            row.name
        );
    }
    assert!(class(home, "no_such_job", &json!({})).is_none());
}

/// A write needs the helper whose every write asks the gate; a verb this build cannot read counts as a write.
#[test]
fn every_write_needs_the_helper_with_the_gate() {
    let home = Path::new("/nonexistent");
    for row in rows() {
        let class = class(home, row.op, &row.args).unwrap();
        let acts = matches!(row.who, Who::Op | Who::YesOp) && row.args["precheck"] != json!(true);
        let writes = acts
            || crate::outbox::is_helper_op(row.op)
            || matches!(row.op, "vault_remove" | "vault_wipe");
        assert_eq!(!class.reads, writes, "{}", row.name);
        assert!(
            class.reads || class.floor >= HANDS_ACT_PROTOCOL,
            "{}",
            row.name
        );
    }
    let unknown = json!({ "verb": { "verb": "later" } });
    assert!(!class(home, "hands_verb", &unknown).unwrap().reads);
}

/// The helper's half of the rule: a write that does not ask its gate right before it happens could start after the
/// owner's stop. This reads the helper's sources, so a new write call cannot be added without the gate.
#[test]
fn every_write_call_of_the_helper_asks_its_gate() {
    // An AX write of a verb goes through `writeOnce`, which is at most three lines above the call.
    const AX: [&str; 2] = ["AXUIElementPerformAction(", "AXUIElementSetAttributeValue("];
    // Every other write names the gate on its own line.
    const PLAIN: [&str; 3] = ["store.save(", "proc.run()", "store.delete("];
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../helper/Sources");
    let (mut seen, mut bare) = (0, Vec::new());
    for file in std::fs::read_dir(&sources).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            let near = |from: usize, to: usize, what: &str| {
                let to = to.min(lines.len() - 1);
                lines[from..=to].iter().any(|l| l.contains(what))
            };
            let asks = if PLAIN.iter().any(|call| line.contains(call)) {
                line.contains("ActGate.shared.write(")
            } else if AX.iter().any(|call| line.contains(call)) {
                // The switch that turns an app's accessibility tree on and off changes nothing the owner keeps: it
                // asks `isKilled` on its way in, and the stop itself turns it off.
                near(n, n + 2, "\"AXManualAccessibility\"")
                    || near(n.saturating_sub(3), n, "writeOnce(")
            } else {
                continue;
            };
            seen += 1;
            if !asks {
                let file = path.file_name().unwrap().to_string_lossy().into_owned();
                bare.push(format!("{file}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(
        seen >= 15,
        "the helper's sources were not read: {seen} write calls"
    );
    assert!(
        bare.is_empty(),
        "these writes ask no gate:\n{}",
        bare.join("\n")
    );
}
