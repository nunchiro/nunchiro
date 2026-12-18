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
        verb(
            HandVerb::Highlight {
                index,
                cue: nunchiro_wire::HighlightCue::Look,
            },
            true,
            Who::Lease,
        ),
        verb(
            HandVerb::Highlight {
                index,
                cue: nunchiro_wire::HighlightCue::Look,
            },
            false,
            Who::Op,
        ),
        job("guide_preview", Who::Owner),
        Row {
            name: "press in a batch".into(),
            op: "hands_verb",
            args: json!({"verb":press(), "batch_until_ms": u64::MAX}),
            who: Who::Op,
        },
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
        if row.args.get("batch_until_ms").is_some() {
            assert_eq!(class.floor, GUIDE_PROTOCOL);
        }
        let acts = matches!(row.who, Who::Op | Who::YesOp) && row.args["precheck"] != json!(true);
        let writes = acts
            || row.op == "guide_preview"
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
/// owner's stop. This scans the helper's sources (ignoring comments and strings, tracking lexical brace scopes), so a
/// new write call cannot be added without enclosing it in `ActGate.shared.write(` or `writeOnce(`. A keychain or
/// clipboard write needs `ActGate.shared.writeLocked(`: a stop, and Esc for its job, wait for it or come first.
#[test]
fn every_write_call_of_the_helper_asks_its_gate() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../helper/Sources");
    let (mut seen, mut bare) = (0, Vec::new());
    for file in std::fs::read_dir(&sources).unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("swift") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        scan_swift_write_gates(&name, &text, &mut seen, &mut bare);
    }
    assert!(
        seen >= 20,
        "the helper's sources were not read: {seen} write calls"
    );
    assert!(
        bare.is_empty(),
        "these writes ask no gate:\n{}",
        bare.join("\n")
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwiftGate {
    Other,
    ActGate,
    /// `ActGate.shared.writeLocked`: the gate's lock is held across the write.
    Locked,
    WriteOnce,
}

fn scan_swift_write_gates(file: &str, text: &str, seen: &mut usize, bare: &mut Vec<String>) {
    const AX: [&str; 2] = ["AXUIElementPerformAction(", "AXUIElementSetAttributeValue("];
    const PLAIN: [&str; 10] = [
        "store.save(",
        "store.delete(",
        "store.write(",
        "proc.run()",
        "SecItemAdd(",
        "SecKeychainItemModifyAttributesAndData(",
        "SecKeychainItemDelete(",
        ".writeObjects(",
        ".setString(",
        ".setData(",
    ];
    // Writes that a stop, or Esc for their job, must never overlap: these ask the gate under its lock.
    const LOCKED: [&str; 3] = [
        "SecItemAdd(",
        "SecKeychainItemModifyAttributesAndData(",
        ".writeObjects(",
    ];
    let bytes = text.as_bytes();
    let (mut i, mut line) = (0usize, 1usize);
    let mut stack: Vec<SwiftGate> = Vec::new();
    let mut prefix = String::new();
    let mut paren_depth = 0usize;
    let mut in_control_flow_header = false;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
            if paren_depth == 0 {
                // A condition may continue on the next line, even with the gate as its last call.
                in_control_flow_header |= opens_control_flow_body(&prefix);
                prefix.clear();
            }
            i += 1;
            continue;
        }
        // Skip line and block comments so comments can never spoof a gate.
        if bytes[i..].starts_with(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && &bytes[i..i + 2] != b"*/" {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        // Skip string literals so strings can never spoof a gate or call.
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 1).min(bytes.len());
            continue;
        }
        let rest = &text[i..];
        if let Some(call) = PLAIN.iter().find(|c| rest.starts_with(**c)) {
            *seen += 1;
            let locked = stack.contains(&SwiftGate::Locked);
            if LOCKED.contains(call) && !locked {
                bare.push(format!(
                    "{file}:{line}: {call} outside ActGate.shared.writeLocked"
                ));
            } else if !locked && !stack.contains(&SwiftGate::ActGate) {
                bare.push(format!("{file}:{line}: {call}"));
            }
            i += call.len();
            continue;
        }
        if let Some(call) = AX.iter().find(|c| rest.starts_with(**c)) {
            *seen += 1;
            let end = swift_call_end(rest);
            let manual_ax = rest[..end].contains("\"AXManualAccessibility\"");
            if !manual_ax && !stack.contains(&SwiftGate::WriteOnce) {
                bare.push(format!("{file}:{line}: {call}"));
            }
            i += call.len();
            continue;
        }
        match bytes[i] {
            b'(' => {
                paren_depth += 1;
                prefix.push('(');
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                prefix.push(')');
            }
            b'{' => {
                stack.push(if in_control_flow_header && paren_depth == 0 {
                    SwiftGate::Other
                } else {
                    gate_for_open_brace(&prefix)
                });
                in_control_flow_header = false;
                prefix.clear();
            }
            b'}' => {
                stack.pop();
                in_control_flow_header = false;
                prefix.clear();
            }
            b';' => {
                if paren_depth == 0 {
                    in_control_flow_header = false;
                    prefix.clear();
                }
            }
            ch => prefix.push(ch as char),
        }
        i += 1;
    }
}

/// Classifies an opening `{` using only the call it directly attaches to (either as a trailing
/// closure immediately following `callee(...)` or as an inline closure argument inside an unclosed
/// `callee(...`). An unrelated gate on a prior statement or inside a condition never qualifies, and
/// neither does a gate in the header of the control-flow statement whose body the `{` opens.
fn gate_for_open_brace(prefix: &str) -> SwiftGate {
    if opens_control_flow_body(prefix) {
        return SwiftGate::Other;
    }
    let trimmed = prefix.trim_end();
    let bytes = trimmed.as_bytes();
    let open_paren = if bytes.last() == Some(&b')') {
        let mut depth = 0usize;
        let mut found = None;
        for (idx, &b) in bytes.iter().enumerate().rev() {
            match b {
                b')' => depth += 1,
                b'(' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        found = Some(idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        found
    } else {
        let mut depth = 0usize;
        let mut found = None;
        for (idx, &b) in bytes.iter().enumerate().rev() {
            match b {
                b')' => depth += 1,
                b'(' => {
                    if depth == 0 {
                        found = Some(idx);
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        found
    };
    let Some(open_idx) = open_paren else {
        return SwiftGate::Other;
    };
    let before = trimmed[..open_idx].trim_end();
    let callee = before
        .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .next()
        .unwrap_or("");
    if callee == "ActGate.shared.writeLocked" {
        SwiftGate::Locked
    } else if callee == "ActGate.shared.write" {
        SwiftGate::ActGate
    } else if callee == "writeOnce" || callee.ends_with(".writeOnce") {
        SwiftGate::WriteOnce
    } else {
        SwiftGate::Other
    }
}

/// Whether the `{` after `prefix` opens the body of a control-flow statement. Swift takes no trailing closure in the
/// header of one, so a gate call there gates nothing in that body. A `{` inside a `(` that opened after the keyword is
/// still an argument of a call in the header, and is judged as any other closure.
fn opens_control_flow_body(prefix: &str) -> bool {
    const KEYWORDS: [&str; 10] = [
        "if", "else", "while", "guard", "switch", "for", "case", "catch", "repeat", "defer",
    ];
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    // The depth of `(` at each keyword that stands alone, and at the end.
    let (mut depth, mut at_keyword, mut start) = (0usize, Vec::new(), None);
    for (idx, c) in prefix.char_indices().chain([(prefix.len(), ' ')]) {
        if word(c) {
            start.get_or_insert(idx);
            continue;
        }
        if let Some(from) = start.take() {
            let member = prefix[..from].ends_with('.');
            if !member && KEYWORDS.contains(&&prefix[from..idx]) {
                at_keyword.push(depth);
            }
        }
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    at_keyword.contains(&depth)
}

fn swift_call_end(rest: &str) -> usize {
    let mut depth = 0usize;
    for (idx, b) in rest.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return idx + 1;
                }
            }
            _ => {}
        }
    }
    rest.len()
}

/// Queued `Authority::Asks` jobs (`app_identify` / `kill_switch_arm`) for a session or app stopped by
/// per-scope stop must be refused by `Broker::verdict` at hand-over and at read-return, and must never
/// clear `kill_switch_disarm_pending`.
#[test]
fn queued_asks_is_refused_after_per_session_or_per_app_stop() {
    for scope in [
        latch::LatchScope::Session("one".into()),
        latch::LatchScope::App(APP.into()),
    ] {
        let desk = Desk::new("asks-handover");
        let under = desk.under(Who::Asks);
        for op in ["app_identify", "kill_switch_arm"] {
            let res = std::thread::scope(|s| {
                let sent = s.spawn(|| desk.b.run(op, json!({}), &under, Duration::from_secs(5)));
                assert!(
                    desk.b
                        .wait_for_queued_job_for_test(1, Duration::from_secs(5))
                );
                latch::set(&desk.home, std::slice::from_ref(&scope)).unwrap();
                assert!(
                    !desk.arrives(NEWEST),
                    "{op} under {scope:?} must not be handed to helper"
                );
                sent.join().unwrap()
            });
            assert!(
                res.is_err(),
                "{op} under {scope:?} must be refused: {res:?}"
            );
            latch::resume(&desk.home).unwrap();
        }
        // In-flight `app_identify` read whose session/app was stopped before reply returns must be dropped.
        let reply = std::thread::scope(|s| {
            let sent = s.spawn(|| {
                desk.b
                    .run("app_identify", json!({}), &under, Duration::from_secs(5))
            });
            assert!(
                desk.b
                    .wait_for_queued_job_for_test(1, Duration::from_secs(5))
            );
            let job = desk.poll(NEWEST, 1_000).expect("app_identify taken");
            latch::set(&desk.home, std::slice::from_ref(&scope)).unwrap();
            desk.b
                .done(job.id, Ok(json!({ "bundle_id": APP })))
                .unwrap();
            sent.join().unwrap()
        });
        assert!(
            reply.is_err(),
            "post-read app_identify reply under {scope:?} must be dropped: {reply:?}"
        );
    }
}

/// Global stop (`KillSwitch`) and `absorb_helper_stop` must shut the gate in memory and revoke pre-stop
/// leases before unlinking `hands-stop.marker` or letting any pre-stop lease/Yes pass `gate::refusal`.
#[test]
fn global_stop_and_absorb_marker_shut_gate_before_unlink_and_revocation() {
    struct SpyOutbox {
        home: PathBuf,
        lease_id: String,
        expect_marker: bool,
        observed: std::sync::Mutex<Option<(bool, bool, bool, bool)>>,
    }
    impl crate::hands::OutboxBridge for SpyOutbox {
        fn with_stage_tx<T>(
            &self,
            _: impl FnOnce(&mut dyn crate::hands::OutboxStageTx) -> Result<T, String>,
        ) -> Result<T, String> {
            Err("unused".into())
        }
        fn spend_card(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("unused".into())
        }
        fn ask_hands_card(&self, _: crate::queue::OwnerAsk) -> Result<String, String> {
            Ok("c1".into())
        }
        fn ask_hands_step(
            &self,
            _: crate::queue::OwnerAsk,
            _: crate::hands::step::NewStep,
        ) -> Result<String, String> {
            Ok("s1".into())
        }
        fn retire_all_hands_cards(&self, _: &str) -> u32 {
            let marker = latch::marker_waits(&self.home);
            let leases_empty = lease::for_home(&self.home)
                .list(None, crate::queue::now_ms())
                .is_empty();
            let lease_refused = refusal(
                &self.home,
                &Authority::Lease {
                    session_id: "one".into(),
                    lease_id: self.lease_id.clone(),
                },
            )
            .is_some();
            let yes_refused = refusal(
                &self.home,
                &Authority::Yes {
                    session_id: "one".into(),
                    bundle_id: APP.into(),
                },
            )
            .is_some();
            *self.observed.lock().unwrap() = Some((
                marker == self.expect_marker,
                leases_empty,
                lease_refused,
                yes_refused,
            ));
            0
        }
    }

    // 1. absorb_helper_stop must keep marker intact and Standing::Shut active until revocation completes.
    let desk = Desk::new("absorb-order");
    std::fs::write(desk.home.join(latch::MARKER_FILE), b"hotkey\n").unwrap();
    let spy = SpyOutbox {
        home: desk.home.clone(),
        lease_id: desk.lease_id.clone(),
        expect_marker: true,
        observed: std::sync::Mutex::new(None),
    };
    crate::hands::absorb_helper_stop(&desk.home, &spy);
    assert_eq!(
        *spy.observed.lock().unwrap(),
        Some((true, true, true, true)),
        "absorb_helper_stop must keep marker + Standing::Shut + revoked leases during stop_all"
    );
    assert!(
        !latch::marker_waits(&desk.home),
        "marker must be unlinked once stop_all persisted the durable latch"
    );

    // 2. Direct KillSwitch (no marker) must hold Standing::Shut throughout stop_all.
    let desk2 = Desk::new("stop-all-order");
    let spy2 = SpyOutbox {
        home: desk2.home.clone(),
        lease_id: desk2.lease_id.clone(),
        expect_marker: false,
        observed: std::sync::Mutex::new(None),
    };
    let owner_caller = crate::hands::HandsCaller {
        owner: true,
        owner_window: true,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: crate::hands::HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    crate::hands::handle_request(
        &desk2.home,
        &owner_caller,
        nunchiro_wire::HandsReq::KillSwitch { reason: None },
        &spy2,
    )
    .unwrap();
    assert_eq!(
        *spy2.observed.lock().unwrap(),
        Some((true, true, true, true)),
        "stop_all must hold Standing::Shut and revoke leases before completing"
    );
}

/// An outdated v6 helper (`protocol_version < HANDS_ACT_PROTOCOL`) must be refused window reads,
/// sign-in/fill reads, vault/code_panel ops, and must NOT be able to keep `kill_switch_ready == true`.
#[test]
fn outdated_v6_helper_is_refused_window_reads_vault_ops_and_cannot_hold_kill_switch() {
    let home = Path::new("/nonexistent");
    let screenshot = json!({ "verb": HandVerb::Screenshot { window: "Draft".into() } });
    assert!(
        class(home, "hands_verb", &screenshot).unwrap().floor >= HANDS_ACT_PROTOCOL,
        "Screenshot must require HANDS_ACT_PROTOCOL"
    );
    for op in [
        "witness_pick",
        "live_stream_start",
        "sign_in_place",
        "sign_in_drain",
        "sign_in_form",
        "fill_look",
        "vault_list",
        "vault_unlock",
        "secret_sheet",
        "secret_sheet_state",
        "code_panel",
    ] {
        let floor = class(home, op, &json!({})).unwrap().floor;
        assert!(
            floor >= HANDS_ACT_PROTOCOL,
            "{op} floor was {floor}, expected >= {HANDS_ACT_PROTOCOL}"
        );
    }

    // Outdated v6 HelperNext reporting `kill_switch_ready: Some(true)` must disarm and revoke leases.
    let desk = Desk::new("v6-poll");
    let leases = lease::for_home(&desk.home);
    assert!(leases.is_kill_switch_ready());
    struct NoopOutbox;
    impl crate::hands::OutboxBridge for NoopOutbox {
        fn with_stage_tx<T>(
            &self,
            _: impl FnOnce(&mut dyn crate::hands::OutboxStageTx) -> Result<T, String>,
        ) -> Result<T, String> {
            Err("unused".into())
        }
        fn spend_card(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("unused".into())
        }
        fn ask_hands_card(&self, _: crate::queue::OwnerAsk) -> Result<String, String> {
            Ok("c".into())
        }
        fn ask_hands_step(
            &self,
            _: crate::queue::OwnerAsk,
            _: crate::hands::step::NewStep,
        ) -> Result<String, String> {
            Ok("s".into())
        }
    }
    let helper = crate::hands::HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: crate::hands::HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    };
    crate::hands::handle_request(
        &desk.home,
        &helper,
        nunchiro_wire::HandsReq::HelperNext {
            helper_version: Some("0.1.0".into()),
            granted_apps: vec![],
            protocol_version: Some(HANDS_ACT_PROTOCOL - 1),
            kill_switch_ready: Some(true),
            control_only: true,
        },
        &NoopOutbox,
    )
    .unwrap();
    assert!(
        !leases.is_kill_switch_ready(),
        "v6 helper poll must NOT keep kill_switch_ready == true"
    );
    assert!(
        leases.list(None, crate::queue::now_ms()).is_empty(),
        "v6 helper poll must revoke pre-existing leases"
    );
}

/// When the last lease is revoked (setting `kill_switch_disarm_pending`) and a concurrent or queued
/// `Asks` arm is refused by a scope stop, `kill_switch_disarm_pending` must stay set so the helper
/// still disarms.
#[test]
fn refused_asks_arm_preserves_pending_disarm() {
    // 1. Last lease revoked + scope stopped between `no_start` and arm submission.
    let desk = Desk::new("asks-disarm-race");
    let under = desk.under(Who::Asks);
    let home = desk.home.clone();
    lease::TEST_AFTER_ARM_PRECHECK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            lease::for_home(&home).revoke(None);
            lease::disarm_if_idle(&home);
            latch::set(&home, &[latch::LatchScope::Session("one".into())]).unwrap();
        }));
    });
    let err = lease::ensure_kill_switch_armed(&desk.home, &under);
    lease::TEST_AFTER_ARM_PRECHECK.with(|hook| *hook.borrow_mut() = None);
    assert!(
        err.is_err(),
        "stopped Asks scope must refuse arming: {err:?}"
    );
    let ctrl =
        desk.b
            .next_with_options(None, vec![], Some(NEWEST), true, Duration::from_millis(50));
    assert_eq!(
        ctrl.as_ref().map(|j| j.op.as_str()),
        Some("kill_switch_disarm"),
        "refused Asks arm must not clear pending kill_switch_disarm: {ctrl:?}"
    );

    // 2. Queued `kill_switch_arm` refused at hand-over by a per-scope stop must also preserve disarm.
    let desk2 = Desk::new("asks-queued-disarm");
    let under2 = desk2.under(Who::Asks);
    lease::for_home(&desk2.home).revoke(None);
    lease::disarm_if_idle(&desk2.home);
    let (err2, saw_arm, saw_disarm) = std::thread::scope(|s| {
        let arm = s.spawn(|| lease::ensure_kill_switch_armed(&desk2.home, &under2));
        assert!(
            desk2
                .b
                .wait_for_queued_job_for_test(1, Duration::from_secs(5))
        );
        latch::set(&desk2.home, &[latch::LatchScope::Session("one".into())]).unwrap();
        let mut saw_arm = false;
        let mut saw_disarm = false;
        while let Some(job) = desk2.poll(NEWEST, 50) {
            if job.op == "kill_switch_disarm" {
                saw_disarm = true;
            } else if job.id != 0 {
                saw_arm = true;
                let _ = desk2.b.done(job.id, Ok(json!({ "armed": true })));
            }
        }
        let err = arm.join().unwrap();
        if !saw_disarm
            && let Some(ctrl) = desk2.b.next_with_options(
                None,
                vec![],
                Some(NEWEST),
                true,
                Duration::from_millis(50),
            )
            && ctrl.op == "kill_switch_disarm"
        {
            saw_disarm = true;
        }
        (err, saw_arm, saw_disarm)
    });
    assert!(
        err2.is_err() && !saw_arm,
        "queued Asks arm under stopped scope must fail without reaching helper: err={err2:?}, saw_arm={saw_arm}"
    );
    assert!(
        saw_disarm,
        "hand-over refused kill_switch_arm must deliver pending kill_switch_disarm to helper"
    );
}

/// Two arms wait behind the one disarm that the idle helper is owed, and neither starts. The disarm still goes out:
/// no arm takes it along when it ends, whichever of them ends first.
#[test]
fn two_arms_that_never_start_keep_the_pending_disarm() {
    let desk = Desk::new("two-arms-disarm");
    lease::for_home(&desk.home).revoke(None);
    lease::disarm_if_idle(&desk.home);
    let asks = |session: &str, bundle: &str| Authority::Asks {
        session_id: session.into(),
        bundle_id: bundle.into(),
    };
    let (first, second) = (asks("one", APP), asks("two", "com.apple.Preview"));
    let arm = |under: &Authority| {
        desk.b
            .run("kill_switch_arm", json!({}), under, Duration::from_secs(5))
    };
    let queued = |jobs| {
        desk.b
            .wait_for_queued_job_for_test(jobs, Duration::from_secs(5))
    };
    let control = || {
        let wait = Duration::from_millis(50);
        desk.b
            .next_with_options(None, vec![], Some(NEWEST), true, wait)
    };
    let last_poll = std::thread::scope(|s| {
        let a = s.spawn(|| arm(&first));
        assert!(queued(1));
        let b = s.spawn(|| arm(&second));
        assert!(queued(2));
        // A helper too old for the hotkey polls: the arm of the stopped chat ends at that poll, the other one waits on.
        let ends =
            |session: &str, sent: std::thread::ScopedJoinHandle<'_, Result<Value, String>>| {
                latch::set(&desk.home, &[latch::LatchScope::Session(session.into())]).unwrap();
                let polled = desk.poll(HANDS_ACT_PROTOCOL - 1, 50);
                assert!(sent.join().unwrap().is_err(), "the arm of {session} ran");
                polled
            };
        assert_eq!(
            ends("one", a),
            None,
            "a disarm went out while an arm waited"
        );
        assert!(queued(1), "the second arm must still wait");
        assert_eq!(control(), None, "a disarm went out while an arm waited");
        // No arm is on its way after this one: the poll that ended it may bring the disarm already.
        ends("two", b)
    });
    let ctrl = last_poll.or_else(control);
    assert_eq!(
        ctrl.as_ref().map(|j| j.op.as_str()),
        Some("kill_switch_disarm"),
        "two arms that never started took the pending kill_switch_disarm with them: {ctrl:?}"
    );
}

#[test]
fn queued_arm_timeout_after_another_arm_succeeds_owes_disarm() {
    let desk = Desk::new("queued-arm-timeout");
    let leases = lease::for_home(&desk.home);
    leases.revoke(None);
    leases.disarm_kill_switch();
    assert_eq!(desk.poll(NEWEST, 1), None);
    let under = desk.under(Who::Asks);
    let arm = || lease::ensure_kill_switch_armed(&desk.home, &under);
    let queued = |n| {
        desk.b
            .wait_for_queued_job_for_test(n, Duration::from_secs(2))
    };
    std::thread::scope(|s| {
        let a = s.spawn(arm);
        assert!(queued(1));
        let b = s.spawn(arm);
        assert!(queued(2));
        let job = desk.poll(NEWEST, 100).unwrap();
        assert_eq!(job.op, "kill_switch_arm");
        desk.b.done(job.id, Ok(json!({ "armed": true }))).unwrap();
        a.join().unwrap().unwrap();
        assert!(leases.is_kill_switch_ready());
        let err = b.join().unwrap().unwrap_err();
        assert!(err.contains(broker::NOT_STARTED), "{err}");
    });
    assert!(!leases.is_kill_switch_ready());
    assert!(!leases.op_running() && leases.list(None, crate::queue::now_ms()).is_empty());
    assert_eq!(
        desk.poll(NEWEST, 50).map(|job| job.op).as_deref(),
        Some("kill_switch_disarm")
    );
}

/// A disarm the helper is owed waits for an arm that is on its way. It is answered when that arm leaves the core
/// armed. An arm the helper took and that brought no answer asks for one itself, unless a lease still needs the hotkey.
#[test]
fn a_disarm_waits_for_the_arm_and_an_arm_without_answer_asks_for_one() {
    let desk = Desk::new("disarm-waits");
    let under = desk.under(Who::Asks);
    let leases = lease::for_home(&desk.home);
    leases.revoke(None);
    lease::disarm_if_idle(&desk.home);
    let control = || {
        let wait = Duration::from_millis(20);
        let job = desk
            .b
            .next_with_options(None, vec![], Some(NEWEST), true, wait);
        job.map(|j| j.op)
    };
    // The helper takes the arm and answers it with `answer`; the disarm from before it stays in the core meanwhile.
    let arm = |answer: Result<Value, String>| {
        std::thread::scope(|s| {
            let sent = s.spawn(|| lease::ensure_kill_switch_armed(&desk.home, &under));
            assert!(
                desk.b
                    .wait_for_queued_job_for_test(1, Duration::from_secs(5))
            );
            assert_eq!(
                control(),
                None,
                "a disarm went out ahead of an arm on its way"
            );
            let job = desk.poll(NEWEST, 1_000).expect("the arm");
            assert_eq!(job.op, "kill_switch_arm");
            desk.b.done(job.id, answer).unwrap();
            sent.join().unwrap()
        })
    };
    arm(Ok(json!({ "armed": true }))).unwrap();
    assert!(leases.is_kill_switch_ready());
    assert_eq!(
        control(),
        None,
        "an old disarm reached a helper the core had armed"
    );

    // No disarm is owed now. The helper takes an arm and its answer is an error: its hotkey may be registered.
    leases.disarm_kill_switch();
    arm(Err("lost".into())).unwrap_err();
    assert_eq!(control().as_deref(), Some("kill_switch_disarm"));

    // A lease that still needs the hotkey: the same arm asks for no disarm, the lease's next action arms again.
    leases.set_kill_switch_ready(true);
    leases
        .grant("one", APP, "APPLE", crate::queue::now_ms())
        .unwrap();
    leases.disarm_kill_switch();
    arm(Err("lost".into())).unwrap_err();
    assert_eq!(control(), None);
}

#[test]
fn multiline_control_flow_does_not_gate_the_body() {
    for src in [
        r#"if enabled,
   try ActGate.shared.writeLocked("probe", predicate) {
    board.writeObjects([item])
}"#,
        r#"while enabled &&
   ActGate.shared.writeLocked("probe", predicate) { board.writeObjects([item]) }"#,
        r#"guard enabled ||
   ActGate.shared.writeLocked("probe", predicate) else { board.writeObjects([item]); return }"#,
    ] {
        let (mut seen, mut bare) = (0, Vec::new());
        scan_swift_write_gates("Synthetic.swift", src, &mut seen, &mut bare);
        assert_eq!((seen, bare.len()), (1, 1), "{src}");
    }
}

/// Scanner self-test: an unrelated `ActGate.shared.write(...)` on a previous line or in a condition
/// must never authorize a subsequent block, and ungated `.setString(` / `.setData(` must be caught.
#[test]
fn swift_write_gate_scanner_rejects_unrelated_gates_and_pasteboard_sinks() {
    let check = |src: &str| {
        let (mut seen, mut bare) = (0, Vec::new());
        scan_swift_write_gates("Synthetic.swift", src, &mut seen, &mut bare);
        (seen, bare)
    };
    let (seen, bare) = check(
        r#"
try ActGate.shared.write("noop", work)
if ok { board.writeObjects([item]) }
"#,
    );
    assert_eq!(seen, 1);
    assert!(
        !bare.is_empty(),
        "scanner accepted an unrelated gate from a prior line"
    );

    let (seen, bare) = check(
        r#"
if (try? ActGate.shared.write("noop", work)) != nil { board.writeObjects([item]) }
"#,
    );
    assert_eq!(seen, 1);
    assert!(
        !bare.is_empty(),
        "scanner accepted an unrelated gate inside a condition expression"
    );

    for ungated in [
        r#"board.setString("123456", forType: .string)"#,
        r#"board.setData(raw, forType: .string)"#,
    ] {
        let (seen, bare) = check(ungated);
        assert_eq!(seen, 1, "expected sink to be counted: {ungated}");
        assert!(!bare.is_empty(), "expected ungated sink to fail: {ungated}");
    }

    // The `{` after the header of a control-flow statement opens its body, never a closure of a gate in that header.
    // With the gate that holds its lock, and with a write that needs no lock, so that nothing else refuses them.
    for body in [
        r#"if try GATE("probe", predicate) { SINK }"#,
        r#"while try GATE("probe", predicate) { SINK }"#,
        r#"guard try GATE("probe", predicate) else { SINK; return }"#,
        r#"switch try GATE("probe", predicate) { default: SINK }"#,
        r#"for item in try GATE("probe", list) { SINK }"#,
        r#"items.forEach { item in if try GATE("probe", predicate) { SINK } }"#,
        r#"if ok { } else if try GATE("probe", predicate) { SINK }"#,
    ] {
        for (gate, sink) in [
            ("ActGate.shared.write", "board.writeObjects([item])"),
            ("ActGate.shared.writeLocked", "board.writeObjects([item])"),
            ("ActGate.shared.write", "try store.save(item)"),
        ] {
            let body = body.replace("GATE", gate).replace("SINK", sink);
            let (seen, bare) = check(&body);
            assert_eq!(seen, 1, "expected sink to be counted: {body}");
            assert!(
                !bare.is_empty(),
                "scanner took the body of a control-flow statement for a gated closure: {body}"
            );
        }
    }
    // A closure that is an argument of the gate inside such a header is still gated.
    for gated in [
        r#"if try ActGate.shared.write("probe", { try store.save(item); return true }) { done() }"#,
        r#"if (try ActGate.shared.write("probe") { try store.save(item); return true }) { done() }"#,
        r#"if try ActGate.shared.writeLocked("probe", { board.writeObjects([item]); return true }) { done() }"#,
        r#"let wrote = try ActGate.shared.writeLocked("probe") { board.writeObjects([item]) }"#,
    ] {
        let (seen, bare) = check(gated);
        assert_eq!(seen, 1, "expected sink to be counted: {gated}");
        assert!(
            bare.is_empty(),
            "a gated write must pass: {gated}: {bare:?}"
        );
    }

    // A keychain or clipboard write under the gate, and not under its lock, could overlap a stop or an Esc.
    for unlocked in [
        r#"try ActGate.shared.write("vault_save", job: job) { SecItemAdd(item as CFDictionary, nil) }"#,
        r#"try ActGate.shared.write("vault_save", job: job) { SecKeychainItemModifyAttributesAndData(item, &list, n, raw) }"#,
        r#"try ActGate.shared.write("code_copy") { board.writeObjects([item]) }"#,
    ] {
        let (seen, bare) = check(unlocked);
        assert_eq!(seen, 1, "expected sink to be counted: {unlocked}");
        assert!(
            !bare.is_empty(),
            "a write that needs the gate's lock passed without it: {unlocked}"
        );
        let (_, bare) = check(&unlocked.replace("shared.write(", "shared.writeLocked("));
        assert!(
            bare.is_empty(),
            "under the gate's lock it must pass: {bare:?}"
        );
    }

    let (seen, bare) = check(
        r#"
try ActGate.shared.write("code_copy") { board.setString("ok", forType: .string) }
try ActGate.shared.writeLocked("code_copy") { board.writeObjects([item]) }
try writeOnce(in: pid) { AXUIElementPerformAction(el, act) }
"#,
    );
    assert_eq!(seen, 3);
    assert!(
        bare.is_empty(),
        "real gated writes must pass scanner: {bare:?}"
    );
}

#[test]
fn hands_handover_rechecks_readiness_after_verdict() {
    let desk = Desk::new("disarmed");
    let under = desk.under(Who::Op);
    assert_eq!(refusal(&desk.home, &under), None);
    lease::for_home(&desk.home).disarm_kill_switch();
    assert!(sent(&desk.home, &under).is_err());
}

#[test]
fn hands_handover_rechecks_latch_and_lease_after_verdict() {
    for stop in [true, false] {
        let desk = Desk::new("late");
        let under = desk.under(Who::Op);
        assert_eq!(refusal(&desk.home, &under), None);
        if stop {
            let _closing = latch::begin_stop(&desk.home, &[latch::LatchScope::All]);
            assert!(sent(&desk.home, &under).is_err());
        } else {
            let leases = lease::for_home(&desk.home);
            let later = Instant::now()
                .checked_add(Duration::from_millis(lease::LEASE_MS + 1))
                .unwrap();
            assert!(
                leases
                    .list_at(None, later, crate::queue::now_ms())
                    .is_empty()
            );
            assert!(sent(&desk.home, &under).is_err());
        }
    }
}
